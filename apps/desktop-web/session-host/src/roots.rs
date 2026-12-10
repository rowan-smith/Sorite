//! Multi-root workspaces on the wire: the folders of the workspace, their
//! own trust and sharing, adding, removing and reordering them, and saved
//! workspace files. The core decides everything (owner routing, epochs,
//! cancellation); this module names roots for the page and reports
//! changes.
//!
//! Paths on the wire stay strings relative to the workspace. With one root
//! they are relative to it, exactly as before multi-root; with two or more
//! the first segment is the root's label (`app/src/main.rs`). Labels are
//! unique and never change while a root is open, so a path keeps naming
//! the same file; when the number of roots crosses one, open documents get
//! `documentRenamed` with their new names.
//!
//! Folders and workspace files are only ever chosen in native dialogs by
//! the app host, never named by the page.

use std::path::{Component, Path, PathBuf};

use ide_core::roots::RootError;
use ide_core::trust::Permission;
use ide_core::workspace::{RootId, Workspace};
use serde::Serialize;

use crate::owner::{Owner, WorkspaceInfo, slash_path};
use crate::protocol::{BridgeError, Event};

/// One folder of the workspace, in order (the first is the primary root).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RootInfo {
    /// Stable while the folder stays open (decimal).
    pub id: String,
    /// Unique in the workspace; the first segment of wire paths when more
    /// than one folder is open.
    pub label: String,
    /// The folder's own name.
    pub name: String,
    pub trusted: bool,
    pub sharing: bool,
}

/// Answer to a change of the workspace's folders.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RootsReply {
    /// Done; the new state.
    Changed { workspace: WorkspaceInfo },
    /// Resolving in the background; `rootsChanged` (or, for a workspace
    /// file, `workspaceChanged`) follows, or a notice saying why not.
    Pending,
    /// Nothing changed: these documents have unsaved changes.
    Unsaved { paths: Vec<String> },
    /// The user closed the native dialog.
    Cancelled,
}

impl Owner {
    pub(crate) fn root_infos(&self) -> Vec<RootInfo> {
        self.ide
            .roots()
            .iter()
            .map(|r| RootInfo {
                id: r.id().0.to_string(),
                label: r.label().to_owned(),
                name: r.name().to_owned(),
                trusted: r.trust().is_trusted(),
                sharing: self
                    .ide
                    .root_permission(r.id(), Permission::ExternalSharing)
                    .is_some_and(|p| p.is_granted()),
            })
            .collect()
    }

    /// A root id from the page.
    pub fn parse_root(&self, id: &str) -> Result<RootId, BridgeError> {
        let id = id
            .parse::<u64>()
            .map(RootId)
            .map_err(|_| BridgeError::invalid("root id"))?;
        self.ide
            .root(id)
            .map(|_| id)
            .ok_or_else(|| BridgeError::NotFound("no folder with that id is open".into()))
    }

    /// The folder of a root, for a native confirmation the host shows.
    pub fn root_folder(&self, id: &str) -> Result<PathBuf, BridgeError> {
        let id = self.parse_root(id)?;
        Ok(self.ide.root(id).expect("checked").root().to_path_buf())
    }

    fn multi_root(&self) -> bool {
        self.ide.roots().len() > 1
    }

    /// A canonical path as the page names it: relative to its owning root
    /// (prefixed with that root's label when several are open), or the
    /// file name for a buffer outside every root.
    pub(crate) fn wire_path_of(&self, path: &Path) -> String {
        let Some(root) = self.ide.owner_root(path) else {
            return slash_path(Path::new(path.file_name().unwrap_or(path.as_os_str())));
        };
        let relative = path.strip_prefix(root.root()).unwrap_or(Path::new(""));
        if !self.multi_root() {
            return slash_path(relative);
        }
        if relative.as_os_str().is_empty() {
            root.label().to_owned()
        } else {
            format!("{}/{}", root.label(), slash_path(relative))
        }
    }

    /// Split a wire path into its root and the path inside it, without
    /// touching the file system. `""` is the primary root with one folder
    /// open; with several, every path starts with a root's label.
    pub(crate) fn split_wire(&self, wire: &str) -> Result<(&Workspace, PathBuf), BridgeError> {
        let primary = self.ide.workspace().ok_or(BridgeError::NoWorkspace)?;
        if wire.len() > 4096 {
            return Err(BridgeError::invalid("path length"));
        }
        let path = Path::new(wire);
        if !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(BridgeError::invalid("path must be workspace-relative"));
        }
        if !self.multi_root() {
            return Ok((primary, path.to_path_buf()));
        }
        let mut parts = path.components();
        let label = parts
            .next()
            .and_then(|c| c.as_os_str().to_str())
            .ok_or_else(|| {
                BridgeError::invalid("path must start with a folder of the workspace")
            })?;
        let root = self
            .ide
            .root_by_label(label)
            .ok_or_else(|| BridgeError::NotFound(format!("no open folder is named {label}")))?;
        Ok((root, parts.as_path().to_path_buf()))
    }

    /// Ask the core to add folders (chosen natively by the host).
    pub fn add_roots(&mut self, folders: Vec<PathBuf>) -> Result<RootsReply, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        self.ide.add_roots(folders).map_err(root_error)?;
        Ok(RootsReply::Pending)
    }

    /// Remove a folder. Documents only it owns close; unsaved changes in
    /// them refuse the removal (nothing changes). The last folder stays:
    /// the page opens another folder instead.
    pub fn remove_root(&mut self, id: &str) -> Result<RootsReply, BridgeError> {
        let id = self.parse_root(id)?;
        if self.ide.roots().len() == 1 {
            return Err(BridgeError::Refused(
                "a workspace keeps at least one folder; open another folder instead".into(),
            ));
        }
        match self.ide.remove_root(id) {
            Ok(()) => {}
            Err(RootError::UnsavedDocuments(paths)) => {
                return Ok(RootsReply::Unsaved {
                    paths: paths.iter().map(|p| self.wire_path_of(p)).collect(),
                });
            }
            Err(err) => return Err(root_error(err)),
        }
        self.report_invalidations();
        Ok(RootsReply::Changed {
            workspace: self.workspace_info().ok_or(BridgeError::NoWorkspace)?,
        })
    }

    pub fn move_root(&mut self, id: &str, index: usize) -> Result<RootsReply, BridgeError> {
        let id = self.parse_root(id)?;
        self.ide.move_root(id, index).map_err(root_error)?;
        self.report_invalidations();
        Ok(RootsReply::Changed {
            workspace: self.workspace_info().ok_or(BridgeError::NoWorkspace)?,
        })
    }

    /// Open a saved workspace file (chosen natively). With unsaved
    /// documents nothing happens unless `force` (the user chose to discard
    /// them).
    pub fn open_workspace_file(
        &mut self,
        file: &Path,
        force: bool,
    ) -> Result<RootsReply, BridgeError> {
        let unsaved = self.ide.unsaved_paths();
        if !unsaved.is_empty() {
            if !force {
                return Ok(RootsReply::Unsaved {
                    paths: unsaved.iter().map(|p| self.wire_path_of(p)).collect(),
                });
            }
            let dirty: Vec<_> = self
                .ide
                .documents()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect();
            for id in dirty {
                let _ = self.ide.close_document(id, true);
            }
        }
        self.ide
            .open_workspace_definition(file)
            .map_err(root_error)?;
        Ok(RootsReply::Pending)
    }

    /// Save the open folders to a workspace file (chosen natively).
    pub fn save_workspace_file(&mut self, file: &Path) -> Result<RootsReply, BridgeError> {
        self.ide
            .save_workspace_definition(file)
            .map_err(BridgeError::Refused)?;
        Ok(RootsReply::Changed {
            workspace: self.workspace_info().ok_or(BridgeError::NoWorkspace)?,
        })
    }

    /// Change a permission of one folder. The host confirmed a grant
    /// natively for exactly `folder`; if the id names another folder by
    /// now, nothing changes. Emits `permissionsChanged`.
    pub fn set_root_permission(
        &mut self,
        id: &str,
        permission: Permission,
        granted: bool,
        folder: &Path,
    ) -> Result<WorkspaceInfo, BridgeError> {
        let id = self.parse_root(id)?;
        if self.ide.root(id).map(Workspace::root) != Some(folder) {
            return Err(BridgeError::Refused("the folders changed meanwhile".into()));
        }
        if let Some(reason) = self.ide.trust_unavailable_reason() {
            return Err(BridgeError::Refused(reason.to_owned()));
        }
        let result = self.ide.set_root_permission(id, permission, granted);
        let workspace = self.workspace_info().ok_or(BridgeError::NoWorkspace)?;
        self.emit(Event::PermissionsChanged {
            workspace: workspace.clone(),
        });
        result.map_err(BridgeError::Refused)?;
        Ok(workspace)
    }

    /// After a poll: a saved workspace that opened replaces everything
    /// (`workspaceChanged`); added, removed or reordered folders give
    /// `rootsChanged`, and open documents whose wire names changed get
    /// `documentRenamed`.
    /// After a `Roots` invalidation: `WorkspaceChanged` when the epoch
    /// moved (returns true: everything else is read again), else
    /// `RootsChanged` with documents renamed under new labels.
    pub(crate) fn report_root_changes(&mut self) -> bool {
        let epoch = self.ide.workspace_epoch();
        if epoch != self.roots_seen.0 {
            self.roots_seen = (epoch, self.ide.roots_generation());
            if let Some(workspace) = self.workspace_info() {
                self.reset_workspace_state();
                self.emit(Event::WorkspaceChanged { workspace });
                return true;
            }
            return false;
        }
        let generation = self.ide.roots_generation();
        if generation == self.roots_seen.1 {
            return false;
        }
        self.roots_seen.1 = generation;
        let Some(workspace) = self.workspace_info() else {
            return false;
        };
        let mut renamed = Vec::new();
        for (id, path) in &self.paths {
            if let Some(doc) = self.ide.document(*id) {
                renamed.push((*id, self.wire_path_of(path), doc.language.to_string()));
            }
        }
        for (id, path, language) in renamed {
            self.emit(Event::DocumentRenamed {
                doc: id.as_u64().to_string(),
                path,
                language,
            });
        }
        self.emit(Event::RootsChanged { workspace });
        false
    }
}

fn root_error(err: RootError) -> BridgeError {
    match err {
        RootError::UnknownRoot => BridgeError::NotFound(err.to_string()),
        RootError::Busy => BridgeError::Busy,
        other => BridgeError::Refused(other.to_string()),
    }
}
