//! The shared operation framework (`sorite.vcs.operations`).
//!
//! A provider describes the operations it offers ([`OperationSpec`]): the
//! arguments they take and their impact (network, destructive, history
//! rewriting, running repository-controlled code, changing the working
//! tree). The core turns a request into a [`OperationPlan`] the person
//! reviews, rechecks ownership, permission and unsaved buffers when it
//! starts, runs it on a background thread with cancellation and progress,
//! and refreshes the registry afterwards. Providers never decide on
//! confirmation or consent themselves: they declare impact, the core
//! enforces it.
//!
//! Provider concepts (Git branches, rebase, stash, reflog) appear here only
//! as provider-qualified operation ids and argument sources.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::model::{Label, Repository};
use crate::provider::StatusContext;

/// Arguments of one operation, at most.
pub const MAX_ARGUMENTS: usize = 16;
/// Bytes of one argument value, at most (a commit message fits).
pub const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
/// Output lines kept from one operation.
pub const MAX_OUTPUT_LINES: usize = 200;
/// Items an inspection returns, at most.
pub const MAX_ITEMS: usize = 1_000;

/// What an operation may do. The core asks for confirmation when any of
/// `network`, `destructive` or `rewrites_history` is set, and refuses
/// `runs_repository_code` without the folder's execution permission.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Impact {
    /// Talks to another machine (credential helpers may run).
    pub network: bool,
    /// Loses something that cannot be recovered from the repository alone
    /// (a stash entry, an unmerged branch).
    pub destructive: bool,
    /// Replaces existing commits.
    pub rewrites_history: bool,
    /// Runs code the repository or its configuration names: hooks,
    /// filters, signing programs, credential or remote helpers.
    pub runs_repository_code: bool,
    /// Writes files in the working tree (unsaved buffers must be saved).
    pub changes_working_tree: bool,
    /// Only reads (inspections).
    pub read_only: bool,
}

impl Impact {
    pub fn needs_confirmation(self) -> bool {
        self.network || self.destructive || self.rewrites_history
    }
}

/// How an argument is entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamKind {
    /// One line of text.
    Text,
    /// Several lines (a commit message).
    Multiline,
    /// On or off (`"true"` / `"false"`).
    Flag,
    /// One of the values a provider lists for `source`
    /// ([`crate::VcsProvider::choices`]); `custom` allows any other value.
    Choice { source: String, custom: bool },
    /// An ordered list of items from `source`, each with one of
    /// `actions` (an interactive rebase plan). The value is one
    /// `action value` per line.
    Plan {
        source: String,
        actions: Vec<String>,
    },
    /// A folder inside an open workspace folder (clone target).
    Folder,
}

/// One argument of an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub id: String,
    pub label: String,
    pub kind: ParamKind,
    pub required: bool,
    pub default: Option<String>,
    /// A plan's items depend on these other arguments.
    pub depends_on: Vec<String>,
}

impl Param {
    pub fn new(id: &str, label: &str, kind: ParamKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            required: false,
            default: None,
            depends_on: Vec::new(),
        }
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn default(mut self, value: &str) -> Self {
        self.default = Some(value.into());
        self
    }

    pub fn depends_on(mut self, ids: &[&str]) -> Self {
        self.depends_on = ids.iter().map(|s| (*s).to_owned()).collect();
        self
    }
}

/// An operation a provider offers for a repository (or for a folder with
/// none: initialise, clone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationSpec {
    /// Provider-qualified id (`git.commit`).
    pub id: String,
    pub label: String,
    /// Group for menus (`Label::new("git.branches", "Branches")`).
    pub group: Label,
    pub params: Vec<Param>,
    pub impact: Impact,
}

/// Where an operation runs.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    Repository(&'a Repository),
    /// A folder no repository of this provider owns.
    Folder(&'a Path),
}

impl Target<'_> {
    pub fn path(&self) -> &Path {
        match self {
            Target::Repository(r) => &r.root,
            Target::Folder(p) => p,
        }
    }
}

/// A request to run one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationRequest {
    pub operation: String,
    pub args: BTreeMap<String, String>,
}

impl OperationRequest {
    pub fn new(operation: &str) -> Self {
        Self {
            operation: operation.into(),
            args: BTreeMap::new(),
        }
    }

    pub fn arg(mut self, id: &str, value: &str) -> Self {
        self.args.insert(id.into(), value.into());
        self
    }

    /// An argument, trimmed; `None` when absent or blank.
    pub fn get(&self, id: &str) -> Option<&str> {
        self.args
            .get(id)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    }

    pub fn flag(&self, id: &str) -> bool {
        self.get(id) == Some("true")
    }

    /// Bounds every request is checked against before a provider sees it.
    pub fn check_bounds(&self) -> Result<(), crate::VcsError> {
        if self.args.len() > MAX_ARGUMENTS {
            return Err(crate::VcsError::Refused("too many arguments".into()));
        }
        if let Some((k, _)) = self
            .args
            .iter()
            .find(|(k, v)| k.len() > 64 || v.len() > MAX_ARGUMENT_BYTES)
        {
            return Err(crate::VcsError::Refused(format!(
                "argument `{k}` is too long"
            )));
        }
        Ok(())
    }
}

/// What will happen, for the person to review before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationPlan {
    pub operation: String,
    pub label: String,
    /// One sentence: what it does to what.
    pub summary: String,
    /// The commands it runs, credentials redacted.
    pub commands: Vec<String>,
    /// Refs, files and remotes it changes.
    pub affected: Vec<String>,
    pub impact: Impact,
    /// What repository-controlled code may run (hooks, filters, signing,
    /// helpers), when any may.
    pub repository_code: Vec<String>,
    pub warnings: Vec<String>,
    /// A folder the operation creates or fills (initialise, clone); the
    /// registry looks there afterwards.
    pub creates: Option<PathBuf>,
}

/// A value an argument may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub detail: Option<String>,
    /// A folder the item names (a submodule, a worktree), for navigation.
    pub path: Option<PathBuf>,
}

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            detail: None,
            path: None,
        }
    }

    pub fn at(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// What the person allowed for this run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Consent {
    /// The folder may run code it controls (execution permission).
    pub repository_code: bool,
}

/// What a running operation may use.
#[derive(Clone)]
pub struct OperationContext {
    pub status: StatusContext,
    pub consent: Consent,
    /// The latest progress line (redacted), as the provider sees it.
    pub progress: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for OperationContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OperationContext")
            .field("consent", &self.consent)
            .finish_non_exhaustive()
    }
}

/// How an operation ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationOutcome {
    /// One sentence for people.
    pub message: String,
    /// The last lines of output, redacted and bounded.
    pub output: Vec<String>,
    /// Results of an inspection (stash entries, tags, reflog).
    pub items: Vec<Choice>,
    /// The operation stopped part way (conflicts) and waits for continue
    /// or abort: the provider's name for what is in progress.
    pub interrupted: Option<String>,
    /// Files left with conflicts.
    pub conflicts: Vec<PathBuf>,
}

/// Keep the last [`MAX_OUTPUT_LINES`] non-empty lines, redacted.
pub fn bounded_output<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    use ide_process::redaction;
    let mut kept: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut redactor = redaction::LineRedactor::new(redaction::Profile::Log);
    for line in lines {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let Some(line) = redactor.line(line) else {
            continue;
        };
        if kept.len() == MAX_OUTPUT_LINES {
            kept.pop_front();
        }
        kept.push_back(line);
    }
    kept.into()
}
