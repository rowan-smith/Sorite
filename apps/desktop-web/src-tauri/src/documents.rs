//! Document commands: open, sync, undo/redo, save, close and syntax spans.
//! All run on the session owner; every input is validated here or by
//! `ide_core::replica`.

use ide_core::documents::DocumentId;
use ide_core::replica::{
    FeedEntry, ReplicaChange, ReplicaError, ReplicaLimits, ReplicaState, ReplicaUpdate, SyncOutcome,
};
use ide_core::text::{EditGroupHint, Revision};
use serde::{Deserialize, Serialize};

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Lines of syntax spans per request (a few screens).
pub const MAX_SPAN_LINES: usize = 2000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireState {
    pub revision: String,
    pub len_utf16: usize,
    pub dirty: bool,
    pub selection: (usize, usize),
}

impl From<ReplicaState> for WireState {
    fn from(s: ReplicaState) -> Self {
        Self {
            revision: s.revision.0.to_string(),
            len_utf16: s.len_utf16,
            dirty: s.dirty,
            selection: s.selection,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDocument {
    pub doc: String,
    pub path: String,
    pub language: String,
    pub text: String,
    pub state: WireState,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireChange {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireHint {
    Typing,
    Deleting,
    Standalone,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireUpdate {
    pub changes: Vec<WireChange>,
    pub hint: WireHint,
    #[serde(default)]
    pub seal: bool,
    pub selection: Option<(usize, usize)>,
}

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
    /// A save started at `state.revision`; `saved` or `saveFailed` follows.
    Saving { state: WireState },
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
        }
    }

    pub fn open_document(&mut self, relative: &str) -> Result<OpenedDocument, BridgeError> {
        let path = self.resolve_relative(relative)?;
        let id = self
            .ide
            .open_file(&path)
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        self.remember(id);
        let doc = self.ide.document(id).expect("just opened");
        let (text, state) = self.ide.replica_snapshot(id).expect("just opened");
        Ok(OpenedDocument {
            doc: id.as_u64().to_string(),
            path: relative.to_owned(),
            language: doc.language.to_string(),
            text,
            state: state.into(),
        })
    }

    pub fn close_document(&mut self, doc: &str, force: bool) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        self.ide
            .close_document(id, force)
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        self.known.remove(&id);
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
        updates: Vec<WireUpdate>,
    ) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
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
            })
            .collect();
        let outcome = self
            .ide
            .sync_replica(id, base, updates, ReplicaLimits::default())
            .map_err(|e| match e {
                ReplicaError::UnknownDocument => BridgeError::NotFound("document".into()),
                other => BridgeError::invalid(other.to_string()),
            })?;
        let reply = match outcome {
            SyncOutcome::Applied(state) => SyncReply::Applied {
                state: state.into(),
            },
            SyncOutcome::Behind { changes, state } => SyncReply::Behind {
                changes: changes.into_iter().map(Into::into).collect(),
                state: state.into(),
            },
            SyncOutcome::Resync(_) => self.resync(id),
        };
        self.remember(id);
        Ok(reply)
    }

    /// Undo or redo in the core's history. A client that is behind gets
    /// the changes first and must retry, so undo never acts on text the
    /// user has not seen.
    pub fn history(&mut self, doc: &str, base: &str, redo: bool) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        if let Some(reply) = self.catch_up(id, base) {
            return Ok(reply);
        }
        if redo {
            self.ide.redo(id);
        } else {
            self.ide.undo(id);
        }
        let reply = match self.ide.replica_changes_since(id, base) {
            Some(changes) => SyncReply::Changes {
                changes: changes.into_iter().map(Into::into).collect(),
                state: self.state(id),
            },
            None => self.resync(id),
        };
        self.remember(id);
        Ok(reply)
    }

    /// Save the text at `base`. The client flushes its edits first; if the
    /// document moved since, nothing is saved and the changes come back.
    pub fn save_document(&mut self, doc: &str, base: &str) -> Result<SyncReply, BridgeError> {
        let id = self.document_id(doc)?;
        let base = Revision(parse_u64(base, "base")?);
        if let Some(reply) = self.catch_up(id, base) {
            return Ok(reply);
        }
        self.ide.save_async(id).map_err(|_| BridgeError::Busy)?;
        Ok(SyncReply::Saving {
            state: self.state(id),
        })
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

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub text: String,
    pub state: WireState,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpansReply {
    pub revision: String,
    pub spans: Vec<(usize, usize, &'static str)>,
}
