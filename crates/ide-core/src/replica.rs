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

use std::collections::VecDeque;

use ide_text::{AppliedChange, Edit, EditGroupHint, Revision, Rope, Selection};

use super::{DocumentId, Ide};

/// Changes kept per document for replicas that are behind.
pub const MAX_FEED_ENTRIES: usize = 4096;
/// Inserted text kept per document in the feed.
pub const MAX_FEED_BYTES: usize = 4 * 1024 * 1024;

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
}

impl ChangeFeed {
    pub(crate) fn new(revision: Revision) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            floor: revision,
            last: revision,
        }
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
            self.bytes += change.inserted_text.len();
            self.entries.push_back(FeedEntry {
                revision: Revision(first + i as u64),
                from_utf16: change.start_utf16_offset,
                to_utf16: change.old_end_utf16_offset,
                insert: change.inserted_text.clone(),
            });
        }
        self.last = revision_after;
        while self.entries.len() > MAX_FEED_ENTRIES || self.bytes > MAX_FEED_BYTES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.insert.len();
            self.floor = old.revision;
        }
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
    selection: Option<Selection>,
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
    /// applied or none is.
    pub fn sync_replica(
        &mut self,
        id: DocumentId,
        base: Revision,
        updates: Vec<ReplicaUpdate>,
        limits: ReplicaLimits,
    ) -> Result<SyncOutcome, ReplicaError> {
        let doc = self
            .documents
            .get(&id)
            .ok_or(ReplicaError::UnknownDocument)?;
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
            let before = doc.selection;
            let after = update.selection.unwrap_or(before);
            if update.edits.is_empty() {
                doc.selection = after;
                continue;
            }
            match doc.text.apply(update.edits, before, after, update.hint) {
                Ok(applied) => {
                    doc.selection = after.clamped(doc.text.len_chars());
                    doc.preferred_column = None;
                    self.after_changes(id, &applied);
                }
                // `plan` validated the same ranges on the same text.
                Err(err) => unreachable!("validated replica edit rejected: {err}"),
            }
        }
        Ok(SyncOutcome::Applied(
            self.replica_state(id).expect("document exists"),
        ))
    }
}

/// Validate every update on a scratch rope and convert to char offsets.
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
        let selection = match update.selection {
            None => None,
            Some((anchor, head)) => {
                let anchor = ide_text::checked_utf16_offset_to_char(&scratch, anchor)
                    .ok_or_else(|| invalid("selection outside the text"))?;
                let head = ide_text::checked_utf16_offset_to_char(&scratch, head)
                    .ok_or_else(|| invalid("selection outside the text"))?;
                Some(Selection { anchor, head })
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
