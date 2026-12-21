//! Editor replicas: keeping a second copy of a document (for example a
//! CodeMirror editor in a WebView) in step with the authoritative
//! [`ide_text::Document`].
//!
//! A replica sends *updates*: lists of changes in UTF-16 offsets, each list
//! against the text left by the previous one, all against an explicit base
//! [`Revision`]. If the base is the current revision, the batch is validated
//! as a whole on a scratch copy of the rope and then applied through the
//! normal edit path (history, syntax, diagnostics, language servers). If the
//! document moved on (undo, reload, a proposal, an AI edit), the replica gets
//! the changes since its base from a bounded per-document *change feed*
//! instead, rebases its own edits and tries again. See
//! `docs/docs/architecture/desktop-web.md`.
//!
//! Requests may carry a client *transaction id*. The core remembers the
//! last few per document, so a request repeated after a lost reply is
//! answered from the record instead of being applied twice, and a client
//! that restarted can ask whether its last request was applied (asking
//! also makes sure a late copy of it is refused).

use std::collections::VecDeque;

use ide_text::{
    AppliedChange, Edit, EditGroupHint, MAX_SELECTION_RANGES, Revision, Rope, Selection,
    SelectionSet,
};

use super::{DocumentId, Ide};

/// Changes kept per document for replicas that are behind.
pub const MAX_FEED_ENTRIES: usize = 4096;
/// Bytes kept per document in the feed (inserted text plus a fixed
/// per-entry overhead).
pub const MAX_FEED_BYTES: usize = 4 * 1024 * 1024;
/// Bytes kept in the feeds of all documents together. Above it the
/// largest feeds lose their oldest entries (replicas that far behind take
/// a snapshot instead).
pub const MAX_TOTAL_FEED_BYTES: usize = 16 * 1024 * 1024;
/// Accounting cost of one feed entry besides its inserted text.
pub const FEED_ENTRY_OVERHEAD: usize = 64;
/// Longest accepted transaction id.
pub const MAX_TXN_ID_LEN: usize = 64;
/// Transaction ids remembered per document.
pub const MAX_TXN_RECORDS: usize = 64;

/// Bounds of one sync request. Larger requests are refused whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicaLimits {
    pub max_updates: usize,
    pub max_changes: usize,
    pub max_insert_bytes: usize,
}

impl Default for ReplicaLimits {
    fn default() -> Self {
        Self {
            max_updates: 1024,
            max_changes: 16_384,
            max_insert_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Replace `from_utf16..to_utf16` with `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaChange {
    pub from_utf16: usize,
    pub to_utf16: usize,
    pub insert: String,
}

/// One replica transaction: changes in ascending, non-overlapping order,
/// all in the coordinates of the text before this update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaUpdate {
    pub changes: Vec<ReplicaChange>,
    /// Undo grouping, as for keyboard edits.
    pub hint: EditGroupHint,
    /// The caret moved since the previous edit: start a new undo step.
    pub seal_before: bool,
    /// Selection after this update as `(anchor, head)` in UTF-16 offsets.
    pub selection: Option<(usize, usize)>,
    /// Further selections (multi-cursor) after this update, same units.
    /// Used only with `selection`; `None` there means a single selection.
    pub secondary: Option<Vec<(usize, usize)>>,
}

/// One primitive change in the feed, in UTF-16 offsets of the text before
/// it; `revision` is the document revision after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEntry {
    pub revision: Revision,
    pub from_utf16: usize,
    pub to_utf16: usize,
    pub insert: String,
}

/// What a replica needs to know about the authoritative document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaState {
    pub revision: Revision,
    pub len_utf16: usize,
    pub dirty: bool,
    /// Selection of record as `(anchor, head)` UTF-16 offsets.
    pub selection: (usize, usize),
    /// Further selections of record (multi-cursor), same units.
    pub secondary: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Every update was applied.
    Applied(ReplicaState),
    /// The document changed since the base: apply these, rebase, retry.
    Behind {
        changes: Vec<FeedEntry>,
        state: ReplicaState,
    },
    /// The feed no longer reaches back to the base: take a snapshot.
    Resync(ReplicaState),
    /// This transaction was already applied (its reply was lost). It
    /// brought the document to `applied`; `changes` are the changes after
    /// that, or `None` if the feed no longer has them (take a snapshot).
    Duplicate {
        applied: Revision,
        changes: Option<Vec<FeedEntry>>,
        state: ReplicaState,
    },
}

/// Result of undo or redo through [`Ide::replica_history`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryOutcome {
    /// Done (now or by an earlier copy of the same transaction). `changes`
    /// are all changes since the request's base, or `None` if the feed no
    /// longer has them (take a snapshot).
    Done {
        changes: Option<Vec<FeedEntry>>,
        state: ReplicaState,
    },
    /// Nothing done: the replica has not seen these changes yet.
    Behind {
        changes: Vec<FeedEntry>,
        state: ReplicaState,
    },
    /// Nothing done and the feed does not reach the base.
    Resync(ReplicaState),
}

/// What the core knows about a transaction id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnStatus {
    /// Applied; the document reached this revision with it.
    Applied(Revision),
    /// Never applied; a later copy is refused.
    Abandoned,
    /// Not seen (or forgotten).
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplicaError {
    #[error("unknown document")]
    UnknownDocument,
    #[error("base revision {0} is newer than the document")]
    FutureRevision(u64),
    #[error("request too large: {0}")]
    TooLarge(&'static str),
    #[error("invalid update {update}: {reason}")]
    Invalid { update: usize, reason: &'static str },
    #[error("invalid transaction id")]
    InvalidTxn,
    #[error("transaction was abandoned by its client")]
    Abandoned,
    /// The document is a dependency source outside every open folder.
    #[error("this file is read-only: {0}")]
    ReadOnly(String),
}

/// Checked transaction id: 1 to [`MAX_TXN_ID_LEN`] ASCII letters, digits,
/// `-`, `_` or `:`.
fn check_txn(txn: &str) -> Result<(), ReplicaError> {
    let ok = !txn.is_empty()
        && txn.len() <= MAX_TXN_ID_LEN
        && txn
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'));
    if ok {
        Ok(())
    } else {
        Err(ReplicaError::InvalidTxn)
    }
}

/// Bounded record of recent changes to one document.
#[derive(Debug, Clone)]
pub(crate) struct ChangeFeed {
    entries: VecDeque<FeedEntry>,
    bytes: usize,
    /// Every change after this revision is in `entries` (up to `last`).
    floor: Revision,
    /// Revision of the last recorded change (or `floor`).
    last: Revision,
    /// Recent transaction ids, oldest first.
    txns: VecDeque<(String, TxnStatus)>,
}

impl ChangeFeed {
    pub(crate) fn new(revision: Revision) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            floor: revision,
            last: revision,
            txns: VecDeque::new(),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drop the oldest entries until at most `max_bytes` remain.
    pub(crate) fn trim_to(&mut self, max_bytes: usize) {
        while self.bytes > max_bytes {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.insert.len() + FEED_ENTRY_OVERHEAD;
            self.floor = old.revision;
        }
    }

    fn txn(&self, txn: &str) -> TxnStatus {
        self.txns
            .iter()
            .rev()
            .find(|(id, _)| id == txn)
            .map_or(TxnStatus::Unknown, |(_, status)| *status)
    }

    fn remember_txn(&mut self, txn: &str, status: TxnStatus) {
        self.txns.retain(|(id, _)| id != txn);
        if self.txns.len() == MAX_TXN_RECORDS {
            self.txns.pop_front();
        }
        self.txns.push_back((txn.to_owned(), status));
    }

    /// Record changes that brought the document to `revision_after`, one
    /// revision per change.
    pub(crate) fn record(&mut self, changes: &[AppliedChange], revision_after: Revision) {
        let first = revision_after.0 + 1 - changes.len() as u64;
        if first != self.last.0 + 1 {
            // A change bypassed the feed: nothing older is usable.
            self.entries.clear();
            self.bytes = 0;
            self.floor = Revision(first - 1);
        }
        for (i, change) in changes.iter().enumerate() {
            self.bytes += change.inserted_text.len() + FEED_ENTRY_OVERHEAD;
            self.entries.push_back(FeedEntry {
                revision: Revision(first + i as u64),
                from_utf16: change.start_utf16_offset,
                to_utf16: change.old_end_utf16_offset,
                insert: change.inserted_text.clone(),
            });
        }
        self.last = revision_after;
        while self.entries.len() > MAX_FEED_ENTRIES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.insert.len() + FEED_ENTRY_OVERHEAD;
            self.floor = old.revision;
        }
        self.trim_to(MAX_FEED_BYTES);
    }

    /// Changes after `base`, or `None` if they are not all known.
    pub(crate) fn since(&self, base: Revision, current: Revision) -> Option<Vec<FeedEntry>> {
        if base < self.floor || self.last != current || base > current {
            return None;
        }
        Some(
            self.entries
                .iter()
                .filter(|e| e.revision > base)
                .cloned()
                .collect(),
        )
    }
}

/// An update converted to char offsets, ready to apply.
struct Planned {
    edits: Vec<Edit>,
    selection: Option<SelectionSet>,
    hint: EditGroupHint,
    seal_before: bool,
}

impl Ide {
    /// The replica's view of a document's current state.
    pub fn replica_state(&self, id: DocumentId) -> Option<ReplicaState> {
        let doc = self.documents.get(&id)?;
        let text = &doc.text;
        Some(ReplicaState {
            revision: text.revision(),
            len_utf16: text.len_utf16(),
            dirty: text.is_dirty(),
            selection: (
                text.char_to_utf16_offset(doc.selection.anchor),
                text.char_to_utf16_offset(doc.selection.head),
            ),
            secondary: doc
                .secondary_selections
                .iter()
                .map(|s| {
                    (
                        text.char_to_utf16_offset(s.anchor),
                        text.char_to_utf16_offset(s.head),
                    )
                })
                .collect(),
        })
    }

    /// Full text and state, for a replica that is starting or resyncing.
    pub fn replica_snapshot(&self, id: DocumentId) -> Option<(String, ReplicaState)> {
        let doc = self.documents.get(&id)?;
        Some((doc.text.text(), self.replica_state(id)?))
    }

    /// Changes since `base`, if the feed still covers them.
    pub fn replica_changes_since(&self, id: DocumentId, base: Revision) -> Option<Vec<FeedEntry>> {
        let doc = self.documents.get(&id)?;
        doc.feed.since(base, doc.text.revision())
    }

    /// Apply replica updates made against `base`. Either every update is
    /// applied or none is. With a transaction id, a repeat of an applied
    /// request is answered with [`SyncOutcome::Duplicate`] and changes
    /// nothing.
    pub fn sync_replica(
        &mut self,
        id: DocumentId,
        base: Revision,
        txn: Option<&str>,
        updates: Vec<ReplicaUpdate>,
        limits: ReplicaLimits,
    ) -> Result<SyncOutcome, ReplicaError> {
        if let Some(txn) = txn {
            check_txn(txn)?;
        }
        let doc = self
            .documents
            .get(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
        if updates.iter().any(|u| !u.changes.is_empty()) && self.is_read_only(id) {
            let what = self.source_origin(&doc.path).label().unwrap_or_default();
            return Err(ReplicaError::ReadOnly(what));
        }
        match txn.map_or(TxnStatus::Unknown, |t| doc.feed.txn(t)) {
            TxnStatus::Applied(applied) => {
                return Ok(SyncOutcome::Duplicate {
                    applied,
                    changes: self.replica_changes_since(id, applied),
                    state: self.replica_state(id).expect("document exists"),
                });
            }
            TxnStatus::Abandoned => return Err(ReplicaError::Abandoned),
            TxnStatus::Unknown => {}
        }
        if updates.len() > limits.max_updates {
            return Err(ReplicaError::TooLarge("updates"));
        }
        let changes: usize = updates.iter().map(|u| u.changes.len()).sum();
        if changes > limits.max_changes {
            return Err(ReplicaError::TooLarge("changes"));
        }
        let bytes: usize = updates
            .iter()
            .flat_map(|u| &u.changes)
            .map(|c| c.insert.len())
            .sum();
        if bytes > limits.max_insert_bytes {
            return Err(ReplicaError::TooLarge("inserted text"));
        }
        let current = doc.text.revision();
        if base > current {
            return Err(ReplicaError::FutureRevision(base.0));
        }
        if base != current {
            let state = self.replica_state(id).expect("document exists");
            return Ok(match self.replica_changes_since(id, base) {
                Some(changes) => SyncOutcome::Behind { changes, state },
                None => SyncOutcome::Resync(state),
            });
        }
        let planned = plan(doc.text.rope().clone(), &updates)?;
        for update in planned {
            let Some(doc) = self.documents.get_mut(&id) else {
                break;
            };
            if update.seal_before {
                doc.text.break_undo_group();
            }
            let before = SelectionSet::new(doc.selection, doc.secondary_selections.clone());
            let after = update.selection.unwrap_or_else(|| before.clone());
            if update.edits.is_empty() {
                let moved = doc.selection.head != after.primary.head;
                doc.selection = after.primary;
                doc.secondary_selections = after.secondary;
                if moved {
                    self.semantics_caret_moved(id);
                }
                continue;
            }
            let typing = typing_of(&update.edits, update.hint, after.primary.head);
            match doc
                .text
                .apply_set(update.edits, before, after.clone(), update.hint)
            {
                Ok(applied) => {
                    doc.selection = after.primary.clamped(doc.text.len_chars());
                    doc.preferred_column = None;
                    self.after_changes(id, &applied);
                    self.set_secondary_selections(id, after.secondary);
                    // The same completion and signature-help triggers as
                    // typing in the core's own editor.
                    match typing {
                        Typing::Typed(text) => self.semantics_typed(id, Some(&text), false),
                        Typing::Deleted => self.semantics_typed(id, None, true),
                        Typing::Other => self.semantics_caret_moved(id),
                    }
                }
                // `plan` validated the same ranges on the same text.
                Err(err) => unreachable!("validated replica edit rejected: {err}"),
            }
        }
        if let (Some(txn), Some(doc)) = (txn, self.documents.get_mut(&id)) {
            let revision = doc.text.revision();
            doc.feed.remember_txn(txn, TxnStatus::Applied(revision));
        }
        Ok(SyncOutcome::Applied(
            self.replica_state(id).expect("document exists"),
        ))
    }

    /// Undo (or redo) in the core's history for a replica at `base`. A
    /// replica that is behind gets the changes first and nothing is done,
    /// so undo never acts on text the user has not seen. A repeated
    /// transaction id is not undone twice.
    pub fn replica_history(
        &mut self,
        id: DocumentId,
        base: Revision,
        txn: Option<&str>,
        redo: bool,
    ) -> Result<HistoryOutcome, ReplicaError> {
        if let Some(txn) = txn {
            check_txn(txn)?;
        }
        let doc = self
            .documents
            .get(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
        let current = doc.text.revision();
        match txn.map_or(TxnStatus::Unknown, |t| doc.feed.txn(t)) {
            TxnStatus::Applied(_) => {
                return Ok(HistoryOutcome::Done {
                    changes: self.replica_changes_since(id, base),
                    state: self.replica_state(id).expect("document exists"),
                });
            }
            TxnStatus::Abandoned => return Err(ReplicaError::Abandoned),
            TxnStatus::Unknown => {}
        }
        if base > current {
            return Err(ReplicaError::FutureRevision(base.0));
        }
        if base != current {
            let state = self.replica_state(id).expect("document exists");
            return Ok(match self.replica_changes_since(id, base) {
                Some(changes) => HistoryOutcome::Behind { changes, state },
                None => HistoryOutcome::Resync(state),
            });
        }
        if redo {
            self.redo(id);
        } else {
            self.undo(id);
        }
        if let (Some(txn), Some(doc)) = (txn, self.documents.get_mut(&id)) {
            let revision = doc.text.revision();
            doc.feed.remember_txn(txn, TxnStatus::Applied(revision));
        }
        Ok(HistoryOutcome::Done {
            changes: self.replica_changes_since(id, base),
            state: self.replica_state(id).expect("document exists"),
        })
    }

    /// What the core knows about `txn` for this document.
    pub fn replica_txn_status(&self, id: DocumentId, txn: &str) -> Result<TxnStatus, ReplicaError> {
        check_txn(txn)?;
        let doc = self
            .documents
            .get(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
        Ok(doc.feed.txn(txn))
    }

    /// Record that `txn` was carried out at the current revision (for
    /// operations outside this module, such as a save).
    pub fn replica_record_txn(&mut self, id: DocumentId, txn: &str) -> Result<(), ReplicaError> {
        check_txn(txn)?;
        let doc = self
            .documents
            .get_mut(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
        let revision = doc.text.revision();
        doc.feed.remember_txn(txn, TxnStatus::Applied(revision));
        Ok(())
    }

    /// For a replica that restarted with a journal: was `txn` applied?
    /// An unknown id is marked abandoned, so a copy of that request that
    /// arrives later is refused rather than applied after the journal.
    pub fn replica_txn_probe(
        &mut self,
        id: DocumentId,
        txn: &str,
    ) -> Result<TxnStatus, ReplicaError> {
        check_txn(txn)?;
        let doc = self
            .documents
            .get_mut(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
        let status = doc.feed.txn(txn);
        if status == TxnStatus::Unknown {
            doc.feed.remember_txn(txn, TxnStatus::Abandoned);
        }
        Ok(status)
    }

    /// Content check for an idle replica: FNV-1a (64 bit) over the UTF-16
    /// code units of the text, with the revision it describes. Linear in
    /// the document; meant for occasional checks, not every keystroke.
    pub fn replica_digest(&self, id: DocumentId) -> Option<(Revision, u64)> {
        let doc = self.documents.get(&id)?;
        Some((doc.text.revision(), utf16_digest(doc.text.rope())))
    }

    /// Keep the feeds of all documents within [`MAX_TOTAL_FEED_BYTES`] by
    /// trimming the largest first.
    pub(crate) fn trim_replica_feeds(&mut self) {
        let mut total: usize = self.documents.values().map(|d| d.feed.bytes()).sum();
        while total > MAX_TOTAL_FEED_BYTES {
            let Some(largest) = self.documents.values_mut().max_by_key(|d| d.feed.bytes()) else {
                break;
            };
            let before = largest.feed.bytes();
            let excess = total - MAX_TOTAL_FEED_BYTES;
            largest
                .feed
                .trim_to(before.saturating_sub(excess.max(before / 2)));
            let after = largest.feed.bytes();
            if after == before {
                break;
            }
            total -= before - after;
        }
    }

    /// Bytes held by all change feeds (for tests and diagnostics).
    pub fn replica_feed_bytes(&self) -> usize {
        self.documents.values().map(|d| d.feed.bytes()).sum()
    }
}

/// FNV-1a over UTF-16 code units, the same function as the client's.
pub fn utf16_digest(rope: &Rope) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut units = [0u16; 2];
    for chunk in rope.chunks() {
        for ch in chunk.chars() {
            for unit in ch.encode_utf16(&mut units).iter() {
                hash ^= u64::from(*unit);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

/// Validate every update on a scratch rope and convert to char offsets.
/// What a replica update did, for the semantic typing hooks.
#[derive(Debug, PartialEq, Eq)]
enum Typing {
    /// Typed text: the inserted text up to the caret, so an auto-closed
    /// pair (`()` with the caret between) counts as typing `(`.
    Typed(String),
    Deleted,
    Other,
}

fn typing_of(edits: &[Edit], hint: EditGroupHint, head: usize) -> Typing {
    match hint {
        EditGroupHint::Deleting if edits.iter().all(|e| e.text.is_empty()) => Typing::Deleted,
        EditGroupHint::Typing => {
            let Some(first) = edits.first() else {
                return Typing::Other;
            };
            if first.text.is_empty() || edits.iter().any(|e| e.text != first.text) {
                return Typing::Other;
            }
            let len = first.text.chars().count();
            // One edit: the caret ends inside or after the inserted text.
            let typed = if edits.len() == 1
                && head > first.range.start
                && head - first.range.start <= len
            {
                first.text.chars().take(head - first.range.start).collect()
            } else {
                first.text.clone()
            };
            Typing::Typed(typed)
        }
        _ => Typing::Other,
    }
}

fn plan(mut scratch: Rope, updates: &[ReplicaUpdate]) -> Result<Vec<Planned>, ReplicaError> {
    let mut planned = Vec::with_capacity(updates.len());
    for (index, update) in updates.iter().enumerate() {
        let invalid = |reason| ReplicaError::Invalid {
            update: index,
            reason,
        };
        let mut edits = Vec::with_capacity(update.changes.len());
        let mut previous_end = 0usize;
        for (i, change) in update.changes.iter().enumerate() {
            if change.from_utf16 > change.to_utf16 {
                return Err(invalid("range end before start"));
            }
            if i > 0 && change.from_utf16 < previous_end {
                return Err(invalid("changes overlap or are out of order"));
            }
            previous_end = change.to_utf16;
            let from = ide_text::checked_utf16_offset_to_char(&scratch, change.from_utf16)
                .ok_or_else(|| invalid("start outside the text or inside a surrogate pair"))?;
            let to = ide_text::checked_utf16_offset_to_char(&scratch, change.to_utf16)
                .ok_or_else(|| invalid("end outside the text or inside a surrogate pair"))?;
            if from == to && change.insert.is_empty() {
                continue;
            }
            edits.push(Edit::replace(from..to, change.insert.clone()));
        }
        // Apply in descending order so every range stays in the
        // coordinates of the text before this update.
        edits.reverse();
        for edit in &edits {
            if edit.range.start < edit.range.end {
                scratch.remove(edit.range.clone());
            }
            if !edit.text.is_empty() {
                scratch.insert(edit.range.start, &edit.text);
            }
        }
        let range = |(anchor, head): (usize, usize)| -> Result<Selection, ReplicaError> {
            let anchor = ide_text::checked_utf16_offset_to_char(&scratch, anchor)
                .ok_or_else(|| invalid("selection outside the text"))?;
            let head = ide_text::checked_utf16_offset_to_char(&scratch, head)
                .ok_or_else(|| invalid("selection outside the text"))?;
            Ok(Selection { anchor, head })
        };
        let selection = match update.selection {
            None => None,
            Some(primary) => {
                let secondary = update.secondary.as_deref().unwrap_or_default();
                if secondary.len() >= MAX_SELECTION_RANGES {
                    return Err(invalid("too many selection ranges"));
                }
                let secondary = secondary
                    .iter()
                    .map(|&r| range(r))
                    .collect::<Result<_, _>>()?;
                Some(SelectionSet::new(range(primary)?, secondary))
            }
        };
        planned.push(Planned {
            edits,
            selection,
            hint: update.hint,
            seal_before: update.seal_before,
        });
    }
    Ok(planned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(at: usize, text: &str) -> Edit {
        Edit::replace(at..at, text.to_owned())
    }

    #[test]
    fn typing_is_the_text_up_to_the_caret() {
        let typed = |edits: &[Edit], hint, head| typing_of(edits, hint, head);
        assert_eq!(
            typed(&[insert(3, "a")], EditGroupHint::Typing, 4),
            Typing::Typed("a".into())
        );
        // Auto-closed pair: the caret sits between.
        assert_eq!(
            typed(&[insert(3, "()")], EditGroupHint::Typing, 4),
            Typing::Typed("(".into())
        );
        // Multi-cursor typing of the same text.
        assert_eq!(
            typed(&[insert(1, "."), insert(5, ".")], EditGroupHint::Typing, 7),
            Typing::Typed(".".into())
        );
        assert_eq!(
            typed(&[insert(1, "a"), insert(5, "b")], EditGroupHint::Typing, 7),
            Typing::Other
        );
        assert_eq!(
            typed(
                &[Edit::replace(2..3, String::new())],
                EditGroupHint::Deleting,
                2
            ),
            Typing::Deleted
        );
        assert_eq!(
            typed(&[insert(3, "pasted")], EditGroupHint::Standalone, 9),
            Typing::Other
        );
    }
}
