//! The provider-neutral model: what a provider offers, the repositories it
//! finds and the status it reports.

use std::collections::BTreeSet;
use std::path::PathBuf;

use ide_contracts::ContractVersion;

/// Version of the VCS provider contract implemented by this build
/// ([`CONTRACT_ID`]). A provider written for a newer version is refused;
/// older ones are accepted. 1.1 added line-range history (P4-032); 1.2
/// the status report's [`StatusReport::head`] (AW-012); 1.3 whether a
/// line's history was cut off (P4E-034); 1.4 ignore rules as they would be
/// with another text in a rule file (P4E-029); 1.5 how often files changed
/// (P4E-004).
pub const CONTRACT_VERSION: ContractVersion = ContractVersion::new(1, 5);

/// The provider contract's id.
pub const CONTRACT_ID: &str = "sorite.vcs.provider";

/// Built-in providers are named `sorite.vcs/<provider id>`.
pub const BUILT_IN_EXTENSION: &str = "sorite.vcs";

/// What a provider can do. Consumers hide what a provider does not offer.
///
/// Only the capabilities that exist in this build are listed; later tasks
/// add content at a revision, history, annotation, conflicts and
/// operations when they implement them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Working tree status ([`StatusReport`]).
    Status,
    /// Ignore rules: decisions, the matching rule and proposals.
    IgnoreRules,
    /// Content of a file at a revision, so the core can diff it
    /// (`sorite.vcs.diff`).
    Content,
    /// Operations through the shared framework (`sorite.vcs.operations`).
    Operations,
    /// Paged revision lists and revision details (`sorite.vcs.history`).
    History,
    /// Which revision last changed each line (`sorite.vcs.history`).
    Annotation,
    /// The sides of conflicted files and marking them resolved
    /// (`sorite.vcs.conflicts`).
    Conflicts,
    /// History of a range of lines ([`crate::HistoryScope::Lines`];
    /// contract 1.1, `sorite.vcs.history`).
    LineHistory,
    /// How often each file changed over a time ([`crate::ChangeCounts`];
    /// contract 1.5, `sorite.vcs.history`).
    ChangeCounts,
}

impl Capability {
    /// Stable id, used on the wire.
    pub fn id(self) -> &'static str {
        match self {
            Capability::Status => "status",
            Capability::IgnoreRules => "ignore",
            Capability::Content => "content",
            Capability::Operations => "operations",
            Capability::History => "history",
            Capability::Annotation => "annotation",
            Capability::Conflicts => "conflicts",
            Capability::LineHistory => "line-history",
            Capability::ChangeCounts => "change-counts",
        }
    }

    /// The capability contract this belongs to.
    pub fn contract(self) -> &'static str {
        match self {
            Capability::Status | Capability::IgnoreRules => "sorite.vcs.provider",
            Capability::Content => "sorite.vcs.diff",
            Capability::Operations => "sorite.vcs.operations",
            Capability::History
            | Capability::Annotation
            | Capability::LineHistory
            | Capability::ChangeCounts => "sorite.vcs.history",
            Capability::Conflicts => "sorite.vcs.conflicts",
        }
    }
}

/// A provider-defined state or kind, with a label for people. Ids are
/// qualified by the provider (`git.staged`, `git.submodule`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label {
    pub id: String,
    pub label: String,
}

impl Label {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// What a provider declares (capability negotiation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The contract version the provider was written for.
    pub contract: ContractVersion,
    pub capabilities: BTreeSet<Capability>,
    /// Provider-specific capabilities (for example `git.staging`), shown
    /// only by provider commands. Shared consumers never look at these.
    pub provider_capabilities: Vec<Label>,
}

impl Offer {
    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

/// One repository found by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The provider that found it.
    pub provider: String,
    /// The working tree root (for a repository without one, its storage).
    pub root: PathBuf,
    /// Where the provider keeps this repository's metadata (Git: the
    /// `.git` folder, or the folder a `.git` file points to).
    pub storage: PathBuf,
    /// Metadata shared with other working trees (Git: the common
    /// directory of linked worktrees); equal to `storage` otherwise.
    pub common_storage: PathBuf,
    /// Whether it has a working tree whose files it owns.
    pub working_tree: bool,
    /// Present but not set up (Git: a declared submodule never
    /// initialised). It owns its folder but has no status.
    pub initialised: bool,
    /// Inspection only: no operation may change it.
    pub read_only: bool,
    /// Provider-defined kinds (`git.submodule`, `git.worktree`,
    /// `git.bare`, `git.detached`).
    pub labels: Vec<Label>,
    /// The current revision for people (a branch name, or "detached at
    /// 1a2b3c4"), when the provider knows it without running anything.
    pub revision: Option<String>,
}

impl Repository {
    pub fn has_label(&self, id: &str) -> bool {
        self.labels.iter().any(|l| l.id == id)
    }
}

/// The common change kinds. Provider detail goes in
/// [`FileStatus::states`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Change {
    Modified,
    Added,
    Deleted,
    Renamed { from: PathBuf },
    Copied { from: PathBuf },
    TypeChanged,
    Untracked,
    Ignored,
    Conflicted,
}

impl Change {
    /// Stable id, used on the wire and for decorations.
    pub fn id(&self) -> &'static str {
        match self {
            Change::Modified => "modified",
            Change::Added => "added",
            Change::Deleted => "deleted",
            Change::Renamed { .. } => "renamed",
            Change::Copied { .. } => "copied",
            Change::TypeChanged => "typechanged",
            Change::Untracked => "untracked",
            Change::Ignored => "ignored",
            Change::Conflicted => "conflicted",
        }
    }

    /// Precedence when a folder summarises its children (higher wins).
    pub fn weight(&self) -> u8 {
        match self {
            Change::Ignored => 0,
            Change::Untracked => 1,
            Change::Copied { .. } => 2,
            Change::Renamed { .. } => 3,
            Change::TypeChanged => 4,
            Change::Modified => 5,
            Change::Added => 6,
            Change::Deleted => 7,
            Change::Conflicted => 8,
        }
    }
}

/// The status of one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStatus {
    /// Absolute path in the working tree. A folder when the provider
    /// summarises an untracked folder instead of listing its files.
    pub path: PathBuf,
    pub is_dir: bool,
    pub change: Change,
    /// Provider-defined states (Git: `git.staged`, `git.unstaged`).
    pub states: Vec<Label>,
}

/// The status of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusReport {
    pub files: Vec<FileStatus>,
    /// More changes than the limit: `files` is incomplete.
    pub truncated: bool,
    /// The current revision for people, if known.
    pub revision: Option<String>,
    /// An opaque identity of the current revision, for noticing that it
    /// moved (Git: the commit id); never shown. Contract 1.2; `None` from
    /// older providers.
    pub head: Option<String>,
    /// Provider-defined facts about the repository (Git: ahead/behind).
    pub details: Vec<Label>,
}

/// Why a path is ignored (or re-included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreExplanation {
    /// The rule file.
    pub source: PathBuf,
    /// 1-based line of the rule in `source`.
    pub line: usize,
    /// The rule as written.
    pub pattern: String,
    /// A re-including rule (Git: `!pattern`): the path is not ignored.
    pub negated: bool,
    /// The rule matched a folder above the path, not the path itself.
    pub via_parent: Option<PathBuf>,
}

/// What a provider's ignore rules say about a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreStatus {
    /// The repository root whose rules decided.
    pub repo_root: PathBuf,
    /// A rule matches the path or a folder above it.
    pub ignored_by_rule: bool,
    /// The repository tracks the path (or, for a folder, a file below it),
    /// which overrides any rule.
    pub tracked: bool,
}

/// A rule the provider would add so a path is ignored. The caller turns it
/// into a reviewed edit; nothing is written here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreProposal {
    /// The rule file (created if missing).
    pub file: PathBuf,
    /// The line to append.
    pub line: String,
}

/// One side of a comparison, as a provider names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// The file in the working tree (on disk).
    Working,
    /// Content the provider keeps, by a provider-defined revision id
    /// (Git: `:index`, `HEAD`, a branch or a commit).
    Revision(String),
}

/// A comparison a provider offers for a file in one of its repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// Provider-qualified id (`git.index-working`).
    pub id: String,
    pub label: String,
    /// The older side.
    pub left: Side,
    pub right: Side,
}

/// A provider action that applies some or all changes of a comparison
/// (Git: stage and unstage). Shown only where a provider offers one; the
/// shared layer has no staging concept of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeAction {
    /// Provider-qualified id (`git.stage`).
    pub id: String,
    pub label: String,
    /// The comparison whose changes it applies.
    pub left: Side,
    pub right: Side,
    /// Which side receives the result.
    pub apply: crate::diff::Apply,
    /// Whether single hunks and lines can be applied, not only the file.
    pub partial: bool,
}

/// A request to run a [`ChangeAction`] on one file. The tokens are those
/// of the content the person reviewed; the provider refuses the request
/// when either side has moved on since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRequest {
    pub action: String,
    /// Absolute path in the working tree.
    pub path: PathBuf,
    /// The path before a rename, when the change is a rename.
    pub old_path: Option<PathBuf>,
    /// `None`: the whole file.
    pub partial: Option<PartialChange>,
}

/// Part of a file's changes, as previewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialChange {
    pub left_token: String,
    pub right_token: String,
    /// The hunks the person saw; refused if the provider computes others.
    pub hunks: Vec<crate::diff::Hunk>,
    pub selection: crate::diff::Selection,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VcsError {
    #[error("{0} was not found on PATH")]
    ToolMissing(String),
    #[error("cancelled")]
    Cancelled,
    #[error("timed out")]
    TimedOut,
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
    #[error("this repository has not been set up")]
    NotInitialised,
    #[error("the provider does not offer {0}")]
    Unsupported(&'static str),
    /// The content changed since it was shown: show it again.
    #[error("{0} changed since it was shown; review it again")]
    Stale(String),
}

/// Ordered set helper used by providers to declare capabilities.
pub fn capabilities(list: &[Capability]) -> BTreeSet<Capability> {
    list.iter().copied().collect()
}
