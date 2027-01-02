//! The Git provider.
//!
//! Discovery reads files only: a `.git` folder or pointer file, the common
//! directory of linked worktrees, `HEAD` for the current branch or a
//! detached head, `.gitmodules` for submodules that were never set up, and
//! bare repositories (inspection only). Status runs the user's Git with the
//! hardening in [`command`]; ignore decisions are made in-process
//! ([`ignore`]), so the explorer, search and watcher never start Git.
//!
//! Why the Git CLI and not a library: it is the user's own Git, with exact
//! status semantics (index refresh, renames, sparse checkouts, every index
//! and object format) and no extra dependency to audit. `gix` was
//! evaluated (MIT/Apache-2.0, pure Rust) and stays a candidate for
//! in-process reads in later tasks; see ADR 0035.

pub mod changes;
pub mod command;
mod conflicts;
mod files;
mod history;
pub mod ignore;
pub mod index;
pub mod modules;
pub mod operations;
pub mod status;

/// Where Git lives, as toolchain probe data (ide-toolchains format 1).
pub const TOOLCHAIN_PROBES: &str = include_str!("toolchain.toml");

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub use files::canonicalize;
pub use ignore::{GitIgnore, GlobalExcludes};

use crate::diff::Snapshot;
use crate::history::{
    AnnotateTarget, Annotation, ChangeCountQuery, ChangeCounts, HistoryPage, HistoryQuery,
    RevisionDetail,
};
use crate::model::{
    CONTRACT_VERSION, Capability, ChangeAction, ChangeRequest, Comparison, Label, Offer,
    Repository, StatusReport, VcsError, capabilities,
};
use crate::operation::{
    Choice, OperationContext, OperationOutcome, OperationPlan, OperationRequest, OperationSpec,
    Target,
};
use crate::provider::{IgnoreRules, StatusContext, VcsProvider};
use files::{MAX_RULE_FILE_BYTES, common_dir, config_bool, pointer_target, read_bounded};

pub const ID: &str = "git";
pub const SUBMODULE: &str = "git.submodule";
pub const WORKTREE: &str = "git.worktree";
pub const BARE: &str = "git.bare";
pub const DETACHED: &str = "git.detached";
pub const UNINITIALISED: &str = "git.uninitialised";

/// Submodules declared per repository that are looked at.
const MAX_SUBMODULES: usize = 1_000;

/// Finds the Git executable the first time the provider needs it.
type FindGit = Box<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// The Git provider.
pub struct GitProvider {
    /// Resolved on first use (`find`), or given at construction.
    git: std::sync::OnceLock<Option<PathBuf>>,
    find: Option<FindGit>,
    ignore: Arc<GitIgnore>,
    operations: AtomicU64,
    /// `-c` settings added to operations that use the repository's
    /// configuration (see [`GitProvider::with_operation_config`]).
    operation_config: Vec<String>,
}

impl GitProvider {
    /// `git` is the executable to run (absolute, from `PATH`); without one
    /// discovery and ignore rules still work and status says Git is
    /// missing.
    pub fn new(git: Option<PathBuf>, global: GlobalExcludes) -> Self {
        Self {
            git: std::sync::OnceLock::from(git),
            find: None,
            ignore: Arc::new(GitIgnore::new(global)),
            operations: AtomicU64::new(0),
            operation_config: Vec::new(),
        }
    }

    /// Extra `key=value` settings for operations that run with the
    /// repository's configuration, as `git -c` would set them (for
    /// example `protocol.file.allow=always` so submodules can come from
    /// local folders). Hardened reads never use them.
    pub fn with_operation_config(mut self, settings: &[&str]) -> Self {
        self.operation_config = settings.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Git as the shared toolchain service finds it on this machine (a
    /// quick discovery of Git's probes: nothing runs).
    pub fn discovered(global: GlobalExcludes) -> Self {
        Self::new(
            command::find_git(&ide_toolchains::Host::current(), &[]),
            global,
        )
    }

    /// Like [`GitProvider::new`], but Git is looked for (by `find`) only
    /// when the provider first needs it, not when the session starts.
    pub fn lazy(
        find: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
        global: GlobalExcludes,
    ) -> Self {
        Self {
            git: std::sync::OnceLock::new(),
            find: Some(Box::new(find)),
            ..Self::new(None, global)
        }
    }

    pub fn git(&self) -> Option<&Path> {
        self.git
            .get_or_init(|| self.find.as_ref().and_then(|find| find()))
            .as_deref()
    }

    /// Whether Git has been looked for yet.
    pub fn git_resolved(&self) -> bool {
        self.git.get().is_some()
    }

    /// The ignore rules as their concrete type.
    pub fn git_ignore(&self) -> Arc<GitIgnore> {
        self.ignore.clone()
    }
}

impl std::fmt::Debug for GitProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitProvider")
            .field("git", &self.git.get())
            .finish_non_exhaustive()
    }
}

impl VcsProvider for GitProvider {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "Git"
    }

    fn offer(&self) -> Offer {
        Offer {
            contract: CONTRACT_VERSION,
            capabilities: capabilities(&[
                Capability::Status,
                Capability::IgnoreRules,
                Capability::Content,
                Capability::Operations,
                Capability::History,
                Capability::Annotation,
                Capability::Conflicts,
                Capability::LineHistory,
                Capability::ChangeCounts,
            ]),
            provider_capabilities: vec![
                Label::new("git.index", "Staging area"),
                Label::new("git.refs", "Branches and tags"),
                Label::new("git.graph", "Commit graph"),
                Label::new(SUBMODULE, "Submodules"),
                Label::new(WORKTREE, "Linked worktrees"),
            ],
        }
    }

    fn metadata_names(&self) -> &[&str] {
        &[".git"]
    }

    fn probe(&self, dir: &Path) -> Vec<Repository> {
        probe(dir)
    }

    fn status(&self, repo: &Repository, ctx: &StatusContext) -> Result<StatusReport, VcsError> {
        if repo.provider != ID {
            return Err(VcsError::Unsupported("another provider's repository"));
        }
        if !repo.initialised {
            return Err(VcsError::NotInitialised);
        }
        if !repo.working_tree {
            return Err(VcsError::Unsupported("status of a bare repository"));
        }
        let git = self
            .git()
            .ok_or_else(|| VcsError::ToolMissing("Git".into()))?;
        let operation = self.operations.fetch_add(1, Ordering::Relaxed);
        let filters = command::named_programs(git, &repo.root, &repo.storage, ctx, operation)?;
        let out = command::run(
            git,
            &repo.root,
            &repo.storage,
            &filters,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=normal",
                "--ignored=no",
                "--ignore-submodules=dirty",
                "--find-renames",
            ],
            ctx,
            operation,
        )?;
        // Status may run a clean filter on files whose stat data changed.
        command::confirm_filters(git, &repo.root, &repo.storage, &filters, ctx, operation)?;
        let mut report = status::parse(&repo.root, &out, ctx.max_files);
        if report.revision.is_none() {
            report.revision = repo.revision.clone();
        }
        Ok(report)
    }

    fn ignore_rules(&self) -> Option<Arc<dyn IgnoreRules>> {
        Some(self.ignore.clone())
    }

    fn base_revision(&self, repo: &Repository) -> Option<String> {
        (repo.working_tree && repo.initialised).then(|| changes::INDEX.to_owned())
    }

    fn revision_label(&self, revision: &str) -> String {
        if revision == changes::INDEX {
            "Index (staged)".into()
        } else {
            revision.to_owned()
        }
    }

    fn comparisons(&self, repo: &Repository) -> Vec<Comparison> {
        if repo.working_tree && repo.initialised {
            changes::comparisons()
        } else {
            Vec::new()
        }
    }

    fn content(
        &self,
        repo: &Repository,
        path: &Path,
        revision: &str,
        ctx: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        let git = self.session(repo, ctx)?;
        let rel = changes::relative(repo, path)?;
        git.content(&rel, revision)
    }

    fn change_actions(&self, repo: &Repository) -> Vec<ChangeAction> {
        if repo.working_tree && repo.initialised && !repo.read_only {
            changes::actions()
        } else {
            Vec::new()
        }
    }

    fn apply_change(
        &self,
        repo: &Repository,
        request: &ChangeRequest,
        ctx: &StatusContext,
    ) -> Result<(), VcsError> {
        if repo.read_only {
            return Err(VcsError::Refused("the repository is read-only".into()));
        }
        if !repo.working_tree {
            return Err(VcsError::Unsupported("staging in a bare repository"));
        }
        self.session(repo, ctx)?.apply(request)
    }

    fn operations(&self, target: Target<'_>) -> Vec<OperationSpec> {
        operations::specs(target)
    }

    fn choices(
        &self,
        repo: &Repository,
        source: &str,
        request: &OperationRequest,
        ctx: &StatusContext,
    ) -> Result<Vec<Choice>, VcsError> {
        if repo.provider != ID || !repo.initialised {
            return Err(VcsError::NotInitialised);
        }
        self.list_choices(repo, source, request, ctx)
    }

    fn plan_operation(
        &self,
        target: Target<'_>,
        request: &OperationRequest,
    ) -> Result<OperationPlan, VcsError> {
        operations::plan(target, request).map(|p| p.plan)
    }

    fn run_operation(
        &self,
        target: Target<'_>,
        request: &OperationRequest,
        ctx: &OperationContext,
    ) -> Result<OperationOutcome, VcsError> {
        self.run_planned(target, request, ctx)
    }

    fn history(
        &self,
        repo: &Repository,
        query: &HistoryQuery,
        ctx: &StatusContext,
    ) -> Result<HistoryPage, VcsError> {
        history::history(&self.session(repo, ctx)?, query)
    }

    fn revision(
        &self,
        repo: &Repository,
        id: &str,
        ctx: &StatusContext,
    ) -> Result<RevisionDetail, VcsError> {
        history::revision(&self.session(repo, ctx)?, id)
    }

    fn change_counts(
        &self,
        repo: &Repository,
        query: &ChangeCountQuery,
        ctx: &StatusContext,
    ) -> Result<ChangeCounts, VcsError> {
        history::change_counts(&self.session(repo, ctx)?, query)
    }

    fn annotate(
        &self,
        repo: &Repository,
        path: &Path,
        target: &AnnotateTarget,
        ctx: &StatusContext,
    ) -> Result<Annotation, VcsError> {
        if !repo.working_tree && matches!(target, AnnotateTarget::Working(_)) {
            return Err(VcsError::Unsupported("annotation without a working tree"));
        }
        history::annotate(&self.session(repo, ctx)?, path, target)
    }

    fn conflict(
        &self,
        repo: &Repository,
        path: &Path,
        ctx: &StatusContext,
    ) -> Result<crate::merge::ConflictInfo, VcsError> {
        conflicts::conflict(&self.session(repo, ctx)?, path)
    }

    fn resolve_conflict(
        &self,
        repo: &Repository,
        path: &Path,
        token: &str,
        ctx: &StatusContext,
    ) -> Result<(), VcsError> {
        if repo.read_only || !repo.working_tree {
            return Err(VcsError::Refused("the repository is read-only".into()));
        }
        conflicts::resolve(&self.session(repo, ctx)?, path, token)
    }

    fn related_folders(&self, repo: &Repository) -> Vec<PathBuf> {
        if repo.provider != ID || !repo.initialised {
            return Vec::new();
        }
        modules::worktree_roots(&repo.common_storage)
    }

    fn metadata_changed(&self, repo: &Repository, path: &Path) -> bool {
        // Object writes alone change nothing the status shows.
        let in_storage = path.starts_with(&repo.storage) || path.starts_with(&repo.common_storage);
        in_storage
            && !path
                .components()
                .any(|c| matches!(c.as_os_str().to_str(), Some("objects" | "logs")))
            && path.extension().is_none_or(|e| e != "lock")
    }
}

impl GitProvider {
    fn next_operation(&self) -> u64 {
        self.operations.fetch_add(1, Ordering::Relaxed)
    }

    fn session<'a>(
        &'a self,
        repo: &'a Repository,
        ctx: &'a StatusContext,
    ) -> Result<changes::Git<'a>, VcsError> {
        if repo.provider != ID {
            return Err(VcsError::Unsupported("another provider's repository"));
        }
        if !repo.initialised {
            return Err(VcsError::NotInitialised);
        }
        let git = self
            .git()
            .ok_or_else(|| VcsError::ToolMissing("Git".into()))?;
        let operation = self.operations.fetch_add(1, Ordering::Relaxed);
        let filters = command::named_programs(git, &repo.root, &repo.storage, ctx, operation)?;
        Ok(changes::Git {
            git,
            repo,
            filters,
            ctx,
            operation,
        })
    }
}

/// Repositories at `dir` (see [`VcsProvider::probe`]).
pub fn probe(dir: &Path) -> Vec<Repository> {
    let dot_git = dir.join(".git");
    let mut found = Vec::new();
    match fs::symlink_metadata(&dot_git) {
        Ok(meta) if meta.is_dir() || meta.is_file() => {
            let pointer = meta.is_file();
            let storage = if pointer {
                match pointer_target(&dot_git) {
                    Some(target) if target.is_dir() => target,
                    _ => {
                        log::warn!("{} points to no Git directory", dot_git.display());
                        return found;
                    }
                }
            } else {
                dot_git
            };
            let common = common_dir(&storage);
            let mut labels = Vec::new();
            if common != storage {
                labels.push(Label::new(WORKTREE, "Linked worktree"));
            } else if pointer
                && storage
                    .ancestors()
                    .any(|a| a.file_name().is_some_and(|n| n == "modules"))
            {
                labels.push(Label::new(SUBMODULE, "Submodule"));
            }
            let revision = head(&storage, &mut labels);
            found.push(Repository {
                provider: ID.into(),
                root: dir.to_path_buf(),
                storage: storage.clone(),
                common_storage: common.clone(),
                working_tree: true,
                initialised: true,
                read_only: false,
                labels,
                revision,
            });
            found.extend(uninitialised_submodules(dir, &common));
        }
        _ => {
            if is_bare(dir) {
                let mut labels = vec![Label::new(BARE, "Bare repository")];
                let revision = head(dir, &mut labels);
                found.push(Repository {
                    provider: ID.into(),
                    root: dir.to_path_buf(),
                    storage: dir.to_path_buf(),
                    common_storage: dir.to_path_buf(),
                    working_tree: false,
                    initialised: true,
                    read_only: true,
                    labels,
                    revision,
                });
            }
        }
    }
    found
}

/// The branch `HEAD` names, or a detached label.
fn head(storage: &Path, labels: &mut Vec<Label>) -> Option<String> {
    let text = read_bounded(&storage.join("HEAD"), 4096)?;
    let text = String::from_utf8_lossy(&text);
    let text = text.trim();
    if let Some(reference) = text.strip_prefix("ref:") {
        let reference = reference.trim();
        return Some(
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(reference)
                .to_owned(),
        );
    }
    if text.len() >= 7 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        labels.push(Label::new(DETACHED, "Detached HEAD"));
        return Some(format!("detached at {}", &text[..7]));
    }
    None
}

/// A bare repository: `HEAD`, `objects/` and `refs/` here and
/// `core.bare = true`.
fn is_bare(dir: &Path) -> bool {
    let has = |name: &str, folder: bool| {
        fs::symlink_metadata(dir.join(name))
            .is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() })
    };
    if !(has("HEAD", false) && has("objects", true) && has("refs", true)) {
        return false;
    }
    read_bounded(&dir.join("config"), MAX_RULE_FILE_BYTES)
        .map(|t| String::from_utf8_lossy(&t).into_owned())
        .and_then(|config| config_bool(&config, "core", "bare"))
        .unwrap_or(false)
}

/// Submodules `.gitmodules` declares whose folder has no `.git`.
fn uninitialised_submodules(root: &Path, common: &Path) -> Vec<Repository> {
    modules::declared(root)
        .into_iter()
        .filter_map(|d| {
            let path = modules::join(root, &d.path);
            if fs::symlink_metadata(path.join(".git")).is_ok() {
                return None;
            }
            Some(Repository {
                provider: ID.into(),
                root: path,
                storage: common.join("modules").join(&d.name),
                common_storage: common.join("modules").join(&d.name),
                working_tree: true,
                initialised: false,
                read_only: true,
                labels: vec![
                    Label::new(SUBMODULE, "Submodule"),
                    Label::new(UNINITIALISED, "Not initialised"),
                ],
                revision: None,
            })
        })
        .take(MAX_SUBMODULES)
        .collect()
}
