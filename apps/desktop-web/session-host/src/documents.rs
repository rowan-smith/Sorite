//! Document commands: open, sync, undo/redo, save, close and syntax spans.
//! All run on the session owner; every input is validated here or by
//! `ide_core::replica`.

use ide_core::documents::DocumentId;
use ide_core::replica::{
    FeedEntry, HistoryOutcome, ReplicaChange, ReplicaError, ReplicaLimits, ReplicaState,
    ReplicaUpdate, SyncOutcome, TxnStatus,
};
use ide_core::text::{EditGroupHint, Revision};
use serde::{Deserialize, Serialize};

use crate::owner::{MAX_PENDING_OPENS, MAX_REQUEST_ID, Owner, PendingOpen, Responder};
use crate::protocol::{BridgeError, Event};
use ide_core::OpenRequest;
use ide_core::documents::SaveError;

/// Lines of syntax spans per request (a few screens).
pub const MAX_SPAN_LINES: usize = 2000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireState {
    pub revision: String,
    pub len_utf16: usize,
    pub dirty: bool,
    pub selection: (usize, usize),
    /// Further selections of record (multi-cursor), UTF-16 `(anchor, head)`.
    pub secondary: Vec<(usize, usize)>,
}

impl From<ReplicaState> for WireState {
    fn from(s: ReplicaState) -> Self {
        Self {
            revision: s.revision.0.to_string(),
            len_utf16: s.len_utf16,
            dirty: s.dirty,
            selection: s.selection,
            secondary: s.secondary,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDocument {
    pub doc: String,
    pub path: String,
    pub language: String,
    pub text: String,
    pub state: WireState,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireChange {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// Bytes a queued `sync_document` request holds, for the owner's queued
/// payload budget ([`crate::owner::OwnerHandle::reserve_payload`]): the
/// inserted text plus a fixed cost per change, update and selection range.
pub fn sync_payload_bytes(updates: &[WireUpdate]) -> usize {
    const PER_ITEM: usize = 32;
    updates.iter().fold(0usize, |total, u| {
        let changes = u.changes.iter().fold(0usize, |sum, c| {
            sum.saturating_add(c.insert.len()).saturating_add(PER_ITEM)
        });
        let ranges = u.secondary.as_ref().map_or(0, Vec::len).saturating_add(1);
        total
            .saturating_add(changes)
            .saturating_add(ranges.saturating_mul(PER_ITEM))
            .saturating_add(PER_ITEM)
    })
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireHint {
    Typing,
    Deleting,
    Standalone,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireUpdate {
    pub changes: Vec<WireChange>,
    pub hint: WireHint,
    #[serde(default)]
    pub seal: bool,
    pub selection: Option<(usize, usize)>,
    /// Further selections after the update (multi-cursor); only read with
    /// `selection`. At most 999 (`ide_text::MAX_SELECTION_RANGES` - 1).
    #[serde(default)]
    pub secondary: Option<Vec<(usize, usize)>>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireFeedEntry {
    pub revision: String,
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

impl From<FeedEntry> for WireFeedEntry {
    fn from(e: FeedEntry) -> Self {
        Self {
            revision: e.revision.0.to_string(),
            from: e.from_utf16,
            to: e.to_utf16,
            insert: e.insert,
        }
    }
}

/// Answer to every request that carries a base revision.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SyncReply {
    /// The request's own updates were applied.
    Applied { state: WireState },
    /// The document moved since the base: nothing was done. Apply these
    /// changes, rebase local edits and send the request again.
    Behind {
        changes: Vec<WireFeedEntry>,
        state: WireState,
    },
    /// The requested operation (undo, redo) produced these changes.
    Changes {
        changes: Vec<WireFeedEntry>,
        state: WireState,
    },
    /// Replace the replica with this text.
    Resync { text: String, state: WireState },
    /// The request's transaction was applied earlier (its reply was lost)
    /// and brought the document to `applied`. `changes` came after it; if
    /// `None`, take a snapshot.
    Duplicate {
        applied: String,
        changes: Option<Vec<WireFeedEntry>>,
        state: WireState,
    },
    /// A save started at `state.revision`; `saved` or `saveFailed` follows.
    Saving { state: WireState },
    /// Save As wrote the text at `state.revision` to `path` (workspace
    /// relative); the document now lives there, in `language`.
    SavedAs {
        path: String,
        language: String,
        state: WireState,
    },
}

/// Unsaved changes kept from an earlier session.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecoverableBuffer {
    pub key: String,
    /// Workspace-relative path, or the buffer's name if untitled.
    pub path: String,
    pub untitled: bool,
    /// Seconds since the Unix epoch.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub saved_at: u64,
}

pub fn parse_u64(value: &str, what: &str) -> Result<u64, BridgeError> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BridgeError::invalid(format!(
            "{what} must be a decimal string"
        )));
    }
    value
        .parse()
        .map_err(|_| BridgeError::invalid(format!("{what} out of range")))
}

impl Owner {
    pub fn document_id(&self, doc: &str) -> Result<DocumentId, BridgeError> {
        let raw = parse_u64(doc, "doc")?;
        self.ide
            .documents()
            .find(|d| d.id.as_u64() == raw)
            .map(|d| d.id)
            .ok_or_else(|| BridgeError::NotFound("document".into()))
    }

    fn state(&self, id: DocumentId) -> WireState {
        self.ide.replica_state(id).expect("document exists").into()
    }

    fn remember(&mut self, id: DocumentId) {
        if let Some(doc) = self.ide.document(id) {
            self.known.insert(id, doc.revision().0);
            self.paths.insert(id, doc.path.clone());
            self.disk_seen.entry(id).or_insert(None);
            if !self.language_seen.contains_key(&id) {
                let status = self.status_of(id);
                self.language_seen.insert(id, status);
            }
        }
    }

    /// Open a document. The file is read in the background (the owner
    /// keeps serving other requests); `reply` is called when it is open
    /// or the read failed.
    pub fn open_document(
        &mut self,
        relative: &str,
        request: Option<String>,
        reply: Responder<OpenedDocument>,
    ) {
        if request
            .as_ref()
            .is_some_and(|r| r.is_empty() || r.len() > MAX_REQUEST_ID)
        {
            return reply(Err(BridgeError::invalid(
                "request id must be 1 to 64 bytes",
            )));
        }
        let path = match self.resolve_relative(relative) {
            Ok(path) => path,
            Err(err) => return reply(Err(err)),
        };
        // The host's early open of the command-line file (H07): answer
        // this request when it finishes instead of reading the file twice.
        if let Some(early) = self
            .pending_opens
            .iter_mut()
            .find(|p| p.prefetch && p.reply.is_none() && p.path == path)
        {
            early.prefetch = false;
            early.reply = Some(reply);
            early.request = request;
            early.relative = relative.to_owned();
            return;
        }
        if self.pending_opens.len() >= MAX_PENDING_OPENS {
            return reply(Err(BridgeError::Busy));
        }
        match self.ide.open_file_async(&path) {
            Ok(OpenRequest::Existing(id)) => reply(Ok(self.opened(id, relative))),
            Ok(OpenRequest::Started) => self.pending_opens.push(PendingOpen {
                path,
                relative: relative.to_owned(),
                request,
                reply: Some(reply),
                prefetch: false,
            }),
            Err(_) => reply(Err(BridgeError::Busy)),
        }
    }

    /// Answer opens whose background read finished.
    pub(crate) fn finish_opens(&mut self) {
        let mut i = 0;
        while i < self.pending_opens.len() {
            if self.ide.is_opening(&self.pending_opens[i].path) {
                i += 1;
                continue;
            }
            let open = self.pending_opens.swap_remove(i);
            let found = self
                .ide
                .documents()
                .find(|d| d.path == open.path)
                .map(|d| d.id);
            let Some(reply) = open.reply else {
                if open.prefetch {
                    // Read before the page asked: keep it for its open.
                    continue;
                }
                // Cancelled: close the document again unless the frontend
                // holds it or another open of the same file is waiting.
                let wanted = self
                    .pending_opens
                    .iter()
                    .any(|p| p.path == open.path && p.reply.is_some());
                if let Some(id) = found
                    && !wanted
                    && !self.views.contains_key(&id)
                {
                    let _ = self.ide.close_document(id, false);
                }
                continue;
            };
            match found {
                Some(id) => {
                    let opened = self.opened(id, &open.relative);
                    reply(Ok(opened));
                }
                None => reply(Err(BridgeError::Refused(format!(
                    "could not open {}",
                    open.relative
                )))),
            }
        }
    }

    pub(crate) fn opened(&mut self, id: DocumentId, relative: &str) -> OpenedDocument {
        self.remember(id);
        // Each open answered is one view; the core document stays open
        // until the last view closes.
        *self.views.entry(id).or_insert(0) += 1;
        let doc = self.ide.document(id).expect("open");
        let (text, state) = self.ide.replica_snapshot(id).expect("open");
        OpenedDocument {
            doc: id.as_u64().to_string(),
            path: relative.to_owned(),
            language: doc.language.to_string(),
            text,
            state: state.into(),
        }
    }

    /// Close one view of a document. The core document closes with the
    /// last view (refused while it has unsaved changes, unless `force`).
    pub fn close_document(&mut self, doc: &str, force: bool) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        let views = self.views.get(&id).copied().unwrap_or(0);
        if views > 1 {
            self.views.insert(id, views - 1);
            return Ok(());
        }
        self.ide
            .close_document(id, force)
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        self.forget_document(id);
        Ok(())
    }

    /// Changes since `base` if the client is behind, else `None`.
    fn catch_up(&self, id: DocumentId, base: Revision) -> Option<SyncReply> {
        let current = self.ide.document(id)?.revision();
        if base == current {
            return None;
        }
        Some(match self.ide.replica_changes_since(id, base) {
            Some(changes) => SyncReply::Behind {
                changes: changes.into_iter().map(Into::into).collect(),
                state: self.state(id),
            },
            None => self.resync(id),
        })
    }

    fn resync(&self, id: DocumentId) -> SyncReply {
        let (text, state) = self.ide.replica_snapshot(id).expect("document exists");
        SyncReply::Resync {
            text,
            state: state.into(),
        }
    }

    pub fn sync_document(
        &mut self,
        doc: &str,
        base: &str,
        txn: Option<&str>,
        updates: Vec<WireUpdate>,
    ) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        let typed = updates.iter().any(|u| !u.changes.is_empty());
        let updates = updates
            .into_iter()
            .map(|u| ReplicaUpdate {
                changes: u
                    .changes
                    .into_iter()
                    .map(|c| ReplicaChange {
                        from_utf16: c.from,
                        to_utf16: c.to,
                        insert: c.insert,
                    })
                    .collect(),
                hint: match u.hint {
                    WireHint::Typing => EditGroupHint::Typing,
                    WireHint::Deleting => EditGroupHint::Deleting,
                    WireHint::Standalone => EditGroupHint::Standalone,
                },
                seal_before: u.seal,
                selection: u.selection,
                secondary: u.secondary,
            })
            .collect();
        let outcome = self
            .ide
            .sync_replica(id, base, txn, updates, ReplicaLimits::default())
            .map_err(replica_error)?;
        if typed && matches!(outcome, SyncOutcome::Applied(_)) {
            // Automatic inline suggestions wait for a typing pause.
            self.ai_typed(id);
        }
        let reply = match outcome {
            SyncOutcome::Applied(state) => SyncReply::Applied {
                state: state.into(),
            },
            SyncOutcome::Behind { changes, state } => SyncReply::Behind {
                changes: changes.into_iter().map(Into::into).collect(),
                state: state.into(),
            },
            SyncOutcome::Resync(_) => self.resync(id),
            SyncOutcome::Duplicate {
                applied,
                changes,
                state,
            } => SyncReply::Duplicate {
                applied: applied.0.to_string(),
                changes: changes.map(|c| c.into_iter().map(Into::into).collect()),
                state: state.into(),
            },
        };
        self.remember(id);
        Ok(reply)
    }

    /// Undo or redo in the core's history. A client that is behind gets
    /// the changes first and must retry, so undo never acts on text the
    /// user has not seen; a repeated transaction is not done twice.
    pub fn history(
        &mut self,
        doc: &str,
        base: &str,
        txn: Option<&str>,
        redo: bool,
    ) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        let outcome = self
            .ide
            .replica_history(id, base, txn, redo)
            .map_err(replica_error)?;
        let reply = match outcome {
            HistoryOutcome::Done {
                changes: Some(changes),
                state,
            } => SyncReply::Changes {
                changes: changes.into_iter().map(Into::into).collect(),
                state: state.into(),
            },
            HistoryOutcome::Behind { changes, state } => SyncReply::Behind {
                changes: changes.into_iter().map(Into::into).collect(),
                state: state.into(),
            },
            HistoryOutcome::Done { changes: None, .. } | HistoryOutcome::Resync(_) => {
                self.resync(id)
            }
        };
        self.remember(id);
        Ok(reply)
    }

    /// Save the text at `base`. The client flushes its edits first; if the
    /// document moved since, nothing is saved and the changes come back.
    /// A repeated transaction (lost reply) does not save again.
    pub fn save_document(
        &mut self,
        doc: &str,
        base: &str,
        txn: Option<&str>,
    ) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        if let Some(txn) = txn
            && let TxnStatus::Applied(_) = self
                .ide
                .replica_txn_status(id, txn)
                .map_err(replica_error)?
        {
            return Ok(SyncReply::Saving {
                state: self.state(id),
            });
        }
        if let Some(reply) = self.catch_up(id, base) {
            return Ok(reply);
        }
        // Format on save (per language) runs first; the save follows the
        // formatter's answer, whatever it is.
        self.ide
            .save_formatted_async(id)
            .map_err(|_| BridgeError::Busy)?;
        if let Some(txn) = txn {
            self.ide
                .replica_record_txn(id, txn)
                .map_err(replica_error)?;
        }
        Ok(SyncReply::Saving {
            state: self.state(id),
        })
    }

    /// Save As: write the text at `base` to a new file `relative` (inside
    /// the workspace, not existing yet) and continue editing it there. Like
    /// save, a client that is behind gets the changes first; a repeated
    /// transaction answers from the document's current place.
    pub fn save_document_as(
        &mut self,
        doc: &str,
        base: &str,
        txn: Option<&str>,
        relative: &str,
    ) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        if let Some(txn) = txn
            && let TxnStatus::Applied(_) = self
                .ide
                .replica_txn_status(id, txn)
                .map_err(replica_error)?
        {
            return Ok(self.saved_as(id));
        }
        if let Some(reply) = self.catch_up(id, base) {
            return Ok(reply);
        }
        let target = self.resolve_new(relative)?;
        self.ide.save_as(id, &target).map_err(|err| match err {
            SaveError::InProgress { .. } => BridgeError::Busy,
            other => BridgeError::Refused(other.to_string()),
        })?;
        if let Some(txn) = txn {
            self.ide
                .replica_record_txn(id, txn)
                .map_err(replica_error)?;
        }
        let reply = self.saved_as(id);
        if let SyncReply::SavedAs { path, language, .. } = &reply {
            // Other views of the document follow it to its new name.
            self.emit(Event::DocumentRenamed {
                doc: doc.to_owned(),
                path: path.clone(),
                language: language.clone(),
            });
        }
        self.remember(id);
        Ok(reply)
    }

    fn saved_as(&self, id: DocumentId) -> SyncReply {
        let doc = self.ide.document(id).expect("exists");
        SyncReply::SavedAs {
            path: self.relative_of(&doc.path),
            language: doc.language.to_string(),
            state: self.state(id),
        }
    }

    /// Replace the text with the file on disk (in the background). Refused
    /// while the document has unsaved changes, unless `force` (the user
    /// chose to discard them). The new text reaches every view as
    /// `documentChanged`; edits made meanwhile win and the reload is
    /// dropped with a notice.
    pub fn reload_document(&mut self, doc: &str, force: bool) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        let document = self.ide.document(id).expect("exists");
        if document.is_dirty() && !force {
            return Err(BridgeError::Refused(format!(
                "{} has unsaved changes",
                document.file_name()
            )));
        }
        self.ide.reload_async(id).map_err(|_| BridgeError::Busy)
    }

    /// Unsaved changes from earlier sessions that crashed or quit without
    /// saving, for the open folder (and untitled buffers), newest first.
    pub fn list_recoverable(&self) -> Vec<RecoverableBuffer> {
        self.ide
            .recoverable()
            .iter()
            .map(|b| RecoverableBuffer {
                key: b.key.clone(),
                path: self.relative_of(&b.path),
                untitled: b.untitled,
                saved_at: b
                    .saved_at
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()),
            })
            .collect()
    }

    /// Open a recovered snapshot as unsaved changes (one view). The file on
    /// disk is never written; if it changed since, the text opens as an
    /// untitled buffer (with a notice) to be saved with Save As.
    pub fn recover_document(&mut self, key: &str) -> Result<OpenedDocument, BridgeError> {
        if key.is_empty() || key.len() > 256 {
            return Err(BridgeError::invalid("recovery key length"));
        }
        let id = self.ide.recover(key).map_err(BridgeError::Refused)?;
        let path = self.ide.document(id).expect("recovered").path.clone();
        let relative = self.relative_of(&path);
        Ok(self.opened(id, &relative))
    }

    /// Delete a snapshot from an earlier session (the user chose to).
    pub fn discard_recovery(&mut self, key: &str) -> Result<(), BridgeError> {
        if key.is_empty() || key.len() > 256 {
            return Err(BridgeError::invalid("recovery key length"));
        }
        self.ide.discard_recovery(key);
        Ok(())
    }

    /// Full text for a replica that diverged or is starting again.
    pub fn document_snapshot(&mut self, doc: &str) -> Result<Snapshot, BridgeError> {
        let id = self.document_id(doc)?;
        let (text, state) = self.ide.replica_snapshot(id).expect("exists");
        self.remember(id);
        Ok(Snapshot {
            text,
            state: state.into(),
        })
    }

    /// After a WebView reload: was the journal's in-flight transaction
    /// applied? An unknown one is abandoned, so a late copy is refused.
    pub fn probe_transaction(&mut self, doc: &str, txn: &str) -> Result<TxnProbe, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(
            match self.ide.replica_txn_probe(id, txn).map_err(replica_error)? {
                TxnStatus::Applied(revision) => TxnProbe::Applied {
                    revision: revision.0.to_string(),
                },
                TxnStatus::Abandoned | TxnStatus::Unknown => TxnProbe::NotApplied,
            },
        )
    }

    /// Content digest of the current text (see `ide_core::replica`).
    pub fn document_digest(&self, doc: &str) -> Result<Digest, BridgeError> {
        let id = self.document_id(doc)?;
        let (revision, digest) = self.ide.replica_digest(id).expect("exists");
        Ok(Digest {
            revision: revision.0.to_string(),
            digest: format!("{digest:016x}"),
        })
    }

    pub fn document_state(&self, doc: &str) -> Result<WireState, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self.state(id))
    }

    /// Syntax classes for `lines`, in UTF-16 offsets, for the current
    /// revision (returned so the client can drop stale answers).
    pub fn syntax_spans(
        &self,
        doc: &str,
        from_line: usize,
        to_line: usize,
    ) -> Result<SpansReply, BridgeError> {
        let id = self.document_id(doc)?;
        if to_line < from_line || to_line - from_line > MAX_SPAN_LINES {
            return Err(BridgeError::invalid("line range"));
        }
        let document = self.ide.document(id).expect("exists");
        let text = &document.text;
        let spans = self
            .ide
            .syntax_spans(id, from_line..to_line)
            .into_iter()
            .map(|(range, class)| {
                (
                    text.char_to_utf16_offset(range.start),
                    text.char_to_utf16_offset(range.end),
                    class.key(),
                )
            })
            .collect();
        Ok(SpansReply {
            revision: text.revision().0.to_string(),
            spans,
        })
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub text: String,
    pub state: WireState,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpansReply {
    pub revision: String,
    #[cfg_attr(feature = "ts", ts(type = "[number, number, string][]"))]
    pub spans: Vec<(usize, usize, &'static str)>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TxnProbe {
    Applied { revision: String },
    NotApplied,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Digest {
    pub revision: String,
    /// 64-bit FNV-1a as 16 hex digits.
    pub digest: String,
}

fn replica_error(e: ReplicaError) -> BridgeError {
    match e {
        ReplicaError::UnknownDocument => BridgeError::NotFound("document".into()),
        other => BridgeError::invalid(other.to_string()),
    }
}
