//! The provider contract (`sorite.vcs.provider`).

use std::ffi::OsString;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::model::{
    IgnoreExplanation, IgnoreProposal, IgnoreStatus, Offer, Repository, StatusReport, VcsError,
};

/// A cancellation flag shared with a running request.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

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
}

/// Find `program` in the absolute entries of a `PATH` value. Relative
/// entries are ignored so a workspace folder can never supply the program.
pub fn find_on_path(program: &str, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// `PATH` of this process.
pub fn process_path() -> Option<OsString> {
    std::env::var_os("PATH")
}
