//! Multi-root workspaces: ownership, per-root trust and root changes.
//!
//! A workspace is an ordered list of root folders (see ADR 0030). Each root
//! has a session-stable [`RootId`], a unique label and its own permission
//! epoch. Every path belongs to at most one root, its **owner**: the deepest
//! root containing its canonical path, so overlapping roots never share a
//! file and aliases (links to the same folder) resolve to one root.
//!
//! Authority is per root. Work is authorised against the root that owns its
//! scope ([`Ide::authorize_in`], [`Ide::authorize_scope`]); a decision for
//! one root never grants anything to an unrelated root, and an explicitly
//! denied root stays denied inside a trusted one. Work whose scope contains
//! another root (a tool started at a parent of a nested root) must be
//! allowed for every folder it can reach, exactly as for nested folders.
//!
//! Adding roots and opening a saved definition resolve paths on a
//! background worker and apply in [`Ide::poll`]; removing a root cancels
//! and unloads only the work that root owned.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_languages::LanguageId;
use ide_languages::provider::{
    CancelToken, DiscoveryReport, LanguageProvider, ProviderError, SnapshotLimits,
};

use super::{Authorization, Ide, IdeEvent, Notice, PendingJob};
use crate::background::{Busy, Job};
use crate::trust::{Permission, TrustState};
use crate::workspace::{
    DefinitionError, MAX_ROOTS, RootId, Workspace, WorkspaceDefinition, canonicalize, owner_index,
    unique_labels,
};

/// Root changes waiting for their background resolution.
#[derive(Debug, Default)]
pub(crate) struct RootRequests {
    /// The running request, if any: one at a time.
    active: Option<crate::background::JobId>,
}

impl RootRequests {
    /// The request `job` ended (applied or cancelled).
    pub(crate) fn finish(&mut self, job: crate::background::JobId) {
        if self.active == Some(job) {
            self.active = None;
        }
    }
}

/// What a root request does once its folders are resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RootRequestKind {
    /// Append the folders to the open workspace.
    Add,
    /// Replace the workspace with a saved definition.
    OpenDefinition,
}

/// Canonicalise folders (and read a definition) off the owner thread.
#[derive(Debug, Clone)]
pub struct ResolveJob {
    folders: Vec<(PathBuf, Option<String>)>,
    definition: Option<PathBuf>,
}

/// Result of a [`ResolveJob`].
#[derive(Debug, Clone)]
pub struct Resolved {
    /// Canonical folders with their saved names, in order.
    pub(crate) roots: Vec<(PathBuf, Option<String>)>,
    /// Folders that could not be used, with the reason.
    pub(crate) skipped: Vec<String>,
    /// The canonical definition file, when one was read.
    pub(crate) definition: Option<PathBuf>,
    /// The definition could not be read: nothing changes.
    pub(crate) error: Option<String>,
}

impl ResolveJob {
    pub(crate) fn run(&self) -> Resolved {
        let mut resolved = Resolved {
            roots: Vec::new(),
            skipped: Vec::new(),
            definition: None,
            error: None,
        };
        let mut folders = self.folders.clone();
        if let Some(file) = &self.definition {
            let canonical = match canonicalize(file) {
                Ok(c) => c,
                Err(err) => {
                    resolved.error = Some(
                        DefinitionError::Unreadable {
                            path: file.clone(),
                            message: err.to_string(),
                        }
                        .to_string(),
                    );
                    return resolved;
                }
            };
            match WorkspaceDefinition::load(&canonical) {
                Ok(definition) => folders = definition.resolve(&canonical),
                Err(err) => {
                    resolved.error = Some(err.to_string());
                    return resolved;
                }
            }
            resolved.definition = Some(canonical);
        }
        for (folder, name) in folders.into_iter().take(MAX_ROOTS) {
            match canonicalize(&folder) {
                Ok(c) if c.is_dir() => {
                    if resolved.roots.iter().any(|(r, _)| *r == c) {
                        resolved
                            .skipped
                            .push(format!("{} is already listed", folder.display()));
                    } else {
                        resolved.roots.push((c, name));
                    }
                }
                Ok(_) => resolved
                    .skipped
                    .push(format!("{} is not a folder", folder.display())),
                Err(err) => resolved
                    .skipped
                    .push(format!("{}: {err}", folder.display())),
            }
        }
        resolved
    }
}

/// Why a root change was refused. Nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RootError {
    #[error("no folder with that id is open")]
    UnknownRoot,
    #[error("save or discard unsaved changes in {} first", .0.len())]
    UnsavedDocuments(Vec<PathBuf>),
    #[error("a workspace has at most {MAX_ROOTS} folders")]
    TooManyRoots,
    #[error("another workspace change is still running")]
    Busy,
    #[error("{0}")]
    Other(String),
}

impl From<Busy> for RootError {
    fn from(err: Busy) -> Self {
        RootError::Other(err.to_string())
    }
}

/// Project discovery over every root. Each root keeps only the projects it
/// owns (a nested root's projects belong to it, not to its parent), and
/// project ids are prefixed with the root's label when there are several
/// roots, so they stay unique.
pub(crate) fn discover_roots(
    roots: &[(PathBuf, String)],
    limits: &SnapshotLimits,
    providers: &[Arc<dyn LanguageProvider>],
    task_providers: &[(LanguageId, Arc<dyn LanguageProvider>)],
    cancel: &CancelToken,
) -> Result<DiscoveryReport, ProviderError> {
    let all: Vec<&Path> = roots.iter().map(|(r, _)| r.as_path()).collect();
    let mut merged = DiscoveryReport {
        projects: Vec::new(),
        tasks: Vec::new(),
        failures: Vec::new(),
        truncated: false,
        manifest_folders: Vec::new(),
    };
    for (index, (root, prefix)) in roots.iter().enumerate() {
        let snapshot = ide_languages::provider::WorkspaceSnapshot::scan(root, limits, cancel)?;
        let mut report = ide_languages::provider::discover_all(providers, &snapshot, cancel)?;
        report
            .projects
            .retain(|p| owner_index(all.iter().copied(), &p.root) == Some(index));
        ide_languages::provider::discover_tasks(&mut report, task_providers, cancel)?;
        if !prefix.is_empty() {
            for project in &mut report.projects {
                project.id = format!("{prefix}:{}", project.id);
            }
            for task in &mut report.tasks {
                task.project = format!("{prefix}:{}", task.project);
            }
        }
        merged.projects.extend(report.projects);
        merged.tasks.extend(report.tasks);
        merged.failures.extend(report.failures);
        merged.truncated |= report.truncated;
        let room = ide_languages::provider::MAX_MANIFEST_FOLDERS
            .saturating_sub(merged.manifest_folders.len());
        let folders = report.manifest_folders.into_iter().take(room);
        merged.manifest_folders.extend(folders);
    }
    Ok(merged)
}

/// The id a project has within its own root (without the root prefix of a
/// multi-root workspace), for settings saved per root and project.
pub fn local_project_id(id: &str) -> &str {
    match id.split_once(':') {
        // Provider ids never contain ':'; a prefix is a root label.
        Some((_, rest)) if rest.contains('#') => rest,
        _ => id,
    }
}

impl Ide {
    /// Every root, in order. Empty when nothing is open.
    pub fn roots(&self) -> &[Workspace] {
        &self.roots
    }

    pub fn root(&self, id: RootId) -> Option<&Workspace> {
        self.roots.iter().find(|r| r.id() == id)
    }

    pub fn root_mut(&mut self, id: RootId) -> Option<&mut Workspace> {
        self.roots.iter_mut().find(|r| r.id() == id)
    }

    /// The root with this label.
    pub fn root_by_label(&self, label: &str) -> Option<&Workspace> {
        self.roots.iter().find(|r| r.label() == label)
    }

    /// The root that owns `path` (canonical): the deepest root containing
    /// it.
    pub fn owner_root(&self, path: &Path) -> Option<&Workspace> {
        owner_index(self.roots.iter().map(Workspace::root), path).map(|i| &self.roots[i])
    }

    /// The root that owns `path` and the path spelled under it, accepting
    /// another spelling of a root folder (see
    /// [`crate::workspace::respell_under`]).
    pub fn owner_root_respelled(&self, path: &Path) -> Option<(&Workspace, PathBuf)> {
        let path = crate::workspace::respell_under(self.roots.iter().map(Workspace::root), path)?;
        self.owner_root(&path).map(|w| (w, path))
    }

    /// The saved definition the workspace was opened from (or last saved
    /// to).
    pub fn workspace_definition(&self) -> Option<&Path> {
        self.definition.as_deref()
    }

    /// Bumped whenever roots are added, removed or reordered.
    pub fn roots_generation(&self) -> u64 {
        self.roots_generation
    }

    /// Bumped whenever a different workspace is opened (a folder or a
    /// saved definition); every document of the old one was closed.
    pub fn workspace_epoch(&self) -> u64 {
        self.workspace_epoch
    }

    /// Whether a root change is resolving in the background.
    pub fn roots_pending(&self) -> bool {
        self.root_requests.active.is_some()
    }

    // ---- authorisation ------------------------------------------------------

    /// Authorise work needing `permission` at `path` against the root that
    /// owns it. The token holds that root's epoch; re-check it with
    /// [`Ide::is_authorized`].
    pub fn authorize_in(
        &self,
        permission: Permission,
        path: &Path,
    ) -> Result<Authorization, String> {
        let request = crate::access::Request::new(crate::access::class_of_permission(permission))
            .at(path)
            .needs(permission);
        self.check(&crate::access::user(), request)
            .map_err(|e| crate::access::reason(&e))
    }

    /// Decisions for `permission` around the root that owns `path`, for
    /// checks off the owner thread.
    pub(crate) fn scope_check_for(
        &self,
        permission: Permission,
        path: &Path,
    ) -> Option<crate::trust::ScopeCheck> {
        let root = self.owner_root(path)?;
        Some(self.trust.scope_check(root.root(), permission))
    }

    /// A permission decision changed at `changed`: every root it can
    /// affect (an ancestor or a descendant) gets a new epoch, so its
    /// earlier authorisations stop holding. Unrelated roots keep theirs.
    pub(super) fn bump_root_epochs(&mut self, changed: &Path) {
        for root in &mut self.roots {
            if root.root().starts_with(changed) || changed.starts_with(root.root()) {
                root.bump_epoch();
            }
        }
        self.permission_epoch += 1;
    }

    /// How `permission` resolves for one root, for display.
    pub fn root_permission(
        &self,
        id: RootId,
        permission: Permission,
    ) -> Option<crate::trust::Resolved> {
        let root = self.root(id)?;
        Some(self.trust.resolve(root.root(), permission))
    }

    /// Grant or revoke `permission` for one root. Like
    /// [`Ide::set_workspace_trust`] for the primary root: a grant is saved
    /// first, a revocation applies at once and stops that root's work.
    pub fn set_root_permission(
        &mut self,
        id: RootId,
        permission: Permission,
        granted: bool,
    ) -> Result<(), String> {
        let root = self
            .root(id)
            .ok_or("no folder with that id is open")?
            .root()
            .to_path_buf();
        self.set_permission_at(&root, permission, granted)
    }

    // ---- adding, removing, reordering ---------------------------------------

    /// Add folders as roots. Paths are resolved in the background; the
    /// roots appear after a later [`Ide::poll`]. Folders already open, or
    /// that are not folders, are skipped with a notice.
    pub fn add_roots(&mut self, folders: Vec<PathBuf>) -> Result<(), RootError> {
        if self.root_requests.active.is_some() {
            return Err(RootError::Busy);
        }
        if folders.is_empty() {
            return Ok(());
        }
        if self.roots.len() + folders.len() > MAX_ROOTS {
            return Err(RootError::TooManyRoots);
        }
        let job = ResolveJob {
            folders: folders.into_iter().map(|f| (f, None)).collect(),
            definition: None,
        };
        self.submit_roots(job, RootRequestKind::Add)
    }

    /// Replace the workspace with a saved definition. Refused while any
    /// document has unsaved changes (checked now and again when the
    /// definition has been read). A damaged definition changes nothing.
    pub fn open_workspace_definition(&mut self, file: &Path) -> Result<(), RootError> {
        if self.root_requests.active.is_some() {
            return Err(RootError::Busy);
        }
        let unsaved = self.unsaved_paths();
        if !unsaved.is_empty() {
            return Err(RootError::UnsavedDocuments(unsaved));
        }
        let job = ResolveJob {
            folders: Vec::new(),
            definition: Some(file.to_path_buf()),
        };
        self.submit_roots(job, RootRequestKind::OpenDefinition)
    }

    fn submit_roots(&mut self, job: ResolveJob, kind: RootRequestKind) -> Result<(), RootError> {
        let id = self.background.submit(Job::ResolveRoots(job))?;
        self.jobs.insert(
            id,
            PendingJob::Roots {
                kind,
                generation: self.roots_generation,
                epoch: self.workspace_epoch,
            },
        );
        self.root_requests.active = Some(id);
        Ok(())
    }

    /// Apply a resolved root request.
    pub(super) fn finish_roots(
        &mut self,
        id: crate::background::JobId,
        kind: RootRequestKind,
        generation: u64,
        epoch: u64,
        resolved: Resolved,
        events: &mut Vec<IdeEvent>,
    ) {
        self.root_requests.finish(id);
        if let Some(error) = resolved.error {
            events.push(IdeEvent::Notice(Notice::Error(error)));
            events.push(IdeEvent::Changed);
            return;
        }
        for skipped in &resolved.skipped {
            events.push(IdeEvent::Notice(Notice::Warning(format!(
                "not added: {skipped}"
            ))));
        }
        match kind {
            RootRequestKind::Add => {
                // Roots changed meanwhile (another folder opened): the
                // request was for a workspace that is gone.
                let _ = generation;
                if epoch != self.workspace_epoch {
                    return;
                }
                let mut added = false;
                for (path, name) in resolved.roots {
                    if self.roots.iter().any(|r| r.root() == path) {
                        events.push(IdeEvent::Notice(Notice::Warning(format!(
                            "{} is already open",
                            path.display()
                        ))));
                        continue;
                    }
                    if self.roots.len() >= MAX_ROOTS {
                        events.push(IdeEvent::Notice(Notice::Warning(
                            RootError::TooManyRoots.to_string(),
                        )));
                        break;
                    }
                    self.push_root(path, name);
                    added = true;
                }
                if added {
                    self.roots_changed();
                    events.push(IdeEvent::Changed);
                }
            }
            RootRequestKind::OpenDefinition => {
                let unsaved = self.unsaved_paths();
                if !unsaved.is_empty() {
                    events.push(IdeEvent::Notice(Notice::Error(
                        RootError::UnsavedDocuments(unsaved).to_string(),
                    )));
                    events.push(IdeEvent::Changed);
                    return;
                }
                if resolved.roots.is_empty() {
                    events.push(IdeEvent::Notice(Notice::Error(
                        "none of the workspace's folders could be opened".into(),
                    )));
                    events.push(IdeEvent::Changed);
                    return;
                }
                self.close_workspace_state("another workspace was opened");
                for (path, name) in resolved.roots {
                    self.push_root(path, name);
                }
                self.definition = resolved.definition;
                self.workspace_epoch += 1;
                self.mark(crate::invalidations::Invalidation::Roots);
                self.roots_changed();
                self.scan_recovery();
                if let Some(file) = self.definition.clone() {
                    // Shown on the welcome page when it fails.
                    let _ = self.remember_recent_project(&file);
                }
                events.push(IdeEvent::Changed);
            }
        }
    }

    /// Add a root for a canonical folder (not read yet: its listing loads
    /// in the background).
    pub(super) fn push_root(&mut self, path: PathBuf, name: Option<String>) {
        let trust = self.trust.state(&path);
        let mut root = Workspace::unlisted(path, trust, &self.profile.workspace.excluded_dirs);
        root.tree.set_exclusions(self.exclusions.clone());
        self.adopt_root(&mut root, name);
        let id = root.id();
        self.roots.push(root);
        let node = self.roots.last().map(|r| r.tree.root());
        if let Some(node) = node
            && let Err(err) = self.expand_root_directory(id, node)
        {
            self.notices.push(Notice::Warning(err.to_string()));
        }
    }

    /// Give a new root its id and a label unique among the current roots.
    /// Labels of existing roots never change, so paths shown for them stay
    /// stable.
    pub(super) fn adopt_root(&mut self, root: &mut Workspace, name: Option<String>) {
        self.next_root += 1;
        root.set_id(RootId(self.next_root));
        let base = name.unwrap_or_else(|| root.name().to_owned());
        let taken: Vec<&str> = self.roots.iter().map(Workspace::label).collect();
        let mut labels = unique_labels(taken.iter().copied().chain([base.as_str()]));
        root.set_label(labels.pop().unwrap_or(base));
    }

    /// Something changed the set or order of roots: what depends on all
    /// roots is computed again lazily.
    pub(super) fn roots_changed(&mut self) {
        self.roots_generation += 1;
        self.mark(crate::invalidations::Invalidation::Roots);
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        self.permission_epoch += 1;
        self.subsystems_roots_changed();
        self.cancel_discovery();
        self.cancel_search();
        self.cancel_agent_scans();
        self.invalidate_file_list();
        self.reset_task_configs();
        self.reported_failures.clear();
        // Documents in a newly added root may now be attachable.
        self.attach_unattached();
        // Grants follow the workspace; folders may wake extensions.
        self.extensions_roots_changed();
    }

    /// Remove a root. Documents only that root owned are closed (refused
    /// while any has unsaved changes); its language servers, tasks,
    /// terminals, debugger and pending work stop. Work in other roots is
    /// untouched. Removing the last root closes the workspace.
    pub fn remove_root(&mut self, id: RootId) -> Result<(), RootError> {
        let index = self
            .roots
            .iter()
            .position(|r| r.id() == id)
            .ok_or(RootError::UnknownRoot)?;
        let removed = self.roots[index].root().to_path_buf();
        let remaining: Vec<PathBuf> = self
            .roots
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, r)| r.root().to_path_buf())
            .collect();
        let owned_now =
            |path: &Path| owner_index(self.roots.iter().map(Workspace::root), path) == Some(index);
        // Documents that lose their only root.
        let orphaned: Vec<_> = self
            .documents
            .values()
            .filter(|d| {
                d.path.starts_with(&removed)
                    && owner_index(remaining.iter().map(PathBuf::as_path), &d.path).is_none()
            })
            .map(|d| (d.id, d.is_dirty(), d.path.clone()))
            .collect();
        let unsaved: Vec<PathBuf> = orphaned
            .iter()
            .filter(|(_, dirty, _)| *dirty)
            .map(|(_, _, p)| p.clone())
            .collect();
        if !unsaved.is_empty() {
            return Err(RootError::UnsavedDocuments(unsaved));
        }
        if self.root_requests.active.is_some() {
            return Err(RootError::Busy);
        }
        // Services rooted in the removed root stop; documents still owned
        // by another root reattach to that root's service.
        let keys: BTreeSet<_> = self
            .documents
            .values()
            .filter_map(|d| d.service.clone())
            .filter(|k| owned_now(&k.root))
            .collect();
        for doc in self.documents.values_mut() {
            if doc.service.as_ref().is_some_and(|k| keys.contains(k)) {
                doc.service = None;
                doc.diagnostics.clear();
            }
        }
        if !keys.is_empty() {
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        }
        for key in &keys {
            self.services.stop(key);
        }
        self.debug_kill_where("its folder was removed from the workspace", |root, _| {
            root == removed
        });
        // Listings of the removed root and opens of files it alone owned.
        self.cancel_jobs(|job| match job {
            PendingJob::List { root, .. } => *root == id,
            PendingJob::Open { path, .. } => {
                path.starts_with(&removed)
                    && owner_index(remaining.iter().map(PathBuf::as_path), path).is_none()
            }
            _ => false,
        });
        self.analysis_end_paths(
            |path| {
                path.starts_with(&removed)
                    && owner_index(remaining.iter().map(PathBuf::as_path), path).is_none()
            },
            "its folder was closed",
        );
        for (doc, _, _) in orphaned {
            let _ = self.close_document(doc, true);
        }
        self.reset_semantics();
        self.roots.remove(index);
        self.targets.detach(id);
        if self.roots.is_empty() {
            self.definition = None;
            self.workspace_epoch += 1;
            self.mark(crate::invalidations::Invalidation::Roots);
        }
        self.roots_changed();
        self.scan_recovery();
        log::info!("removed workspace folder {}", removed.display());
        Ok(())
    }

    /// Move a root to position `index` (clamped). Only the order changes:
    /// ids, labels, documents and running work are kept. A workspace
    /// without a definition is known by its first folder, so a new first
    /// folder brings its own extension preferences and grants.
    pub fn move_root(&mut self, id: RootId, index: usize) -> Result<(), RootError> {
        let from = self
            .roots
            .iter()
            .position(|r| r.id() == id)
            .ok_or(RootError::UnknownRoot)?;
        let to = index.min(self.roots.len() - 1);
        if from == to {
            return Ok(());
        }
        let root = self.roots.remove(from);
        self.roots.insert(to, root);
        self.roots_generation += 1;
        // Discovery and ownership follow the order of the folders.
        self.subsystems_roots_changed();
        self.mark(crate::invalidations::Invalidation::Roots);
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        // Project ids and the primary root may differ now.
        self.cancel_discovery();
        self.reset_task_configs();
        self.extensions_roots_changed();
        Ok(())
    }

    /// Save the open roots, in order, to a definition file and remember it
    /// as the workspace's definition. Writes only that file.
    pub fn save_workspace_definition(&mut self, file: &Path) -> Result<(), String> {
        if self.roots.is_empty() {
            return Err("no folder is open".into());
        }
        let labels_differ: Vec<Option<&str>> = self
            .roots
            .iter()
            .map(|r| (r.label() != r.name()).then_some(r.label()))
            .collect();
        let definition = WorkspaceDefinition::for_roots(
            file,
            self.roots
                .iter()
                .map(Workspace::root)
                .zip(labels_differ.iter().copied()),
        );
        definition.save(file).map_err(|e| e.to_string())?;
        self.definition = Some(canonicalize(file).unwrap_or_else(|_| file.to_path_buf()));
        // The workspace is known by its definition from now on: the same
        // preferences and grants as when it is opened again.
        self.extensions_roots_changed();
        Ok(())
    }

    /// Close everything of the current workspace (documents must be clean
    /// or are discarded by the caller's decision): services, tasks,
    /// terminals, debugger, listings and opens. Roots are removed.
    pub(super) fn close_workspace_state(&mut self, why: &str) {
        self.analysis_end_paths(|_| true, "its folder was closed");
        let ids: Vec<_> = self.documents.keys().copied().collect();
        for id in ids {
            let _ = self.close_document(id, true);
        }
        // Non-blocking: old services finish stopping in the background.
        self.services.stop_all();
        self.reported_failures.clear();
        self.reset_semantics();
        self.cancel_jobs(|job| matches!(job, PendingJob::Open { .. } | PendingJob::List { .. }));
        self.cancel_discovery();
        self.debug_kill(why);
        self.permission_epoch += 1;
        for root in std::mem::take(&mut self.roots) {
            self.targets.detach(root.id());
        }
        self.subsystems_roots_changed();
        self.definition = None;
        self.cancel_search();
        self.cancel_agent_scans();
        self.invalidate_file_list();
    }

    /// The (root, prefix) list for project discovery.
    pub(super) fn discovery_roots(&self) -> Vec<(PathBuf, String)> {
        let multi = self.roots.len() > 1;
        self.roots
            .iter()
            .map(|r| {
                (
                    r.root().to_path_buf(),
                    if multi {
                        r.label().to_owned()
                    } else {
                        String::new()
                    },
                )
            })
            .collect()
    }

    /// Bring every root's displayed trust in line with the store, then stop
    /// work that is no longer allowed, and attach documents that now are.
    pub(super) fn apply_execution_trust(&mut self) {
        for i in 0..self.roots.len() {
            let state = self.trust.state(self.roots[i].root());
            self.roots[i].set_trust(state);
        }
        // Services whose scope is no longer allowed.
        let keys: BTreeSet<_> = self
            .documents
            .values()
            .filter_map(|d| d.service.clone())
            .filter(|k| {
                self.authorize_scope(Permission::WorkspaceExecution, &k.root)
                    .is_err()
            })
            .collect();
        if !keys.is_empty() {
            self.reset_semantics();
            for doc in self.documents.values_mut() {
                if doc.service.as_ref().is_some_and(|k| keys.contains(k)) {
                    doc.service = None;
                    doc.diagnostics.clear();
                }
            }
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
            for key in &keys {
                self.services.stop(key);
            }
        }
        self.subsystems_permission_changed();
        self.debug_kill_where("trust was revoked", |_, authorized| !authorized);
        if self.roots.iter().any(|r| r.trust() == TrustState::Trusted) {
            self.reported_failures.clear();
            self.attach_unattached();
        }
    }
}
