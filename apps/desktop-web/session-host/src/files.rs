//! The explorer and file operations: the core's lazily loaded tree, read
//! one folder at a time, and its checked create, rename and delete. Paths
//! from the page are workspace-relative and are only looked up in the tree
//! the core listed or handed to the core's own checks; nothing here reads
//! the file system.
//!
//! Open documents follow the core: a rename moves them (`documentRenamed`),
//! a delete closes them (`documentClosed`), and a created file opens
//! (`navigate`). The page re-reads the folders it shows on
//! `explorerChanged`.

use std::path::{Path, PathBuf};

use ide_core::documents::DocumentId;
use ide_core::fileops::FileOpError;
use ide_core::workspace::NodeKind;
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Entries returned for one folder (the core shows at most
/// `MAX_ENTRIES_PER_DIR` and counts the rest).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireEntry {
    pub name: String,
    /// Workspace-relative, `/`-separated.
    pub path: String,
    pub folder: bool,
    pub symlink: bool,
    /// Ignored by version control rules and not tracked: shown dimmed,
    /// still opens.
    pub ignored: bool,
    /// Version control badge (None while version control is off or the
    /// entry is unchanged).
    pub vcs: Option<crate::vcs::WireVcsBadge>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FolderReply {
    /// Being read; `explorerChanged` follows.
    Loading,
    Listed {
        entries: Vec<WireEntry>,
        /// Entries not listed (too many in one folder).
        omitted: usize,
        /// Why the folder could not be read or followed.
        error: Option<String>,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FileOpReply {
    /// Checked and running; the explorer and documents follow.
    Started { path: String },
    /// A document inside has unsaved changes: ask, then send `discard`.
    Unsaved { name: String },
}

impl Owner {
    /// `relative` as a path in the open folder, without touching the file
    /// system ("" is the folder itself).
    pub(crate) fn workspace_path(&self, relative: &str) -> Result<PathBuf, BridgeError> {
        let (root, path) = self.split_wire(relative)?;
        Ok(root.root().join(path))
    }

    /// Workspace-relative with `/` on every platform.
    pub(crate) fn wire_path(&self, path: &Path) -> String {
        self.relative_of(path)
    }

    /// A folder's entries, or `loading` while the core reads it.
    pub fn list_folder(&mut self, relative: &str) -> Result<FolderReply, BridgeError> {
        if relative.is_empty() && self.ide.roots().len() > 1 {
            // The workspace itself: its folders, in order.
            return Ok(FolderReply::Listed {
                entries: self
                    .ide
                    .roots()
                    .iter()
                    .map(|r| WireEntry {
                        name: r.label().to_owned(),
                        path: r.label().to_owned(),
                        folder: true,
                        symlink: false,
                        ignored: false,
                        vcs: self.vcs_badge(r.root()),
                    })
                    .collect(),
                omitted: 0,
                error: None,
            });
        }
        let (root, inside) = self.split_wire(relative)?;
        let path = root.root().join(inside);
        let root_id = root.id();
        let tree = &root.tree;
        let id = tree
            .find(&path)
            .ok_or_else(|| BridgeError::NotFound("folder".into()))?;
        let node = tree.node(id);
        if node.kind != NodeKind::Directory {
            return Err(BridgeError::invalid("not a folder"));
        }
        let Some(children) = &node.children else {
            if !node.loading {
                self.ide
                    .expand_root_directory(root_id, id)
                    .map_err(|_| BridgeError::Busy)?;
            }
            return Ok(FolderReply::Loading);
        };
        let entries = children
            .iter()
            .map(|c| tree.node(*c))
            .map(|n| WireEntry {
                name: n.name.clone(),
                path: self.wire_path(&n.path),
                folder: n.kind == NodeKind::Directory,
                symlink: n.is_symlink,
                ignored: n.ignored,
                vcs: self.vcs_badge(&n.path),
            })
            .collect();
        Ok(FolderReply::Listed {
            entries,
            omitted: node.omitted,
            error: node.error.clone(),
        })
    }

    /// Create an empty file (it opens when created) or a folder in `dir`.
    pub fn create_entry(
        &mut self,
        dir: &str,
        name: &str,
        folder: bool,
    ) -> Result<FileOpReply, BridgeError> {
        let dir = self.workspace_path(dir)?;
        let created = if folder {
            self.ide.create_folder(&dir, name)
        } else {
            self.ide.create_file(&dir, name)
        };
        self.file_op(created)
    }

    /// Rename in place; open documents follow, unsaved edits included.
    pub fn rename_entry(&mut self, path: &str, name: &str) -> Result<FileOpReply, BridgeError> {
        let path = self.workspace_path(path)?;
        let renamed = self.ide.rename_path(&path, name);
        self.file_op(renamed)
    }

    /// Delete permanently (the page asks first). Documents inside close;
    /// unsaved edits there are refused unless `discard`.
    pub fn delete_entry(&mut self, path: &str, discard: bool) -> Result<FileOpReply, BridgeError> {
        let path = self.workspace_path(path)?;
        let deleted = self.ide.delete_path(&path, discard).map(|()| path);
        self.file_op(deleted)
    }

    fn file_op(
        &mut self,
        result: Result<PathBuf, FileOpError>,
    ) -> Result<FileOpReply, BridgeError> {
        match result {
            Ok(path) => Ok(FileOpReply::Started {
                path: self.wire_path(&path),
            }),
            Err(FileOpError::Unsaved(name)) => Ok(FileOpReply::Unsaved { name }),
            Err(FileOpError::Busy(_)) => Err(BridgeError::Busy),
            Err(FileOpError::NoWorkspace) => Err(BridgeError::NoWorkspace),
            Err(err) => Err(BridgeError::Refused(err.to_string())),
        }
    }

    /// After a poll: tell the page about tree changes, and about documents
    /// the core moved (rename) or closed (delete).
    pub(crate) fn report_file_changes(&mut self) {
        let version = self.tree_version();
        if version != self.tree_seen {
            self.tree_seen = version;
            self.emit(Event::ExplorerChanged);
        }
        let mut closed = Vec::new();
        let mut moved = Vec::new();
        for (id, path) in &mut self.paths {
            match self.ide.document(*id) {
                None => closed.push(*id),
                Some(doc) if doc.path != *path => {
                    *path = doc.path.clone();
                    moved.push((*id, doc.path.clone(), doc.language.to_string()));
                }
                Some(_) => {}
            }
        }
        for id in closed {
            self.forget_document(id);
            self.emit(Event::DocumentClosed {
                doc: id.as_u64().to_string(),
            });
        }
        for (id, path, language) in moved {
            let path = self.wire_path(&path);
            self.emit(Event::DocumentRenamed {
                doc: id.as_u64().to_string(),
                path,
                language,
            });
        }
    }

    pub(crate) fn tree_version(&self) -> u64 {
        // Any tree's change, or a folder added or removed, changes this.
        self.ide
            .roots()
            .iter()
            .fold(self.ide.roots_generation(), |acc, r| {
                acc.wrapping_mul(1_000_003).wrapping_add(r.tree.version())
            })
    }

    pub(crate) fn forget_document(&mut self, id: DocumentId) {
        self.known.remove(&id);
        self.views.remove(&id);
        self.paths.remove(&id);
        self.disk_seen.remove(&id);
        self.language_seen.remove(&id);
    }
}
