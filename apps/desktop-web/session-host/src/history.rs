//! Local history and file operations (Phase 3 task 004).
//!
//! Local history is the core's: opt-in per workspace folder, private
//! copies in the configuration directory, never uploaded. The page lists a
//! file's copies, reads one to compare it, and restores it through the
//! ordinary review (`reviewRequested`): nothing is written until the user
//! saves. Deleted files with copies can be restored the same way.
//!
//! File operations (move, copy, duplicate, create, delete) run as the
//! core's checked resource transactions: checked first (nothing is
//! overwritten, unsaved buffers are protected), run in order on a worker,
//! reported with what completed when a step fails, and undoable while
//! what they made is unchanged. `historyChanged` says that either list may
//! have changed.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ide_core::history::{FileHistory, HistoryEntry};
use ide_core::resources::{ResourceOp, ResourceTxnId, duplicate_name};
use ide_core::transaction::Conflict;
use serde::{Deserialize, Serialize};

use crate::files::FileOpReply;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Operations one request may carry (the core allows more for its own
/// callers; the page never needs them).
pub const MAX_WIRE_OPS: usize = 256;
/// File operations listed for undo (the core keeps at most 32).
const MAX_LISTED: usize = 32;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireHistoryEntry {
    /// Pass back to `history_text` and `history_restore`.
    pub id: String,
    /// Milliseconds since the Unix epoch.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub time: u64,
    pub label: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireHistory {
    /// History is off for the file's folder.
    Off { folder: String },
    /// The file is never copied (a secret or generated file, or excluded
    /// by the settings).
    Excluded {
        folder: String,
        enabled: bool,
        reason: String,
    },
    /// The store is being read; `historyChanged` follows.
    Loading { folder: String },
    /// Newest first. `enabled` is false when history was turned off after
    /// these copies were taken.
    Ready {
        folder: String,
        enabled: bool,
        entries: Vec<WireHistoryEntry>,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireHistoryText {
    /// Being read; `historyChanged` follows.
    Loading,
    Ready {
        text: String,
    },
    Failed {
        message: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireDeletedFile {
    /// Workspace-relative path the file had.
    pub path: String,
    /// Its newest copy.
    pub entry: WireHistoryEntry,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireDeletedFiles {
    Loading,
    Listed { files: Vec<WireDeletedFile> },
}

/// One file operation from the page; paths are workspace-relative.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireResourceOp {
    CreateFile {
        path: String,
    },
    CreateFolder {
        path: String,
    },
    Move {
        from: String,
        to: String,
    },
    Copy {
        from: String,
        to: String,
    },
    /// Copy next to itself as "name copy.ext" (or "name copy 2.ext"...).
    Duplicate {
        path: String,
    },
    Delete {
        path: String,
        discard: bool,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireFileOperation {
    /// Pass back to `undo_file_operation`.
    pub id: String,
    pub title: String,
    /// The steps, in order, with workspace-relative paths.
    pub steps: Vec<String>,
    pub completed: usize,
    /// "Step N of M failed: why".
    pub failed: Option<String>,
    pub running: bool,
    pub undone: bool,
    pub undoable: bool,
}

fn millis(entry: &HistoryEntry) -> u64 {
    entry
        .time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn wire_entry(entry: &HistoryEntry) -> WireHistoryEntry {
    WireHistoryEntry {
        id: entry.id.clone(),
        time: millis(entry),
        label: entry.label.clone(),
        bytes: entry.bytes,
    }
}

impl Owner {
    /// `historyChanged` when local history or the file operations changed.
    pub(crate) fn report_history_changes(&mut self) {
        let seen = (self.ide.history_version(), self.ide.resources_version());
        if seen != self.history_seen {
            self.history_seen = seen;
            self.emit(Event::HistoryChanged);
        }
    }

    /// The open root folder `folder` names ("" for a single folder).
    fn history_root(&self, folder: &str) -> Result<PathBuf, BridgeError> {
        let path = self.workspace_path(folder)?;
        self.ide
            .roots()
            .iter()
            .find(|r| r.root() == path)
            .map(|r| r.root().to_path_buf())
            .ok_or_else(|| BridgeError::NotFound("not a folder of the workspace".into()))
    }

    /// The wire name of the root folder that owns `path`.
    fn folder_of(&self, path: &Path) -> String {
        self.ide
            .owner_root(path)
            .map(|root| self.wire_path(root.root()))
            .unwrap_or_default()
    }

    /// A file's kept copies, newest first; starts reading the store.
    pub fn history_state(&mut self, path: &str) -> Result<WireHistory, BridgeError> {
        let path = self.workspace_path(path)?;
        let folder = self.folder_of(&path);
        let root = self.history_root(&folder)?;
        let enabled = self.ide.history_enabled(&root);
        Ok(match self.ide.file_history(&path) {
            FileHistory::Off => WireHistory::Off { folder },
            FileHistory::Excluded(reason) => WireHistory::Excluded {
                folder,
                enabled,
                reason: reason.to_owned(),
            },
            FileHistory::Loading => WireHistory::Loading { folder },
            FileHistory::Ready(entries) => WireHistory::Ready {
                folder,
                enabled,
                entries: entries.iter().rev().map(wire_entry).collect(),
            },
        })
    }

    /// Turn local history on or off for a workspace folder (existing
    /// copies stay until cleared).
    pub fn set_history_enabled(&mut self, folder: &str, enabled: bool) -> Result<(), BridgeError> {
        let root = self.history_root(folder)?;
        self.ide
            .set_history_enabled(&root, enabled)
            .map_err(BridgeError::Refused)?;
        self.report_history_changes();
        Ok(())
    }

    /// A kept copy's text, read in the background the first time.
    pub fn history_text(&mut self, id: &str) -> Result<WireHistoryText, BridgeError> {
        if id.len() > 128 {
            return Err(BridgeError::invalid("history id"));
        }
        match self.ide.history_text(id) {
            Some(Ok(text)) => Ok(WireHistoryText::Ready { text: text.clone() }),
            Some(Err(message)) => Ok(WireHistoryText::Failed {
                message: message.clone(),
            }),
            None => {
                self.ide
                    .request_history_text(id)
                    .map_err(BridgeError::NotFound)?;
                Ok(WireHistoryText::Loading)
            }
        }
    }

    /// Restore `path` to the copy `id` (read first with `history_text`)
    /// through the review; a deleted file comes back as a new unsaved file.
    pub fn history_restore(&mut self, path: &str, id: &str) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        let proposal = self
            .ide
            .propose_history_restore(&path, id)
            .map_err(BridgeError::Refused)?;
        self.start_review(proposal);
        Ok(())
    }

    /// Files with copies that are gone, newest copy each.
    pub fn history_deleted(&mut self) -> Result<WireDeletedFiles, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        Ok(match self.ide.deleted_with_history() {
            None => WireDeletedFiles::Loading,
            Some(files) => WireDeletedFiles::Listed {
                files: files
                    .iter()
                    .rev()
                    .take(500)
                    .map(|(path, entry)| WireDeletedFile {
                        path: self.wire_path(path),
                        entry: wire_entry(entry),
                    })
                    .collect(),
            },
        })
    }

    /// Remove kept copies of one workspace folder's files.
    pub fn clear_history(&mut self, folder: &str) -> Result<(), BridgeError> {
        let root = self.history_root(folder)?;
        self.ide.clear_history(Some(&root));
        self.report_history_changes();
        Ok(())
    }

    /// Check and start file operations as one transaction. Conflicts
    /// (an existing target, a missing source, a path outside the
    /// workspace) refuse everything; unsaved edits ask first.
    pub fn file_operation(
        &mut self,
        title: &str,
        ops: &[WireResourceOp],
    ) -> Result<FileOpReply, BridgeError> {
        if ops.is_empty() || ops.len() > MAX_WIRE_OPS {
            return Err(BridgeError::invalid("number of file operations"));
        }
        if title.len() > 200 {
            return Err(BridgeError::invalid("title"));
        }
        let mut core_ops = Vec::with_capacity(ops.len());
        for op in ops {
            core_ops.push(match op {
                WireResourceOp::CreateFile { path } => ResourceOp::CreateFile {
                    path: self.workspace_path(path)?,
                },
                WireResourceOp::CreateFolder { path } => ResourceOp::CreateFolder {
                    path: self.workspace_path(path)?,
                },
                WireResourceOp::Move { from, to } => ResourceOp::Move {
                    from: self.workspace_path(from)?,
                    to: self.workspace_path(to)?,
                },
                WireResourceOp::Copy { from, to } => ResourceOp::Copy {
                    from: self.workspace_path(from)?,
                    to: self.workspace_path(to)?,
                },
                WireResourceOp::Duplicate { path } => {
                    let from = self.workspace_path(path)?;
                    let to = duplicate_name(&from)
                        .ok_or_else(|| BridgeError::Refused("no free name for a copy".into()))?;
                    ResourceOp::Copy { from, to }
                }
                WireResourceOp::Delete { path, discard } => ResourceOp::Delete {
                    path: self.workspace_path(path)?,
                    discard_unsaved: *discard,
                },
            });
        }
        let last = core_ops.last().map(|op| match op {
            ResourceOp::CreateFile { path }
            | ResourceOp::CreateFolder { path }
            | ResourceOp::Delete { path, .. } => path.clone(),
            ResourceOp::Move { to, .. } | ResourceOp::Copy { to, .. } => to.clone(),
        });
        match self.ide.apply_resources(title, &core_ops, None) {
            Ok(_) => {
                self.report_history_changes();
                Ok(FileOpReply::Started {
                    path: last.map(|p| self.wire_path(&p)).unwrap_or_default(),
                })
            }
            Err(conflicts) => match conflicts.as_slice() {
                // Unsaved edits ask the user first (then `discard`).
                [Conflict::Unsaved(name)] => Ok(FileOpReply::Unsaved { name: name.clone() }),
                _ => Err(self.resource_refusal(&conflicts)),
            },
        }
    }

    fn resource_refusal(&self, conflicts: &[Conflict]) -> BridgeError {
        BridgeError::Refused(
            conflicts
                .iter()
                .take(10)
                .map(|c| self.relative_message(&c.to_string()))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    /// Core messages name absolute paths; the page shows relative ones.
    fn relative_message(&self, message: &str) -> String {
        let mut out = message.to_owned();
        for root in self.ide.roots() {
            let prefix = root.root().display().to_string();
            let label = self.wire_path(root.root());
            let replacement = if label.is_empty() {
                String::new()
            } else {
                format!("{label}/")
            };
            out = out.replace(
                &format!("{prefix}{}", std::path::MAIN_SEPARATOR),
                &replacement,
            );
        }
        out
    }

    /// A step for display, with workspace-relative paths.
    pub(crate) fn describe_op(&self, op: &ResourceOp) -> String {
        let p = |path: &Path| self.wire_path(path);
        match op {
            ResourceOp::CreateFile { path } => format!("Create file {}", p(path)),
            ResourceOp::CreateFolder { path } => format!("Create folder {}", p(path)),
            ResourceOp::Move { from, to } => format!("Move {} to {}", p(from), p(to)),
            ResourceOp::Copy { from, to } => format!("Copy {} to {}", p(from), p(to)),
            ResourceOp::Delete { path, .. } => format!("Delete {}", p(path)),
        }
    }

    /// Recent file operations, newest first.
    pub fn file_operations(&self) -> Vec<WireFileOperation> {
        self.ide
            .resource_transactions()
            .iter()
            .rev()
            .take(MAX_LISTED)
            .map(|r| WireFileOperation {
                id: r.id.0.to_string(),
                title: r.title.clone(),
                steps: r
                    .ops
                    .iter()
                    .take(50)
                    .map(|op| self.describe_op(op))
                    .collect(),
                completed: r.completed,
                failed: r.failed.as_ref().map(|(index, message)| {
                    format!(
                        "Step {} of {} failed: {}",
                        index + 1,
                        r.ops.len(),
                        self.relative_message(message)
                    )
                }),
                running: r.running,
                undone: r.undone,
                undoable: r.undoable(),
            })
            .collect()
    }

    /// Undo what a file operation completed (refused, changing nothing,
    /// if what it made changed since or holds unsaved edits).
    pub fn undo_file_operation(&mut self, id: &str) -> Result<(), BridgeError> {
        let id: u64 = id
            .parse()
            .map_err(|_| BridgeError::invalid("file operation id"))?;
        self.ide
            .undo_resources(ResourceTxnId(id))
            .map_err(|conflicts| self.resource_refusal(&conflicts))?;
        self.report_history_changes();
        Ok(())
    }
}
