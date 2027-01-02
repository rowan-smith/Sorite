//! The provider contract (`sorite.vcs.provider`).

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::diff::Snapshot;
use crate::history::{
    AnnotateTarget, Annotation, ChangeCountQuery, ChangeCounts, HistoryPage, HistoryQuery,
    RevisionDetail,
};
use crate::merge::ConflictInfo;
use crate::model::{
    ChangeAction, ChangeRequest, Comparison, IgnoreExplanation, IgnoreProposal, IgnoreStatus,
    Offer, Repository, StatusReport, VcsError,
};
use crate::operation::{
    Choice, OperationContext, OperationOutcome, OperationPlan, OperationRequest, OperationSpec,
    Target,
};

/// A cancellation flag shared with a running request: the platform's
/// shared token ([`ide_contracts::CancelToken`]), under the name this
/// contract has always used.
pub type Cancel = ide_contracts::CancelToken;

/// What a status request may use.
#[derive(Debug, Clone)]
pub struct StatusContext {
    /// Supervises every process a provider starts (ownership, deadline,
    /// clean-up on close).
    pub supervisor: ide_process::Supervisor,
    /// The workspace root the request is for (process ownership).
    pub workspace: PathBuf,
    /// Changes listed at most; the report says when there were more.
    pub max_files: usize,
    pub cancel: Cancel,
}

/// One version control system.
///
/// Every method is called on a background thread. Discovery
/// ([`VcsProvider::probe`]) must only read files; it never starts a
/// process. Read-only requests must never run code the repository
/// controls.
pub trait VcsProvider: Send + Sync + Debug {
    /// Stable id (`git`).
    fn id(&self) -> &str;
    /// Name for people (`Git`).
    fn label(&self) -> &str;
    /// What it offers (capability negotiation).
    fn offer(&self) -> Offer;
    /// Folder names holding this provider's metadata. The registry never
    /// walks into them, and changes inside them refresh status.
    fn metadata_names(&self) -> &[&str];
    /// Repositories rooted at `dir`, or whose storage is `dir`. May also
    /// return repositories that `dir`'s repository declares below it but
    /// that are not set up (Git: uninitialised submodules).
    fn probe(&self, dir: &Path) -> Vec<Repository>;
    /// The status of a repository with a working tree.
    fn status(&self, repo: &Repository, ctx: &StatusContext) -> Result<StatusReport, VcsError>;
    /// The provider's ignore rules, if it has any.
    fn ignore_rules(&self) -> Option<Arc<dyn IgnoreRules>> {
        None
    }
    /// The revision the working copy is compared with for VCS change markers in
    /// the editor (Git: the index). `None` without [`Capability::Content`].
    ///
    /// [`Capability::Content`]: crate::Capability::Content
    fn base_revision(&self, _repo: &Repository) -> Option<String> {
        None
    }
    /// A revision id for people (Git: `:index` is "Index").
    fn revision_label(&self, revision: &str) -> String {
        revision.to_owned()
    }
    /// Comparisons offered for files of `repo`, most useful first.
    fn comparisons(&self, _repo: &Repository) -> Vec<Comparison> {
        Vec::new()
    }
    /// A file's content at a provider revision. `path` is absolute in the
    /// working tree; `old_path` names it before a rename. Read-only: runs
    /// nothing the repository controls.
    fn content(
        &self,
        _repo: &Repository,
        _path: &Path,
        _revision: &str,
        _ctx: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        Err(VcsError::Unsupported("content"))
    }
    /// Provider actions that apply a comparison's changes.
    fn change_actions(&self, _repo: &Repository) -> Vec<ChangeAction> {
        Vec::new()
    }
    /// Run a change action. Changes repository state: the core checks
    /// permission first and refreshes status after.
    fn apply_change(
        &self,
        _repo: &Repository,
        _request: &ChangeRequest,
        _ctx: &StatusContext,
    ) -> Result<(), VcsError> {
        Err(VcsError::Unsupported("change actions"))
    }
    /// Operations offered for a target (capability `operations`). Reads
    /// files only, so it may reflect state (an interrupted merge offers
    /// continue and abort).
    fn operations(&self, _target: Target<'_>) -> Vec<OperationSpec> {
        Vec::new()
    }
    /// Values an argument may take (`ParamKind::Choice`/`Plan` sources).
    /// Read-only: runs nothing the repository controls.
    fn choices(
        &self,
        _repo: &Repository,
        _source: &str,
        _request: &OperationRequest,
        _ctx: &StatusContext,
    ) -> Result<Vec<Choice>, VcsError> {
        Err(VcsError::Unsupported("operations"))
    }
    /// Check a request and describe what it will do. Reads files only;
    /// refuses invalid arguments and anything the provider never does
    /// automatically (Git: force push, hard reset, clean).
    fn plan_operation(
        &self,
        _target: Target<'_>,
        _request: &OperationRequest,
    ) -> Result<OperationPlan, VcsError> {
        Err(VcsError::Unsupported("operations"))
    }
    /// Run a planned request. Called by the core only after it confirmed
    /// the plan's impact and rechecked ownership, permission and buffers.
    fn run_operation(
        &self,
        _target: Target<'_>,
        _request: &OperationRequest,
        _ctx: &OperationContext,
    ) -> Result<OperationOutcome, VcsError> {
        Err(VcsError::Unsupported("operations"))
    }
    /// One page of history (capability `history`). Read-only: runs
    /// nothing the repository controls.
    fn history(
        &self,
        _repo: &Repository,
        _query: &HistoryQuery,
        _ctx: &StatusContext,
    ) -> Result<HistoryPage, VcsError> {
        Err(VcsError::Unsupported("history"))
    }
    /// How often files changed (capability `change-counts`). Read-only.
    fn change_counts(
        &self,
        _repo: &Repository,
        _query: &ChangeCountQuery,
        _ctx: &StatusContext,
    ) -> Result<ChangeCounts, VcsError> {
        Err(VcsError::Unsupported("change counts"))
    }
    /// One revision with the files it changed (capability `history`).
    fn revision(
        &self,
        _repo: &Repository,
        _id: &str,
        _ctx: &StatusContext,
    ) -> Result<RevisionDetail, VcsError> {
        Err(VcsError::Unsupported("history"))
    }
    /// Which revision last changed each line of `path` (capability
    /// `annotation`). Read-only.
    fn annotate(
        &self,
        _repo: &Repository,
        _path: &Path,
        _target: &AnnotateTarget,
        _ctx: &StatusContext,
    ) -> Result<Annotation, VcsError> {
        Err(VcsError::Unsupported("annotation"))
    }
    /// The sides of a conflicted file, labelled for the operation in
    /// progress (capability `conflicts`). Read-only.
    fn conflict(
        &self,
        _repo: &Repository,
        _path: &Path,
        _ctx: &StatusContext,
    ) -> Result<ConflictInfo, VcsError> {
        Err(VcsError::Unsupported("conflicts"))
    }
    /// Mark a conflict resolved with the working tree file as the result
    /// (a missing file resolves to a deletion). `token` is the
    /// [`ConflictInfo::token`] the person reviewed: refused as stale when
    /// the sides changed since. The core has already checked that the
    /// file is saved and has no conflict markers left.
    fn resolve_conflict(
        &self,
        _repo: &Repository,
        _path: &Path,
        _token: &str,
        _ctx: &StatusContext,
    ) -> Result<(), VcsError> {
        Err(VcsError::Unsupported("conflicts"))
    }
    /// Other working folders of the same repository that the person may
    /// open (Git: the main and linked worktrees). Files only.
    fn related_folders(&self, _repo: &Repository) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Whether a changed file means `repo`'s status may have changed
    /// (beyond ordinary working tree edits, which always do).
    fn metadata_changed(&self, repo: &Repository, path: &Path) -> bool {
        path.starts_with(&repo.storage) || path.starts_with(&repo.common_storage)
    }
}

/// A provider's ignore rules, consumed by the shared exclusion service.
/// Decisions are made in-process from files only.
pub trait IgnoreRules: Send + Sync + Debug {
    /// The decision for a canonical path, or `None` when no repository of
    /// this provider contains it.
    fn status(&self, path: &Path, is_dir: bool) -> Option<IgnoreStatus>;
    /// The rule that decides (the last match wins), if any.
    fn explain(&self, path: &Path, is_dir: bool) -> Option<IgnoreExplanation>;
    /// A rule that would ignore the path.
    fn propose(&self, path: &Path, is_dir: bool) -> Option<IgnoreProposal>;
    /// A file changed on disk: drop what depends on it. Returns whether it
    /// was a rule or metadata file (decisions may have changed).
    fn file_changed(&self, path: &Path) -> bool;
    /// Forget everything cached.
    fn invalidate(&self);
    /// Whether the provider's attributes mark the file at a canonical path
    /// as generated (Git: `linguist-generated`); `None` when no rule of
    /// this provider says.
    fn generated(&self, _path: &Path) -> Option<bool> {
        None
    }
    /// The same rules, as they would be if the rule file `file` had
    /// `text`. Nothing is written, and these rules do not change. `None`
    /// when the provider cannot say, or `file` is no rule file of it.
    fn supposing(&self, _file: &Path, _text: &str) -> Option<Arc<dyn IgnoreRules>> {
        None
    }
}
