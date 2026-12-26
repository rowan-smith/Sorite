//! Version control in the core: one activation, refresh, cache and
//! cancellation path for every provider (`ide_vcs`).
//!
//! Nothing runs until a consumer asks ([`Ide::vcs_activate`]). Then the
//! repository registry is discovered on a background thread (files only),
//! and the status of each repository with a working tree is read through
//! its provider, a few at a time, with a cancellation flag each. The
//! watcher marks repositories dirty (a working tree change or a change in
//! their metadata); a short debounce later their status is read again. A
//! change of folders, permissions or the workspace cancels everything in
//! flight and results of the old generation are dropped.
//!
//! Consumers (explorer badges, status bar, commands, AI) read the cached,
//! provider-neutral views below; Git-only facts reach them as labels.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ide_vcs::{
    Cancel, Change, Discovery, IgnoreExplanation, Label, Limits, Registry, Repository,
    StatusContext, StatusReport, VcsError, VcsProvider,
};

use super::Ide;
use crate::subsystem::{Cx, Subsystem};

#[path = "vcs_diff.rs"]
pub mod diff;
#[path = "vcs_history.rs"]
pub mod history;
#[path = "vcs_merge.rs"]
pub mod merge;
#[path = "vcs_ops.rs"]
pub mod ops;
use crate::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};

/// Bounds of the version control subsystem.
#[derive(Debug, Clone, Copy)]
pub struct VcsLimits {
    /// Changes kept per repository.
    pub max_files: usize,
    /// Status reads running at once.
    pub max_running: usize,
    /// Quiet time after a change before status is read again.
    pub debounce: Duration,
    /// Window focus refreshes every status at most this often; focus
    /// changes in between are folded into one refresh at the end.
    pub focus_interval: Duration,
    /// After a failed read, automatic reads of that repository wait this
    /// long, doubling with each further failure up to `retry_max`.
    pub retry_base: Duration,
    pub retry_max: Duration,
    /// Reads that found the configuration changing under them are tried
    /// again this many times before the repository is reported failed.
    pub max_stale_retries: u32,
    pub discovery: Limits,
}

impl Default for VcsLimits {
    fn default() -> Self {
        Self {
            max_files: 10_000,
            max_running: 2,
            debounce: Duration::from_millis(300),
            focus_interval: Duration::from_secs(5),
            retry_base: Duration::from_secs(2),
            retry_max: Duration::from_secs(300),
            max_stale_retries: 4,
            discovery: Limits::default(),
        }
    }
}

type RepoKey = (String, PathBuf);

/// What is known about one repository's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoStatus {
    /// Being read for the first time.
    Loading,
    Ready(StatusReport),
    /// The provider could not read it (Git missing, refused, failed).
    Failed(String),
    /// No status: not set up, no working tree, or the provider offers none.
    Unavailable(String),
}

/// One repository for consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcsRepositoryView {
    pub provider: String,
    pub provider_label: String,
    pub root: PathBuf,
    pub labels: Vec<Label>,
    pub revision: Option<String>,
    /// The opaque identity of the current revision (contract 1.2), for
    /// noticing that it moved; never shown.
    pub head: Option<String>,
    pub read_only: bool,
    pub initialised: bool,
    pub working_tree: bool,
    /// Shared capabilities the provider offers (`status`, `ignore`).
    pub capabilities: Vec<&'static str>,
    /// Provider-only capabilities (`git.index`), for provider commands.
    pub provider_capabilities: Vec<Label>,
    pub status: RepoStatus,
    /// Changes owned by this repository (nested ones excluded).
    pub changes: usize,
    /// A status read is running or due.
    pub refreshing: bool,
}

/// The status of one path for consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcsPathStatus {
    pub provider: String,
    pub repo_root: PathBuf,
    pub change: Change,
    pub states: Vec<Label>,
    /// For a folder: the strongest change below it, not its own.
    pub inherited: bool,
}

/// A provider for consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcsProviderView {
    pub id: String,
    pub label: String,
    pub capabilities: Vec<&'static str>,
    pub provider_capabilities: Vec<Label>,
}

enum Message {
    Discovered {
        generation: u64,
        discovery: Discovery,
    },
    Status {
        generation: u64,
        key: RepoKey,
        result: Result<StatusReport, VcsError>,
    },
}

/// How often the version control subsystem read, folded or held back
/// status reads (diagnostics and tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VcsCounters {
    /// Status reads started.
    pub status_reads: u64,
    /// Requests for a repository already due or being read, folded into
    /// that read.
    pub coalesced: u64,
    /// Window focus refreshes folded into a later one.
    pub focus_coalesced: u64,
    /// Reads started again after a stale or failed read.
    pub retries: u64,
    /// Times a due read waited for a failure's back-off.
    pub held_back: u64,
    /// Repositories that stopped retrying (reported failed).
    pub gave_up: u64,
}

/// Back-off of one repository after failed reads.
#[derive(Debug, Clone, Copy)]
struct Backoff {
    failures: u32,
    not_before: Instant,
}

/// Compiled-in providers that a bundled extension binds (EM-009): the
/// provider id its manifest names, and the provider's own id (its header
/// stays `sorite.vcs/<id>`, an alias that keeps saved state working).
/// A provider not listed here (one a host or test registers) is always
/// admitted.
pub(crate) const BOUND_PROVIDERS: &[(&str, &str)] = &[("sorite.git/git", "git")];

/// The Git provider's own id.
fn ide_vcs_git_id() -> &'static str {
    BOUND_PROVIDERS[0].1
}

/// The surface that turns version control on: activates the extensions
/// that bind a provider (`onView:sorite.vcs/vcs`).
pub const VCS_SURFACE: &str = "sorite.vcs/vcs";

pub(crate) struct VcsState {
    registry: Registry,
    /// Every compiled-in provider; the registry holds those admitted.
    all: Vec<Arc<dyn VcsProvider>>,
    /// Providers bound to an extension that is not enabled (EM-009).
    excluded: BTreeSet<String>,
    limits: VcsLimits,
    active: bool,
    /// Bumped when folders, permissions or the workspace change.
    generation: u64,
    /// Status results changed this turn (read by `Ide::vcs_tick`).
    polled: bool,
    discovering: Option<Cancel>,
    statuses: BTreeMap<RepoKey, RepoStatus>,
    dirty: BTreeSet<RepoKey>,
    refresh_at: Option<Instant>,
    running: HashMap<RepoKey, Cancel>,
    /// Repositories whose last read failed, and when to read them again.
    backoff: HashMap<RepoKey, Backoff>,
    /// Last focus refresh, and a folded one waiting for the interval.
    focus_at: Option<Instant>,
    focus_due: Option<Instant>,
    counters: VcsCounters,
    /// Owner-filtered changes, by path.
    files: HashMap<PathBuf, VcsPathStatus>,
    /// Strongest change below each folder.
    folders: HashMap<PathBuf, VcsPathStatus>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    supervisor: ide_process::Supervisor,
    waker: Arc<dyn Fn() + Send + Sync>,
    /// Bumped whenever a view changed.
    version: u64,
    diffs: diff::DiffState,
    ops: ops::OpsState,
    history: history::HistoryState,
    merges: merge::MergeSessions,
    /// Index writes (staging, marking resolved) per repository root: they
    /// run one at a time and never beside an operation in that repository.
    writes: IndexWrites,
    /// Bounded lanes for every version-control job (PF-006, R-16).
    pub(crate) pool: crate::pool::Pool,
}

#[derive(Default)]
pub(crate) struct IndexWrites {
    /// Held by the worker thread while it writes.
    locks: HashMap<PathBuf, Arc<std::sync::Mutex<()>>>,
    /// Started and not yet reported back.
    pending: HashMap<PathBuf, usize>,
}

impl IndexWrites {
    /// Start a write in `root`: the lock the worker must hold.
    pub(crate) fn begin(&mut self, root: &Path) -> Arc<std::sync::Mutex<()>> {
        *self.pending.entry(root.to_path_buf()).or_default() += 1;
        self.locks.entry(root.to_path_buf()).or_default().clone()
    }

    /// A write in `root` reported back (or never started).
    pub(crate) fn end(&mut self, root: &Path) {
        if let Some(n) = self.pending.get_mut(root) {
            *n -= 1;
            if *n == 0 {
                self.pending.remove(root);
                self.locks.remove(root);
            }
        }
    }

    /// Whether a write is pending in `root` or a repository nested in or
    /// around it.
    pub(crate) fn busy(&self, root: &Path) -> bool {
        self.pending
            .keys()
            .any(|r| r == root || r.starts_with(root) || root.starts_with(r))
    }
}

impl std::fmt::Debug for VcsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VcsState")
            .field("active", &self.active)
            .field("repositories", &self.registry.repositories().len())
            .finish()
    }
}

impl VcsState {
    pub(crate) fn new(
        providers: Vec<Arc<dyn VcsProvider>>,
        limits: VcsLimits,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (tx, rx) = channel();
        Self {
            registry: Registry::new(providers.clone()),
            all: providers,
            excluded: BTreeSet::new(),
            limits,
            active: false,
            generation: 0,
            polled: false,
            discovering: None,
            statuses: BTreeMap::new(),
            dirty: BTreeSet::new(),
            refresh_at: None,
            running: HashMap::new(),
            backoff: HashMap::new(),
            focus_at: None,
            focus_due: None,
            counters: VcsCounters::default(),
            files: HashMap::new(),
            folders: HashMap::new(),
            tx,
            rx,
            supervisor: ide_process::Supervisor::new(),
            waker,
            version: 0,
            diffs: diff::DiffState::default(),
            ops: ops::OpsState::default(),
            history: history::HistoryState::default(),
            merges: merge::MergeSessions::default(),
            writes: IndexWrites::default(),
            pool: crate::pool::Pool::default(),
        }
    }

    /// Ignore rules of every enabled provider, for the exclusion service.
    pub(crate) fn ignore_rules(&self) -> Vec<(String, Arc<dyn ide_vcs::IgnoreRules>)> {
        self.registry
            .providers()
            .iter()
            .filter_map(|p| p.ignore_rules().map(|r| (p.id().to_owned(), r)))
            .collect()
    }

    pub(crate) fn refused(&self) -> &[ide_vcs::Refusal] {
        self.registry.refused()
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        [
            self.refresh_at,
            self.focus_due,
            self.diffs.next_deadline(),
            self.history.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn cancel_all(&mut self) {
        if let Some(cancel) = self.discovering.take() {
            cancel.cancel();
        }
        for (_, cancel) in self.running.drain() {
            cancel.cancel();
        }
    }

    fn rebuild_index(&mut self) {
        self.files.clear();
        self.folders.clear();
        for ((provider, root), status) in &self.statuses {
            let RepoStatus::Ready(report) = status else {
                continue;
            };
            let Some(repo) = self.registry.repository(provider, root) else {
                continue;
            };
            for file in &report.files {
                if !self.registry.owns(repo, &file.path) {
                    continue;
                }
                let view = VcsPathStatus {
                    provider: provider.clone(),
                    repo_root: root.clone(),
                    change: file.change.clone(),
                    states: file.states.clone(),
                    inherited: false,
                };
                let mut folder = file.path.parent();
                while let Some(dir) = folder {
                    if !dir.starts_with(root) {
                        break;
                    }
                    let stronger = self
                        .folders
                        .get(dir)
                        .is_none_or(|known| file.change.weight() > known.change.weight());
                    if stronger {
                        self.folders.insert(
                            dir.to_path_buf(),
                            VcsPathStatus {
                                inherited: true,
                                states: Vec::new(),
                                ..view.clone()
                            },
                        );
                    }
                    if dir == root {
                        break;
                    }
                    folder = dir.parent();
                }
                self.files.insert(file.path.clone(), view);
            }
        }
    }
}

fn offered(provider: &dyn VcsProvider) -> (Vec<&'static str>, Vec<Label>) {
    let offer = provider.offer();
    (
        offer.capabilities.iter().map(|c| c.id()).collect(),
        offer.provider_capabilities,
    )
}

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn vcs_supervisor(&self) -> ide_process::Supervisor {
        self.vcs.supervisor.clone()
    }

    /// Turn version control on for this session (lazy activation): the
    /// first consumer that shows it calls this. Cheap when already on.
    pub fn vcs_activate(&mut self) {
        if self.vcs.active {
            return;
        }
        self.vcs.active = true;
        // Read-only VCS runs in restricted folders too: a named elevation.
        let _ = self.elevate(
            &crate::access::first_party("vcs"),
            crate::access::Elevation::VcsReadOnly,
        );
        // The extensions that bind a provider wake as version control is
        // used (EM-009); their providers are admitted whether or not they
        // are active, so this changes nothing discovery sees.
        self.activate_extensions(
            &ide_extensions::ActivationEvent::View(VCS_SURFACE.to_owned()),
            None,
        );
        self.vcs_discover();
        if self.vcs_admits(ide_vcs_git_id()) {
            self.toolchains_activate([super::tool_discovery::GIT_ECOSYSTEM.to_owned()]);
        }
    }

    /// The capability contracts the compiled-in provider `id` offers
    /// (admitted or not).
    pub(crate) fn vcs_provider_offer(&self, id: &str) -> Option<Vec<&'static str>> {
        self.vcs.all.iter().find(|p| p.id() == id).map(|p| {
            let mut contracts: Vec<&'static str> = p
                .offer()
                .capabilities
                .iter()
                .map(|c| c.contract())
                .collect();
            contracts.dedup();
            contracts
        })
    }

    /// The admitted providers (file-only probes for agent ownership).
    pub(crate) fn vcs_admitted_providers(&self) -> Vec<Arc<dyn VcsProvider>> {
        self.vcs.registry.providers().to_vec()
    }

    /// Whether the provider `id` (its own id, `git`) is admitted: not
    /// bound to an extension that is off (EM-009).
    pub(crate) fn vcs_admits(&self, id: &str) -> bool {
        !self.vcs.excluded.contains(id)
    }

    /// The providers (own ids) `extension` binds: a bundled extension
    /// whose manifest binds `sorite.vcs.provider` to a compiled-in
    /// provider named after itself. Trust comes from the host (bundled
    /// source, own namespace, the host's table), never from the manifest.
    pub(crate) fn vcs_providers_of(&self, extension: &str) -> BTreeSet<String> {
        let Some(record) = self.extensions.get(extension) else {
            return BTreeSet::new();
        };
        let Some(manifest) = record.manifest.as_ref() else {
            return BTreeSet::new();
        };
        if record.source != ide_extensions::ExtensionSource::Bundled {
            return BTreeSet::new();
        }
        manifest
            .declared_capability_bindings()
            .into_iter()
            .filter(|b| {
                b.contract == ide_vcs::CONTRACT_ID
                    && b.status() == ide_extensions::contracts::BindingStatus::Available
            })
            .filter(|b| {
                b.provider
                    .split_once('/')
                    .is_some_and(|(owner, _)| owner == extension)
            })
            .filter_map(|b| {
                BOUND_PROVIDERS
                    .iter()
                    .find(|(bound, _)| *bound == b.provider)
                    .map(|(_, own)| (*own).to_owned())
            })
            .collect()
    }

    /// Admit the bound providers whose extension is enabled and leave out
    /// the rest (EM-009), from [`Ide::extensions_changed`]. When the set
    /// changes, a provider that went is forgotten as if it had never been
    /// there: its reads, operations, diffs, history and merges are
    /// cancelled or dropped, its repositories become unmanaged folders
    /// and discovery runs again with the providers that remain. Returns
    /// whether anything changed.
    pub(crate) fn vcs_bind_providers(&mut self) -> bool {
        let mut admitted = BTreeSet::new();
        for record in self.extensions.records() {
            if record.is_enabled() {
                admitted.extend(self.vcs_providers_of(&record.id));
            }
        }
        let excluded: BTreeSet<String> = BOUND_PROVIDERS
            .iter()
            .map(|(_, own)| (*own).to_owned())
            .filter(|own| !admitted.contains(own))
            .collect();
        if excluded == self.vcs.excluded {
            return false;
        }
        let gone: BTreeSet<String> = excluded.difference(&self.vcs.excluded).cloned().collect();
        self.vcs.excluded = excluded;
        // Operations of a provider that went are cancelled (their process
        // is killed); the others keep running.
        for (target, cancel) in self.vcs.ops.running_targets() {
            if gone.contains(&target.provider) {
                cancel.cancel();
            }
        }
        self.vcs.cancel_all();
        self.vcs.generation += 1;
        let providers: Vec<Arc<dyn VcsProvider>> = self
            .vcs
            .all
            .iter()
            .filter(|p| !self.vcs.excluded.contains(p.id()))
            .cloned()
            .collect();
        self.vcs.registry = Registry::new(providers);
        self.vcs.statuses.clear();
        self.vcs.dirty.clear();
        self.vcs.refresh_at = None;
        self.vcs.backoff.clear();
        self.vcs.focus_due = None;
        self.vcs.files.clear();
        self.vcs.folders.clear();
        self.vcs.diffs.clear();
        self.vcs.history.clear();
        self.vcs.merges.clear();
        self.exclusions.set_boundaries(Vec::new());
        self.exclusions.set_left_out(self.vcs.excluded.clone());
        if gone.contains(ide_vcs_git_id()) {
            self.toolchains_deactivate_unowned();
        }
        if self.vcs.active {
            self.vcs_discover();
            if self.vcs_admits(ide_vcs_git_id()) {
                self.toolchains_activate([super::tool_discovery::GIT_ECOSYSTEM.to_owned()]);
            }
        }
        self.vcs.version += 1;
        self.mark(crate::invalidations::Invalidation::Vcs);
        true
    }

    /// Running operations of providers `extension` binds (EM-009), as
    /// (run id, label).
    pub(crate) fn vcs_owned_operations(&self, extension: &str) -> Vec<(u64, String)> {
        let providers = self.vcs_providers_of(extension);
        if providers.is_empty() {
            return Vec::new();
        }
        self.vcs
            .ops
            .running_runs()
            .into_iter()
            .filter(|(_, provider, _)| providers.contains(provider))
            .map(|(id, _, label)| (id, label))
            .collect()
    }

    pub fn vcs_active(&self) -> bool {
        self.vcs.active
    }

    /// Bumped whenever repositories or statuses changed.
    pub fn vcs_version(&self) -> u64 {
        self.vcs.version
    }

    /// Whether discovery is running.
    pub fn vcs_discovering(&self) -> bool {
        self.vcs.discovering.is_some()
    }

    /// Enabled providers and what they offer.
    pub fn vcs_providers(&self) -> Vec<VcsProviderView> {
        self.vcs
            .registry
            .providers()
            .iter()
            .map(|p| {
                let (capabilities, provider_capabilities) = offered(p.as_ref());
                VcsProviderView {
                    id: p.id().to_owned(),
                    label: p.label().to_owned(),
                    capabilities,
                    provider_capabilities,
                }
            })
            .collect()
    }

    /// Headers of the enabled version control providers.
    pub(crate) fn vcs_headers(&self) -> &[ide_contracts::wire::ProviderHeader] {
        self.vcs.registry.headers()
    }

    /// Providers that were not enabled, and why.
    pub fn vcs_refused(&self) -> Vec<ide_vcs::Refusal> {
        self.vcs.registry.refused().to_vec()
    }

    /// Known repositories, outermost first.
    pub fn vcs_repositories(&self) -> Vec<VcsRepositoryView> {
        let mut views: Vec<VcsRepositoryView> = self
            .vcs
            .registry
            .repositories()
            .iter()
            .map(|repo| self.repository_view(repo))
            .collect();
        views.sort_by(|a, b| {
            a.root
                .components()
                .count()
                .cmp(&b.root.components().count())
                .then_with(|| a.root.cmp(&b.root))
        });
        views
    }

    fn repository_view(&self, repo: &Repository) -> VcsRepositoryView {
        let key = (repo.provider.clone(), repo.root.clone());
        let provider = self.vcs.registry.provider(&repo.provider);
        let (capabilities, provider_capabilities) =
            provider.map(|p| offered(p.as_ref())).unwrap_or_default();
        let status = self
            .vcs
            .statuses
            .get(&key)
            .cloned()
            .unwrap_or_else(|| unavailable(repo, provider.map(|p| p.as_ref())));
        let revision = match &status {
            RepoStatus::Ready(report) => report.revision.clone().or(repo.revision.clone()),
            _ => repo.revision.clone(),
        };
        let head = match &status {
            RepoStatus::Ready(report) => report.head.clone(),
            _ => None,
        };
        let changes = self
            .vcs
            .files
            .values()
            .filter(|f| f.provider == repo.provider && f.repo_root == repo.root)
            .count();
        VcsRepositoryView {
            provider: repo.provider.clone(),
            provider_label: provider.map(|p| p.label().to_owned()).unwrap_or_default(),
            root: repo.root.clone(),
            labels: repo.labels.clone(),
            revision,
            head,
            read_only: repo.read_only,
            initialised: repo.initialised,
            working_tree: repo.working_tree,
            capabilities,
            provider_capabilities,
            status,
            changes,
            refreshing: self.vcs.running.contains_key(&key) || self.vcs.dirty.contains(&key),
        }
    }

    /// The repository that owns `path`, if any.
    pub fn vcs_owner(&self, path: &Path) -> Option<VcsRepositoryView> {
        self.vcs
            .registry
            .owner(path)
            .map(|repo| self.repository_view(repo))
    }

    /// The status of a path: its own change, or for a folder the strongest
    /// change below it.
    pub fn vcs_path_status(&self, path: &Path) -> Option<VcsPathStatus> {
        if let Some(own) = self.vcs.files.get(path) {
            return Some(own.clone());
        }
        if let Some(below) = self.vcs.folders.get(path) {
            return Some(below.clone());
        }
        // Inside an untracked folder that the provider summarised.
        let mut folder = path.parent();
        while let Some(dir) = folder {
            if let Some(f) = self.vcs.files.get(dir)
                && f.change == Change::Untracked
            {
                return Some(VcsPathStatus {
                    inherited: true,
                    ..f.clone()
                });
            }
            folder = dir.parent();
        }
        None
    }

    /// Every change owned by a repository (sorted by path).
    pub fn vcs_changes(&self, provider: &str, root: &Path) -> Vec<(PathBuf, VcsPathStatus)> {
        let mut changes: Vec<(PathBuf, VcsPathStatus)> = self
            .vcs
            .files
            .iter()
            .filter(|(_, f)| f.provider == provider && f.repo_root == root)
            .map(|(p, f)| (p.clone(), f.clone()))
            .collect();
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        changes
    }

    /// Why a path is ignored (or re-included), from the provider that
    /// decides for it.
    pub fn vcs_explain_ignore(&self, path: &Path, is_dir: bool) -> Option<IgnoreExplanation> {
        self.exclusions.explain(path, is_dir)
    }

    /// A reviewed edit adding a rule that ignores `path` (the provider
    /// picks the file and the rule). Nothing is written until the user
    /// applies it.
    pub fn vcs_propose_ignore(&self, path: &Path, is_dir: bool) -> Result<EditProposal, String> {
        if self.owner_root(path).is_none() {
            return Err("The path is outside the workspace.".into());
        }
        let proposal = self
            .exclusions
            .propose(path, is_dir)
            .ok_or("No version control provider can ignore this path.")?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file_name = proposal
            .file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (target, edit) =
            if let Some(doc) = self.documents.values().find(|d| d.path == proposal.file) {
                let text = doc.text.text().to_string();
                let prefix = if text.is_empty() || text.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                let end = doc.text.len_chars();
                (
                    ChangeTarget::Document {
                        id: doc.id,
                        revision: doc.revision(),
                    },
                    TextChange::chars(end..end, format!("{prefix}{}\n", proposal.line)),
                )
            } else if proposal.file.exists() {
                let text = read_small(&proposal.file)?;
                let prefix = if text.is_empty() || text.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                let end = text.chars().count();
                (
                    ChangeTarget::File {
                        path: proposal.file.clone(),
                        version: None,
                    },
                    TextChange::chars(end..end, format!("{prefix}{}\n", proposal.line)),
                )
            } else {
                (
                    ChangeTarget::NewFile {
                        path: proposal.file.clone(),
                    },
                    TextChange::chars(0..0, format!("{}\n", proposal.line)),
                )
            };
        Ok(EditProposal {
            kind: Default::default(),
            title: format!("Ignore {name}"),
            source: ProposalSource::User,
            explanation: format!("Add `{}` to {file_name}.", proposal.line),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target,
                edits: vec![edit],
            }],
        })
    }

    /// Read every repository's status again now.
    pub fn vcs_refresh(&mut self) {
        // Asked for: failed repositories are tried again at once.
        self.vcs.backoff.clear();
        if !self.vcs.active {
            self.vcs_activate();
            return;
        }
        self.vcs_discover();
    }

    /// Turn version control off: cancel everything and forget it.
    pub fn vcs_deactivate(&mut self) {
        self.vcs.cancel_all();
        self.vcs.active = false;
        self.vcs.generation += 1;
        self.vcs.registry.clear();
        self.vcs.statuses.clear();
        self.vcs.dirty.clear();
        self.vcs.refresh_at = None;
        self.vcs.backoff.clear();
        self.vcs.focus_due = None;
        self.vcs.files.clear();
        self.vcs.folders.clear();
        self.vcs.diffs.clear();
        self.vcs.history.clear();
        self.vcs.merges.clear();
        self.exclusions.set_boundaries(Vec::new());
        self.vcs.version += 1;
        self.mark(crate::invalidations::Invalidation::Vcs);
    }

    /// Roots of repositories that are linked working trees (Git
    /// worktrees), whose metadata is shared with another tree.
    pub(crate) fn vcs_linked_worktrees(&self) -> Vec<PathBuf> {
        self.vcs
            .registry
            .repositories()
            .iter()
            .filter(|r| r.working_tree && r.storage != r.common_storage)
            .map(|r| r.root.clone())
            .collect()
    }

    /// Processes the subsystem still owns (tests: clean-up).
    pub fn vcs_live_processes(&self) -> usize {
        self.vcs.supervisor.live().len()
    }

    /// From the watcher: these paths changed. Marks the repositories whose
    /// status may have changed; new metadata rediscovers.
    pub(super) fn vcs_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        if !self.vcs.active {
            return;
        }
        if rescan {
            self.vcs_discover();
            return;
        }
        let metadata = self.vcs.registry.metadata_names();
        let mut rediscover = false;
        let mut dirty = BTreeSet::new();
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // A repository appeared, disappeared or declared submodules.
            if metadata.iter().any(|m| m == name) || name == ".gitmodules" {
                rediscover = true;
            }
            for repo in self.vcs.registry.repositories() {
                let provider = self.vcs.registry.provider(&repo.provider);
                let changed = provider.is_some_and(|p| p.metadata_changed(repo, path));
                if changed || (repo.working_tree && self.vcs.registry.owns(repo, path)) {
                    dirty.insert((repo.provider.clone(), repo.root.clone()));
                }
            }
        }
        if rediscover {
            self.vcs_discover();
            return;
        }
        if !dirty.is_empty() {
            self.vcs_mark_dirty(dirty);
            self.vcs_schedule(Instant::now() + self.vcs.limits.debounce);
        }
    }

    /// Counters of the version control subsystem.
    pub fn vcs_counters(&self) -> VcsCounters {
        self.vcs.counters
    }

    /// Metadata folder names of every enabled provider (`.git`).
    pub(super) fn vcs_metadata_names(&self) -> Vec<String> {
        self.vcs.registry.metadata_names()
    }

    /// Metadata folders of known repositories, for the watcher.
    pub(super) fn vcs_watch_folders(&self) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        for repo in self.vcs.registry.repositories() {
            if repo.working_tree && repo.initialised {
                folders.push(repo.storage.clone());
                if repo.common_storage != repo.storage {
                    folders.push(repo.common_storage.clone());
                }
            }
        }
        folders.sort();
        folders.dedup();
        folders
    }

    /// From [`Ide::poll`], after the subsystem's own poll: results of
    /// diffs, operations, history and merges, which read documents.
    pub(super) fn vcs_tick(&mut self, now: Instant, events: &mut Vec<super::IdeEvent>) {
        if !self.vcs.active {
            return;
        }
        let mut changed = std::mem::take(&mut self.vcs.polled);
        changed |= self.vcs_diff_tick(now);
        changed |= self.vcs_ops_tick();
        changed |= self.vcs_history_tick(now);
        changed |= self.vcs_merge_tick();
        if changed {
            self.vcs.version += 1;
            self.mark(crate::invalidations::Invalidation::Vcs);
            events.push(super::IdeEvent::Changed);
        }
    }

    fn vcs_discover(&mut self) {
        let mut parts = self.parts(Instant::now());
        parts.vcs.discover(&mut parts.cx);
    }

    fn vcs_mark_dirty(&mut self, keys: impl IntoIterator<Item = RepoKey>) {
        self.vcs.mark_dirty(keys);
    }

    fn vcs_schedule(&mut self, at: Instant) {
        self.vcs.schedule(at);
    }

    /// Read every status again after a short pause (the window regained
    /// focus). See [`VcsState::mark_all_dirty`].
    pub(super) fn vcs_mark_all_dirty(&mut self) {
        self.vcs.mark_all_dirty(Instant::now());
    }
}
impl VcsState {
    fn discover(&mut self, cx: &mut Cx<'_>) {
        self.cancel_all();
        self.generation += 1;
        let cancel = Cancel::new();
        self.discovering = Some(cancel.clone());
        let registry = self.registry.clone();
        let roots = cx.root_paths();
        let limits = self.limits.discovery;
        let exclusions = cx.exclusions.clone();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let generation = self.generation;
        let spawned = self.pool.spawn(crate::pool::Lane::VcsStatus, move || {
            let skip = |dir: &Path| {
                dir.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| exclusions.is_excluded_name(n))
            };
            let discovery = registry.discover(&roots, limits, &skip, &cancel);
            let _ = tx.send(Message::Discovered {
                generation,
                discovery,
            });
            waker();
        });
        if let Err(err) = spawned {
            log::warn!("could not start version control discovery: {err}");
            self.discovering = None;
        }
        self.version += 1;
        cx.mark(crate::invalidations::Invalidation::Vcs);
    }

    /// Queue reads; a repository already queued gets one read, not two.
    /// One being read now is read once more after it (its result may
    /// predate the change).
    fn mark_dirty(&mut self, keys: impl IntoIterator<Item = RepoKey>) {
        for key in keys {
            if !self.dirty.insert(key) {
                self.counters.coalesced += 1;
            }
        }
    }

    /// Read due repositories at `at`, or earlier if already scheduled: a
    /// steady stream of changes (a build writing files) must not keep
    /// pushing the read back.
    fn schedule(&mut self, at: Instant) {
        self.refresh_at = Some(self.refresh_at.map_or(at, |t| t.min(at)));
    }

    /// Read every status again after a short pause (the window regained
    /// focus: anything may have changed, watched or not).
    ///
    /// At most one such refresh per `focus_interval`: focus changes in
    /// between (a dialog, another window flashing) fold into one refresh
    /// at the end of the interval, so focus can never drive a loop of
    /// reads.
    fn mark_all_dirty(&mut self, now: Instant) {
        if !self.active {
            return;
        }
        if let Some(last) = self.focus_at
            && now < last + self.limits.focus_interval
        {
            self.counters.focus_coalesced += 1;
            self.focus_due = Some(last + self.limits.focus_interval);
            return;
        }
        self.focus_at = Some(now);
        self.focus_due = None;
        let keys: Vec<RepoKey> = self
            .registry
            .repositories()
            .iter()
            .filter(|repo| {
                let provider = self.registry.provider(&repo.provider);
                can_read_status(repo, provider.map(|p| p.as_ref()))
            })
            .map(|repo| (repo.provider.clone(), repo.root.clone()))
            .collect();
        self.mark_dirty(keys);
        if !self.dirty.is_empty() {
            self.schedule(now + self.limits.debounce);
        }
    }

    /// Status work of one turn: a folded focus refresh, discovery and
    /// status results, and due reads. Returns whether anything shown
    /// changed.
    fn poll_status(&mut self, cx: &mut Cx<'_>) -> bool {
        let now = cx.now;
        let mut changed = false;
        if self.focus_due.is_some_and(|t| now >= t) {
            self.focus_due = None;
            self.focus_at = None;
            self.mark_all_dirty(now);
        }
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Discovered {
                    generation,
                    discovery,
                } => {
                    if generation != self.generation || discovery.cancelled {
                        continue;
                    }
                    self.discovering = None;
                    self.registry.apply(discovery);
                    let boundaries = self
                        .registry
                        .repositories()
                        .iter()
                        .filter(|r| r.working_tree)
                        .map(|r| crate::exclusions::Boundary {
                            root: r.root.clone(),
                            provider: r.provider.clone(),
                        })
                        .collect();
                    cx.exclusions.set_boundaries(boundaries);
                    let known: BTreeSet<RepoKey> = self
                        .registry
                        .repositories()
                        .iter()
                        .map(|r| (r.provider.clone(), r.root.clone()))
                        .collect();
                    self.statuses.retain(|k, _| known.contains(k));
                    for repo in self.registry.repositories().to_vec() {
                        let key = (repo.provider.clone(), repo.root.clone());
                        let provider = self.registry.provider(&repo.provider).cloned();
                        if can_read_status(&repo, provider.as_deref()) {
                            self.statuses
                                .entry(key.clone())
                                .or_insert(RepoStatus::Loading);
                            self.dirty.insert(key);
                        } else {
                            self.statuses
                                .insert(key, unavailable(&repo, provider.as_deref()));
                        }
                    }
                    self.refresh_at = Some(now);
                    self.rebuild_index();
                    changed = true;
                }
                Message::Status {
                    generation,
                    key,
                    result,
                } => {
                    if generation != self.generation {
                        continue;
                    }
                    self.running.remove(&key);
                    if self.registry.repository(&key.0, &key.1).is_none() {
                        continue;
                    }
                    let status = match result {
                        Ok(report) => {
                            self.backoff.remove(&key);
                            RepoStatus::Ready(report)
                        }
                        Err(VcsError::Cancelled) => continue,
                        // The configuration changed while reading: keep the
                        // last status and read again soon, a bounded number
                        // of times.
                        Err(VcsError::Stale(reason)) => {
                            let failures = self.back_off(&key, now);
                            if failures <= self.limits.max_stale_retries {
                                log::info!(
                                    "version control: status of {} was stale ({reason}); retry {failures} of {}",
                                    key.1.display(),
                                    self.limits.max_stale_retries
                                );
                                self.mark_dirty([key]);
                                continue;
                            }
                            self.counters.gave_up += 1;
                            RepoStatus::Failed(format!(
                                "the repository's configuration kept changing while its status was read ({reason}); refresh to try again"
                            ))
                        }
                        Err(VcsError::NotInitialised) => {
                            self.backoff.remove(&key);
                            RepoStatus::Unavailable(VcsError::NotInitialised.to_string())
                        }
                        Err(err) => {
                            // Shown in the status; automatic reads back off
                            // so a broken repository or tool cannot cause a
                            // storm of launches.
                            let failures = self.back_off(&key, now);
                            log::warn!(
                                "version control: status of {} failed (attempt {failures}, next automatic read in {} s): {err}",
                                key.1.display(),
                                self.backoff[&key]
                                    .not_before
                                    .saturating_duration_since(now)
                                    .as_secs()
                            );
                            RepoStatus::Failed(err.to_string())
                        }
                    };
                    self.diffs.bump_epoch(&key);
                    self.statuses.insert(key, status);
                    self.rebuild_index();
                    changed = true;
                }
            }
        }
        if self.refresh_at.is_some_and(|t| now >= t) {
            self.refresh_at = None;
            let mut held: Option<Instant> = None;
            let mut due: Vec<RepoKey> = Vec::new();
            for key in &self.dirty {
                if self.running.contains_key(key) {
                    continue;
                }
                match self.backoff.get(key) {
                    Some(b) if b.not_before > now => {
                        self.counters.held_back += 1;
                        held = Some(held.map_or(b.not_before, |t| t.min(b.not_before)));
                    }
                    _ => due.push(key.clone()),
                }
            }
            if let Some(at) = held {
                self.refresh_at = Some(at);
            }
            for key in due {
                if self.running.len() >= self.limits.max_running {
                    // The rest start as these finish.
                    let soon = now + self.limits.debounce;
                    self.refresh_at = Some(self.refresh_at.map_or(soon, |t| t.min(soon)));
                    break;
                }
                self.dirty.remove(&key);
                if self.backoff.contains_key(&key) {
                    self.counters.retries += 1;
                }
                self.start_status(cx, key);
                changed = true;
            }
        }
        if self.refresh_at.is_none()
            && self.running.len() < self.limits.max_running
            && let Some(at) = self
                .dirty
                .iter()
                .filter(|k| !self.running.contains_key(*k))
                .map(|k| self.backoff.get(k).map_or(now, |b| b.not_before.max(now)))
                .min()
        {
            self.refresh_at = Some(at);
        }
        changed
    }

    /// Record a failed read of `key`: the next automatic read waits
    /// `retry_base`, doubling per failure up to `retry_max`. Returns the
    /// number of failures in a row.
    fn back_off(&mut self, key: &RepoKey, now: Instant) -> u32 {
        let limits = self.limits;
        let entry = self.backoff.entry(key.clone()).or_insert(Backoff {
            failures: 0,
            not_before: now,
        });
        entry.failures = entry.failures.saturating_add(1);
        let factor = 1u32 << (entry.failures - 1).min(16);
        let wait = limits
            .retry_base
            .saturating_mul(factor)
            .min(limits.retry_max);
        entry.not_before = now + wait;
        entry.failures
    }

    fn start_status(&mut self, cx: &Cx<'_>, key: RepoKey) {
        let Some(repo) = self.registry.repository(&key.0, &key.1).cloned() else {
            return;
        };
        let Some(provider) = self.registry.provider(&key.0).cloned() else {
            return;
        };
        let workspace = cx
            .access
            .owner_root(&repo.root)
            .map(|w| w.root().to_path_buf())
            .or_else(|| {
                cx.access
                    .roots
                    .iter()
                    .find(|r| r.root().starts_with(&repo.root))
                    .map(|r| r.root().to_path_buf())
            })
            .unwrap_or_else(|| repo.root.clone());
        let cancel = Cancel::new();
        let ctx = StatusContext {
            supervisor: self.supervisor.clone(),
            workspace,
            max_files: self.limits.max_files,
            cancel: cancel.clone(),
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let generation = self.generation;
        let thread_key = key.clone();
        let spawned = self.pool.spawn(crate::pool::Lane::VcsStatus, move || {
            let result = provider.status(&repo, &ctx);
            let _ = tx.send(Message::Status {
                generation,
                key: thread_key,
                result,
            });
            waker();
        });
        match spawned {
            Ok(_) => {
                self.counters.status_reads += 1;
                self.running.insert(key, cancel);
            }
            Err(err) => {
                log::warn!("could not start a version control status read: {err}");
                self.dirty.insert(key);
            }
        }
    }
}

impl Subsystem for VcsState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        if self.active && self.poll_status(cx) {
            self.polled = true;
        }
    }

    /// Forget repositories of folders that left; discover again over the
    /// folders now open (none: cancel everything).
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        if !self.active {
            return;
        }
        let roots = cx.root_paths();
        self.registry.retain_roots(&roots);
        self.statuses
            .retain(|(p, r), _| self.registry.repository(p, r).is_some());
        self.rebuild_index();
        if roots.is_empty() {
            self.cancel_all();
            self.ops.cancel_all();
            self.history.clear();
            self.merges.clear();
            self.generation += 1;
            self.version += 1;
            cx.mark(crate::invalidations::Invalidation::Vcs);
            return;
        }
        self.discover(cx);
    }

    // Read-only status, diff and history work runs in restricted folders
    // too (the `VcsReadOnly` elevation); operations check access when they
    // start. Nothing running depends on a permission.

    fn shutdown(&mut self) {
        self.cancel_all();
        self.ops.cancel_all();
    }
}

fn can_read_status(repo: &Repository, provider: Option<&dyn VcsProvider>) -> bool {
    repo.working_tree
        && repo.initialised
        && provider.is_some_and(|p| p.offer().has(ide_vcs::Capability::Status))
}

fn unavailable(repo: &Repository, provider: Option<&dyn VcsProvider>) -> RepoStatus {
    if !repo.initialised {
        RepoStatus::Unavailable("Not set up".into())
    } else if !repo.working_tree {
        RepoStatus::Unavailable("No working tree".into())
    } else if !provider.is_some_and(|p| p.offer().has(ide_vcs::Capability::Status)) {
        RepoStatus::Unavailable("The provider reports no status".into())
    } else {
        RepoStatus::Loading
    }
}

fn read_small(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 1024 * 1024 {
        return Err(format!("{} is too large to edit here", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    crate::documents::text_as_edited(&bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod index_write_tests {
    use super::IndexWrites;
    use std::path::Path;

    #[test]
    fn writes_are_counted_per_repository_and_cover_nesting() {
        let mut w = IndexWrites::default();
        let a = w.begin(Path::new("/r"));
        let b = w.begin(Path::new("/r"));
        assert!(std::sync::Arc::ptr_eq(&a, &b), "one lock per repository");
        assert!(w.busy(Path::new("/r")));
        assert!(w.busy(Path::new("/r/sub")), "a nested repository waits too");
        assert!(!w.busy(Path::new("/other")));
        w.end(Path::new("/r"));
        assert!(w.busy(Path::new("/r")));
        w.end(Path::new("/r"));
        assert!(!w.busy(Path::new("/r")));
        w.end(Path::new("/r"));
        assert!(!w.busy(Path::new("/r")), "an extra end is harmless");
    }
}
