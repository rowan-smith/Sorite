//! Version control operations for every provider (`sorite.vcs.operations`).
//!
//! The flow is the same for any provider:
//!
//! 1. [`Ide::vcs_operations`] lists what the repository owning a path (or a
//!    folder with none: initialise, clone) offers.
//! 2. [`Ide::vcs_operation_choices`] lists values for an argument, on a
//!    background thread.
//! 3. [`Ide::vcs_plan_operation`] checks the request and keeps the plan the
//!    person reviews: summary, commands, affected objects, impact.
//! 4. [`Ide::vcs_run_operation`] runs a reviewed plan once. It rechecks
//!    that the repository and folder are still the ones reviewed, the
//!    folder's execution permission when repository code may run, that
//!    no unsaved buffer would be overwritten, that the host confirmed a
//!    risky plan (network, destructive, history rewriting), and that the
//!    provider still plans the same thing. It then runs on a thread with
//!    cancellation and progress.
//! 5. When it ends, the registry is discovered again, statuses and change
//!    marks are refreshed and open documents are checked against disk.
//!
//! The core never interprets provider operations; it enforces the impact
//! they declare.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use ide_process::redaction::{LineRedactor, Profile};
use ide_vcs::{
    Cancel, Capability, Choice, Consent, OperationContext, OperationOutcome, OperationPlan,
    OperationRequest, OperationSpec, Repository, Target, VcsError, VcsProvider,
};

use super::super::{Ide, Notice};
use crate::trust::Permission;

/// Plans kept for review; the oldest is dropped.
pub const MAX_PLANS: usize = 16;
/// Finished runs kept for the operations view.
pub const MAX_RUNS: usize = 16;
/// Argument lists kept (and read at once).
pub const MAX_CHOICE_LISTS: usize = 16;

/// Where an operation runs, as consumers name it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OperationTarget {
    pub provider: String,
    /// The repository root, or the folder for initialise and clone.
    pub path: PathBuf,
    /// `false`: a folder no repository of the provider owns.
    pub repository: bool,
}

/// What a target offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationsOffer {
    pub target: OperationTarget,
    pub provider_label: String,
    /// The repository's current revision, for people.
    pub revision: Option<String>,
    pub operations: Vec<OperationSpec>,
}

/// A list of argument values being read or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoicesState {
    Loading,
    Ready(Vec<Choice>),
    Failed(String),
}

/// A reviewed plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanView {
    pub id: u64,
    pub target: OperationTarget,
    pub plan: OperationPlan,
    /// The host must confirm natively before it runs.
    pub needs_confirmation: bool,
    /// The folder lacks execution permission and the plan needs it.
    pub needs_permission: Option<String>,
}

/// Where a run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Running { progress: Option<String> },
    Done(OperationOutcome),
    Failed(String),
    Cancelled,
}

/// One run, for the operations view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunView {
    pub id: u64,
    pub target: OperationTarget,
    pub label: String,
    pub summary: String,
    pub state: RunState,
}

enum Message {
    Choices {
        id: u64,
        result: Result<Vec<Choice>, VcsError>,
    },
    Progress {
        run: u64,
        line: String,
    },
    Finished {
        run: u64,
        result: Result<OperationOutcome, VcsError>,
    },
}

struct StoredPlan {
    view: PlanView,
    request: OperationRequest,
    /// What it was reviewed for: the repository with its branch.
    repo: Option<Repository>,
}

pub(crate) struct OpsState {
    next_id: u64,
    plans: VecDeque<StoredPlan>,
    runs: VecDeque<RunView>,
    choices: VecDeque<(u64, ChoicesState, Cancel)>,
    running: HashMap<u64, (OperationTarget, Cancel)>,
    /// Folders outside the open ones that the person picked to get a new
    /// project in (clone from the welcome page), newest last; only
    /// operations that create a new folder there may run in them.
    chosen: VecDeque<PathBuf>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    /// Bumped whenever a view changed.
    pub(super) version: u64,
}

impl Default for OpsState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            next_id: 0,
            plans: VecDeque::new(),
            runs: VecDeque::new(),
            choices: VecDeque::new(),
            running: HashMap::new(),
            chosen: VecDeque::new(),
            tx,
            rx,
            version: 0,
        }
    }
}

impl OpsState {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Operations still running (tests, shutdown).
    pub(crate) fn running(&self) -> usize {
        self.running.len()
    }

    /// The targets of running operations, with their cancels.
    pub(crate) fn running_targets(&self) -> Vec<(OperationTarget, Cancel)> {
        self.running.values().cloned().collect()
    }

    /// Running operations as (run id, target provider, label).
    pub(crate) fn running_runs(&self) -> Vec<(u64, String, String)> {
        self.runs
            .iter()
            .filter(|r| self.running.contains_key(&r.id))
            .map(|r| (r.id, r.target.provider.clone(), r.label.clone()))
            .collect()
    }

    pub(crate) fn cancel_all(&mut self) {
        for (_, c) in self.running.values() {
            c.cancel();
        }
        for (_, _, c) in &self.choices {
            c.cancel();
        }
    }
}

/// Errors carry Git's own messages, which may quote a remote URL with its
/// credentials (`https://user:token@host`): masked like progress lines.
fn error_text(e: &VcsError) -> String {
    ide_process::redact(&e.to_string())
}

impl Ide {
    /// Add a working folder of the repository owning `path` (one its
    /// provider names, such as a Git worktree) as a workspace folder. Any
    /// other folder is refused, so a page can never open arbitrary paths.
    pub fn vcs_open_related_folder(&mut self, path: &Path, folder: &Path) -> Result<(), String> {
        let repo = self
            .vcs
            .registry
            .owner(path)
            .cloned()
            .ok_or("no repository owns this folder")?;
        let provider = self
            .vcs
            .registry
            .provider(&repo.provider)
            .cloned()
            .ok_or("its provider is not enabled")?;
        let canon =
            |p: &Path| crate::workspace::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let wanted = canon(folder);
        if !provider
            .related_folders(&repo)
            .iter()
            .any(|f| canon(f) == wanted)
        {
            return Err(format!(
                "{} is not a working folder of this repository",
                folder.display()
            ));
        }
        if self.roots.iter().any(|r| canon(r.root()) == wanted) {
            return Err(format!("{} is already open", wanted.display()));
        }
        self.add_roots(vec![wanted]).map_err(|e| e.to_string())
    }

    /// Resolve a target to the provider and, for a repository, the
    /// registry's current record.
    fn vcs_resolve_target(
        &self,
        target: &OperationTarget,
    ) -> Result<(Arc<dyn VcsProvider>, Option<Repository>), String> {
        if !self.vcs_chosen_target(target)
            && self.owner_root(&target.path).is_none()
            && !self
                .roots
                .iter()
                .any(|r| r.root().starts_with(&target.path))
        {
            return Err(format!(
                "{} is not in an open folder",
                target.path.display()
            ));
        }
        let provider = self
            .vcs
            .registry
            .provider(&target.provider)
            .cloned()
            .ok_or_else(|| format!("no provider `{}`", target.provider))?;
        if !provider.offer().has(Capability::Operations) {
            return Err(format!("{} offers no operations", provider.label()));
        }
        if target.repository {
            let repo = self
                .vcs
                .registry
                .repository(&target.provider, &target.path)
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "{} is no longer a {} repository",
                        target.path.display(),
                        provider.label()
                    )
                })?;
            Ok((provider, Some(repo)))
        } else {
            if !target.path.is_dir() {
                return Err(format!("{} is not a folder", target.path.display()));
            }
            if self
                .vcs
                .registry
                .owner(&target.path)
                .is_some_and(|r| r.provider == target.provider && r.root == target.path)
            {
                return Err(format!("{} is already a repository", target.path.display()));
            }
            Ok((provider, None))
        }
    }

    /// Operations that get a new project into `parent`, a folder the
    /// person picked that need not be open (clone from the welcome page):
    /// each provider's folder operations that name a new folder
    /// ([`ParamKind::Folder`]). Only those may then be planned for
    /// `parent`, and only when the plan creates a new folder directly in
    /// it. Turns version control on.
    pub fn vcs_new_project_offers(
        &mut self,
        parent: &Path,
    ) -> Result<Vec<OperationsOffer>, String> {
        if !parent.is_absolute() {
            return Err("choose a folder to put the project in".into());
        }
        let parent = crate::workspace::canonicalize(parent)
            .map_err(|e| format!("{}: {e}", parent.display()))?;
        if !parent.is_dir() {
            return Err(format!("{} is not a folder", parent.display()));
        }
        self.vcs_activate();
        let mut offers = Vec::new();
        for provider in self.vcs.registry.providers() {
            if !provider.offer().has(Capability::Operations) {
                continue;
            }
            let operations: Vec<_> = provider
                .operations(Target::Folder(&parent))
                .into_iter()
                .filter(creates_a_folder)
                .collect();
            if operations.is_empty() {
                continue;
            }
            offers.push(OperationsOffer {
                target: OperationTarget {
                    provider: provider.id().to_owned(),
                    path: parent.clone(),
                    repository: false,
                },
                provider_label: provider.label().to_owned(),
                revision: None,
                operations,
            });
        }
        let chosen = &mut self.vcs.ops.chosen;
        chosen.retain(|p| p != &parent);
        if chosen.len() >= MAX_CHOSEN {
            chosen.pop_front();
        }
        chosen.push_back(parent);
        Ok(offers)
    }

    /// Whether `target` is a picked folder for a new project, outside the
    /// open folders.
    fn vcs_chosen_target(&self, target: &OperationTarget) -> bool {
        !target.repository
            && self.owner_root(&target.path).is_none()
            && self.vcs.ops.chosen.contains(&target.path)
    }

    /// Operations for `path`: those of the repository that owns it, and
    /// for a folder that is not a repository root, each provider's folder
    /// operations (initialise, clone). Turns version control on.
    pub fn vcs_operations(&mut self, path: &Path) -> Vec<OperationsOffer> {
        self.vcs_activate();
        if self.owner_root(path).is_none() {
            return Vec::new();
        }
        let mut offers = Vec::new();
        let owner = self.vcs.registry.owner(path).cloned();
        if let Some(repo) = &owner
            && let Some(provider) = self.vcs.registry.provider(&repo.provider)
            && provider.offer().has(Capability::Operations)
        {
            offers.push(OperationsOffer {
                target: OperationTarget {
                    provider: repo.provider.clone(),
                    path: repo.root.clone(),
                    repository: true,
                },
                provider_label: provider.label().to_owned(),
                revision: repo.revision.clone(),
                operations: provider.operations(Target::Repository(repo)),
            });
        }
        if path.is_dir() && owner.as_ref().is_none_or(|r| r.root != path) {
            for provider in self.vcs.registry.providers() {
                if !provider.offer().has(Capability::Operations) {
                    continue;
                }
                let operations = provider.operations(Target::Folder(path));
                if operations.is_empty() {
                    continue;
                }
                offers.push(OperationsOffer {
                    target: OperationTarget {
                        provider: provider.id().to_owned(),
                        path: path.to_path_buf(),
                        repository: false,
                    },
                    provider_label: provider.label().to_owned(),
                    revision: None,
                    operations,
                });
            }
        }
        offers
    }

    /// Start reading the values of an argument source; read them with
    /// [`Ide::vcs_choices`].
    pub fn vcs_operation_choices(
        &mut self,
        target: &OperationTarget,
        source: &str,
        request: OperationRequest,
    ) -> Result<u64, String> {
        request.check_bounds().map_err(|e| error_text(&e))?;
        let (provider, repo) = self.vcs_resolve_target(target)?;
        let repo = repo.ok_or("argument values need a repository")?;
        let id = self.vcs.ops.id();
        let cancel = Cancel::new();
        if self.vcs.ops.choices.len() >= MAX_CHOICE_LISTS
            && let Some((_, _, c)) = self.vcs.ops.choices.pop_front()
        {
            c.cancel();
        }
        self.vcs
            .ops
            .choices
            .push_back((id, ChoicesState::Loading, cancel.clone()));
        let ctx = self.vcs.context(self.vcs_workspace_of(&repo.root), cancel);
        let tx = self.vcs.ops.tx.clone();
        let waker = self.vcs.waker.clone();
        let source = source.to_owned();
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsRead, move || {
                let result = provider.choices(&repo, &source, &request, &ctx);
                let _ = tx.send(Message::Choices { id, result });
                waker();
            })
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn vcs_choices(&self, id: u64) -> Option<&ChoicesState> {
        self.vcs
            .ops
            .choices
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, s, _)| s)
    }

    fn vcs_execution_allowed(&self, path: &Path) -> Result<(), String> {
        self.authorize_in(Permission::WorkspaceExecution, path)
            .map(|_| ())
    }

    /// Check a request and keep its plan for review.
    pub fn vcs_plan_operation(
        &mut self,
        target: &OperationTarget,
        request: OperationRequest,
    ) -> Result<PlanView, String> {
        let (provider, repo) = self.vcs_resolve_target(target)?;
        let plan = match &repo {
            Some(r) => provider.plan_operation(Target::Repository(r), &request),
            None => provider.plan_operation(Target::Folder(&target.path), &request),
        }
        .map_err(|e| error_text(&e))?;
        if self.vcs_chosen_target(target) {
            let creates_here = provider
                .operations(Target::Folder(&target.path))
                .iter()
                .any(|s| s.id == request.operation && creates_a_folder(s))
                && plan.creates.as_deref().and_then(Path::parent) == Some(target.path.as_path())
                && plan
                    .creates
                    .as_deref()
                    .is_some_and(|c| std::fs::symlink_metadata(c).is_err());
            if !creates_here {
                return Err(format!(
                    "outside the open folders, only a new project can be made in {}",
                    target.path.display()
                ));
            }
        }
        if repo.as_ref().is_some_and(|r| r.read_only) && !plan.impact.read_only {
            return Err(format!(
                "{} is read-only here; only inspections are allowed",
                target.path.display()
            ));
        }
        // A new project made in a picked folder has no repository yet, so
        // none of its code can run: what may run is the person's own Git
        // configuration (credential helpers, SSH), which the plan lists and
        // the person reviews. Inside the open folders, the folder's
        // execution permission decides.
        let needs_permission = (plan.impact.runs_repository_code
            && !self.vcs_chosen_target(target))
        .then(|| self.vcs_execution_allowed(&target.path).err())
        .flatten();
        let id = self.vcs.ops.id();
        let view = PlanView {
            id,
            target: target.clone(),
            needs_confirmation: plan.impact.needs_confirmation(),
            needs_permission,
            plan,
        };
        if self.vcs.ops.plans.len() >= MAX_PLANS {
            self.vcs.ops.plans.pop_front();
        }
        self.vcs.ops.plans.push_back(StoredPlan {
            view: view.clone(),
            request,
            repo,
        });
        Ok(view)
    }

    /// What the host shows in its native confirmation, when the plan
    /// needs one.
    pub fn vcs_operation_approval(&self, plan: u64) -> Result<Option<(String, String)>, String> {
        let stored = self
            .vcs
            .ops
            .plans
            .iter()
            .find(|p| p.view.id == plan)
            .ok_or("review the operation again")?;
        let view = &stored.view;
        if !view.needs_confirmation {
            return Ok(None);
        }
        let mut message = view.plan.summary.clone();
        let impact = view.plan.impact;
        let mut what = Vec::new();
        if impact.network {
            what.push("contacts a remote");
        }
        if impact.destructive {
            what.push("deletes something that cannot be recovered from the repository alone");
        }
        if impact.rewrites_history {
            what.push("rewrites commits");
        }
        message.push_str(&format!("\n\nThis {}.", what.join(", ")));
        for w in &view.plan.warnings {
            message.push_str(&format!("\n{w}"));
        }
        message.push_str(&format!("\n\n{}", view.plan.commands.join("\n")));
        Ok(Some((view.plan.label.clone(), message)))
    }

    /// Run a reviewed plan (once) for the user. `confirmed`: the host
    /// confirmed it natively; only hosts set it, never page code. A host
    /// that keeps the confirmation itself uses
    /// [`Ide::vcs_run_operation_as`].
    pub fn vcs_run_operation(&mut self, plan: u64, confirmed: bool) -> Result<u64, String> {
        let cx = crate::access::user();
        let confirmation = confirmed.then(|| {
            let path = self.vcs_plan_path(plan);
            self.confirm_for_user(&cx, &Self::vcs_operation_key(plan), path.as_deref())
        });
        self.vcs_run_operation_as(&cx, plan, confirmation)
    }

    /// The operation a confirmation of plan `plan` names.
    pub fn vcs_operation_key(plan: u64) -> String {
        format!("vcs.operation:{plan}")
    }

    /// The folder plan `plan` works in (where its confirmation applies).
    pub fn vcs_plan_path(&self, plan: u64) -> Option<std::path::PathBuf> {
        self.vcs
            .ops
            .plans
            .iter()
            .find(|p| p.view.id == plan)
            .map(|p| p.view.target.path.clone())
    }

    /// Run a reviewed plan (once) for `cx`. A plan that needs confirmation
    /// runs only with the user's confirmation of exactly this plan
    /// ([`Ide::confirm_for_user`] with [`Ide::vcs_operation_key`]).
    pub fn vcs_run_operation_as(
        &mut self,
        cx: &crate::access::CallContext,
        plan: u64,
        confirmation: Option<crate::access::Confirmation>,
    ) -> Result<u64, String> {
        let index = self
            .vcs
            .ops
            .plans
            .iter()
            .position(|p| p.view.id == plan)
            .ok_or("review the operation again")?;
        let stored = self.vcs.ops.plans.remove(index).expect("found");
        let view = stored.view;
        // Only what the person saw counts: finding the same repository
        // again, as every refresh does, changes nothing.
        if self.vcs_resolve_target(&view.target)?.1 != stored.repo {
            return Err("the repository changed since this was reviewed; review it again".into());
        }
        if view.needs_confirmation && confirmation.is_none() {
            return Err(format!("{} needs confirmation", view.plan.label));
        }
        {
            use crate::access::{AccessClass, Privilege, Request, reason};
            let class = if view.plan.impact.read_only {
                AccessClass::Command
            } else {
                AccessClass::Privileged(Privilege::UnreviewedWrite)
            };
            // A picked folder for a new project is outside the open
            // folders: no folder decides, and only the caller rules (the
            // person; never an agent or extension for a write) apply.
            let request = if self.vcs_chosen_target(&view.target) {
                Request::new(class)
            } else {
                Request::new(class).at(&view.target.path)
            };
            let decided = if view.needs_confirmation {
                self.check_confirmed(cx, request, &Self::vcs_operation_key(plan), confirmation)
            } else {
                self.check(cx, request)
            };
            decided.map_err(|e| reason(&e))?;
        }
        let (provider, repo) = self.vcs_resolve_target(&view.target)?;
        let impact = view.plan.impact;
        if repo.as_ref().is_some_and(|r| r.read_only) && !impact.read_only {
            return Err("the repository is read-only here".into());
        }
        let consent = Consent {
            repository_code: impact.runs_repository_code
                && (self.vcs_chosen_target(&view.target)
                    || self.vcs_execution_allowed(&view.target.path).is_ok()),
        };
        if impact.runs_repository_code && !consent.repository_code {
            return Err(self
                .vcs_execution_allowed(&view.target.path)
                .err()
                .unwrap_or_default());
        }
        if impact.changes_working_tree {
            let root = &view.target.path;
            let dirty: Vec<String> = self
                .documents
                .values()
                .filter(|d| !d.untitled && d.is_dirty() && d.path.starts_with(root))
                .map(|d| {
                    d.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            if !dirty.is_empty() {
                return Err(format!(
                    "Save or close {} first: {} changes files on disk",
                    dirty.join(", "),
                    view.plan.label
                ));
            }
        }
        if self.vcs_operation_running_in(&view.target.path) {
            return Err("another operation is running in this repository".into());
        }
        if self.vcs.writes.busy(&view.target.path) {
            return Err("Sorite is still writing to this repository's index; try again".into());
        }
        // The provider must still plan exactly what was reviewed.
        let again = match &repo {
            Some(r) => provider.plan_operation(Target::Repository(r), &stored.request),
            None => provider.plan_operation(Target::Folder(&view.target.path), &stored.request),
        }
        .map_err(|e| error_text(&e))?;
        if again != view.plan {
            return Err("the repository changed since this was reviewed; review it again".into());
        }
        let run = self.vcs.ops.id();
        let cancel = Cancel::new();
        let status = self
            .vcs
            .context(self.vcs_workspace_of(&view.target.path), cancel.clone());
        let tx = self.vcs.ops.tx.clone();
        let waker = self.vcs.waker.clone();
        let progress_tx = tx.clone();
        let progress_waker = waker.clone();
        let redactor = Mutex::new(LineRedactor::new(Profile::Log));
        let ctx = OperationContext {
            status,
            consent,
            progress: Arc::new(move |line: &str| {
                let Some(line) = redactor
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .line(line)
                else {
                    return;
                };
                let _ = progress_tx.send(Message::Progress { run, line });
                progress_waker();
            }),
        };
        let request = stored.request;
        let target = view.target.clone();
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsWrite, move || {
                let result = match &repo {
                    Some(r) => provider.run_operation(Target::Repository(r), &request, &ctx),
                    None => provider.run_operation(Target::Folder(&target.path), &request, &ctx),
                };
                let _ = tx.send(Message::Finished { run, result });
                waker();
            })
            .map_err(|e| e.to_string())?;
        self.vcs
            .ops
            .running
            .insert(run, (view.target.clone(), cancel));
        if self.vcs.ops.runs.len() >= MAX_RUNS
            && let Some(pos) = self
                .vcs
                .ops
                .runs
                .iter()
                .position(|r| !matches!(r.state, RunState::Running { .. }))
        {
            self.vcs.ops.runs.remove(pos);
        }
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("vcs"),
            view.plan.label.clone(),
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.awaited = true;
        self.vcs.ops.runs.push_back(RunView {
            id: run,
            target: view.target,
            label: view.plan.label,
            summary: view.plan.summary,
            state: RunState::Running { progress: None },
        });
        self.notify_operation(spec, Some(crate::notifications::Operation::Vcs(run)));
        self.vcs.ops.version += 1;
        self.vcs.version += 1;
        self.mark(crate::invalidations::Invalidation::Vcs);
        Ok(run)
    }

    /// Whether an operation runs in `root` or a repository nested in or
    /// around it.
    pub(crate) fn vcs_operation_running_in(&self, root: &Path) -> bool {
        self.vcs
            .ops
            .running
            .values()
            .any(|(t, _)| t.path == root || t.path.starts_with(root) || root.starts_with(&t.path))
    }

    /// Stop a running operation (the provider's process is killed; Git
    /// leaves the repository as an interrupted operation would).
    pub fn vcs_cancel_operation(&mut self, run: u64) -> bool {
        match self.vcs.ops.running.get(&run) {
            Some((_, cancel)) => {
                cancel.cancel();
                true
            }
            None => false,
        }
    }

    pub fn vcs_operation_runs(&self) -> Vec<RunView> {
        self.vcs.ops.runs.iter().cloned().collect()
    }

    pub fn vcs_operation_run(&self, run: u64) -> Option<&RunView> {
        self.vcs.ops.runs.iter().find(|r| r.id == run)
    }

    /// Operations still running.
    pub fn vcs_operations_running(&self) -> usize {
        self.vcs.ops.running()
    }

    /// Bumped whenever runs or argument lists changed.
    pub fn vcs_operations_version(&self) -> u64 {
        self.vcs.ops.version
    }

    /// From [`Ide::vcs_tick`].
    pub(super) fn vcs_ops_tick(&mut self) -> bool {
        let mut changed = false;
        let mut finished = false;
        while let Ok(message) = self.vcs.ops.rx.try_recv() {
            changed = true;
            match message {
                Message::Choices { id, result } => {
                    if let Some(entry) = self.vcs.ops.choices.iter_mut().find(|(i, _, _)| *i == id)
                    {
                        entry.1 = match result {
                            Ok(list) => ChoicesState::Ready(list),
                            Err(e) => ChoicesState::Failed(error_text(&e)),
                        };
                    }
                }
                Message::Progress { run, line } => {
                    if let Some(r) = self.vcs.ops.runs.iter_mut().find(|r| r.id == run)
                        && let RunState::Running { progress } = &mut r.state
                    {
                        *progress = Some(line);
                    }
                }
                Message::Finished { run, result } => {
                    let Some((target, _)) = self.vcs.ops.running.remove(&run) else {
                        continue;
                    };
                    finished = true;
                    let label = self
                        .vcs
                        .ops
                        .runs
                        .iter()
                        .find(|r| r.id == run)
                        .map(|r| r.label.clone())
                        .unwrap_or_default();
                    let state = match result {
                        Ok(mut outcome) => {
                            outcome.message = ide_process::redact(&outcome.message);
                            if !outcome.conflicts.is_empty() {
                                self.notices.push(Notice::Error(outcome.message.clone()));
                            } else if !outcome.message.is_empty() {
                                self.notices.push(Notice::Info(outcome.message.clone()));
                            }
                            RunState::Done(outcome)
                        }
                        Err(VcsError::Cancelled) => {
                            self.notices
                                .push(Notice::Info(format!("{label}: cancelled")));
                            RunState::Cancelled
                        }
                        Err(e) => {
                            self.notices.push(Notice::Error(error_text(&e)));
                            RunState::Failed(error_text(&e))
                        }
                    };
                    if let Some(r) = self.vcs.ops.runs.iter_mut().find(|r| r.id == run) {
                        r.state = state;
                    }
                    self.vcs_after_operation(&target);
                }
            }
        }
        if changed {
            self.vcs.ops.version += 1;
        }
        changed || finished
    }

    /// Refresh everything an operation may have changed.
    fn vcs_after_operation(&mut self, target: &OperationTarget) {
        // Branch names, new repositories (initialise, clone) and
        // interrupted states come from files: discover again; statuses and
        // change marks follow.
        self.vcs_discover();
        let key = (target.provider.clone(), target.path.clone());
        self.vcs.diffs.bump_epoch(&key);
        self.vcs_reread_all_comparisons();
        // Open documents under the repository are checked against disk
        // (they were saved before the operation started, so they reload).
        let docs: std::collections::HashSet<crate::documents::DocumentId> = self
            .documents
            .values()
            .filter(|d| !d.untitled && d.path.starts_with(&target.path))
            .map(|d| d.id)
            .collect();
        if !docs.is_empty() {
            self.check_documents_async(&docs);
        }
        self.refresh_file_list();
        let folders: Vec<_> = self
            .roots
            .iter()
            .flat_map(|r| {
                r.tree
                    .loaded_folders()
                    .filter(|(_, n)| {
                        n.path.starts_with(&target.path) || target.path.starts_with(&n.path)
                    })
                    .map(|(id, _)| (r.id(), id))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (root, node) in folders {
            self.refresh_folder(root, node);
        }
    }
}

/// Folders picked for a new project that are remembered.
const MAX_CHOSEN: usize = 8;

/// An operation that names a new folder to make (clone).
fn creates_a_folder(spec: &OperationSpec) -> bool {
    spec.params
        .iter()
        .any(|p| matches!(p.kind, ide_vcs::ParamKind::Folder))
}
