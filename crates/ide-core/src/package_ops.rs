//! Package operations (Phase 3 029, proposed ADR 0086).
//!
//! Search, version lists, outdated packages, audits, adds, updates,
//! removals and restores, through each ecosystem's own package manager.
//! The language provider plans ([`LanguageProvider::plan_package`]); this
//! module decides and runs:
//!
//! - **Plan first.** [`Ide::plan_package_operation`] asks the provider and
//!   keeps the plan for review: its commands, the files it edits itself,
//!   whether it reaches the network, and what project or package code it
//!   may run. Nothing runs.
//! - **Consent and trust.** [`Ide::run_package_operation`] runs a reviewed
//!   plan only in a trusted folder, and only with the person's consent to
//!   the network and to the code it may run, when the plan says it needs
//!   them.
//! - **Changes are previewed, never made directly.** An add, update or
//!   remove runs on a bounded copy of the project; the difference in its
//!   files becomes an [`EditProposal`] the person reviews and applies like
//!   any other change (it then opens as unsaved edits). Restores run in
//!   place: they change installed packages, not files.
//! - **Queries** (search, versions, outdated, audit) run in the project and
//!   their output is read by the provider. An audit that could not run
//!   fails with the reason; it never reads as "no advisories".
//! - Output is redacted and bounded, kept with the run, and not shared with
//!   AI features.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ide_languages::dependencies::{DependencyGraph, DependencySource, Facts, FileRole, Origin};
use ide_languages::packages::{
    AuditReport, OutdatedPackage, PackageAnswer, PackageOutput, PackagePlan, PackageRequest,
    Preview,
};
use ide_languages::provider::{CancelToken, LanguageProvider, ProjectDescriptor};

use crate::session::Ide;
use crate::tool_runs::{ToolError, ToolRun, run_tool};
use crate::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};

/// How long one command of an operation may run.
pub const OPERATION_TIME: Duration = Duration::from_secs(600);
/// Output read from one command.
pub const MAX_OPERATION_OUTPUT: usize = 16 * 1024 * 1024;
/// Output lines kept with a run.
pub const MAX_OUTPUT_LINES: usize = 200;
/// Runs kept (finished ones are dropped oldest first).
pub const MAX_RUNS: usize = 8;
/// Plans waiting for review.
pub const MAX_PLANS: usize = 16;
/// Files and bytes copied to preview a change.
pub const MAX_COPY_FILES: usize = 20_000;
pub const MAX_COPY_BYTES: u64 = 512 * 1024 * 1024;
/// Largest file compared after a change.
const MAX_COMPARED: u64 = 32 * 1024 * 1024;
/// Folders never copied: build output, installed packages, version control.
const SKIPPED: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "build",
    "obj",
    "bin",
    ".gradle",
    "dist",
    "out",
    "vcpkg_installed",
    ".pnpm-store",
    ".yarn/cache",
];

/// A plan waiting for the person, as [`Ide::plan_package_operation`]
/// returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackagePlanView {
    pub id: u64,
    pub project: String,
    pub request: PackageRequest,
    pub label: String,
    /// The commands, as text.
    pub commands: Vec<String>,
    /// Files the provider edits itself (relative to the project root).
    pub edits: Vec<String>,
    pub network: bool,
    pub hooks: Option<String>,
    pub preview: Preview,
    pub requires: String,
    pub notes: Vec<String>,
}

/// Shown with every change plan (ADR 0086): what the preview copy does
/// and does not protect.
pub const COPY_IS_NOT_A_SANDBOX: &str = "The change runs in a temporary copy of the project, so the project's files stay as they are until you apply it. The copy isolates the change; it is not a sandbox: the package manager and any scripts it runs can still reach files, the network and credentials outside the copy.";

const MADE_IN_A_COPY: &str = "The package manager made this change in a temporary copy of the project; nothing in the project has changed yet. The copy isolated the change, but it was not a sandbox.";

/// What the person allowed for one run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PackageConsent {
    /// The commands may reach registries.
    pub network: bool,
    /// The commands may run project or package code (lifecycle scripts,
    /// build scripts, recipes).
    pub code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageRunState {
    Running,
    /// A query's answer.
    Answered(PackageAnswer),
    /// A change to review: apply it with [`Ide::apply_reviewed`] (or with
    /// its file operations, [`Ide::apply_reviewed_with_resources`]).
    Proposed(Box<EditProposal>),
    /// The change left every file as it was.
    Unchanged,
    /// A restore finished.
    Done,
    /// The operation is not available here: its tool, plugin or
    /// credentials are not set up, or a prerequisite is missing.
    Unavailable(String),
    /// It ran and broke.
    Failed(String),
    Cancelled,
}

/// The four outcomes of an audit, kept distinct: an audit that did not
/// check everything is never reported as clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditStatus {
    /// Every package was checked ([`AuditReport::is_complete`]).
    Successful,
    /// The source answered, but some packages were not checked.
    Incomplete,
    Unavailable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRun {
    pub id: u64,
    pub project: String,
    pub label: String,
    pub request: PackageRequest,
    pub state: PackageRunState,
    /// Redacted, last [`MAX_OUTPUT_LINES`].
    pub output: Vec<String>,
    pub notes: Vec<String>,
    /// The commands that ran, redacted: with an audit report's source,
    /// where its answer came from.
    pub commands: Vec<String>,
    /// For a proposed change: what it does to the dependencies.
    pub summary: Option<ChangeSummary>,
}

/// A project's newest unused-dependency report (P4-017). Every finding is
/// heuristic; removing one is a package operation the person plans,
/// reviews and applies ([`PackageRequest::Remove`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnusedDependencies {
    pub project: String,
    /// The run that answered.
    pub run: u64,
    pub report: ide_languages::packages::UnusedReport,
}

/// Most dependency changes a summary lists.
pub const MAX_SUMMARY: usize = 500;

/// One package a change adds, removes or moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyChange {
    pub name: String,
    /// The resolved or pinned version, else the requirement as written;
    /// `None`: not there.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Required by one of the project's own packages; otherwise
    /// transitive.
    pub direct: bool,
}

/// What a previewed change does to the project's dependencies, read from
/// the dependency files before and after (the provider's own reader, as
/// for the Dependencies view).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeSummary {
    /// What the "after" graph knows: versions and transitive packages
    /// only with a lockfile.
    pub facts: Option<Facts>,
    pub changes: Vec<DependencyChange>,
    /// Manifests and lockfiles the change touches, relative to the root.
    pub files: Vec<String>,
    pub notes: Vec<String>,
    /// More than [`MAX_SUMMARY`] changes; the rest are not listed.
    pub truncated: bool,
}

impl PackageRun {
    /// For a finished audit, which of the four outcomes it had; `None`
    /// for other requests and for runs not finished or cancelled.
    pub fn audit_status(&self) -> Option<AuditStatus> {
        if self.request != PackageRequest::Audit {
            return None;
        }
        match &self.state {
            PackageRunState::Answered(PackageAnswer::Audit(r)) if r.is_complete() => {
                Some(AuditStatus::Successful)
            }
            PackageRunState::Answered(PackageAnswer::Audit(_)) => Some(AuditStatus::Incomplete),
            PackageRunState::Unavailable(_) => Some(AuditStatus::Unavailable),
            PackageRunState::Answered(_) | PackageRunState::Failed(_) => Some(AuditStatus::Failed),
            _ => None,
        }
    }
}

struct StoredPlan {
    view: PackagePlanView,
    plan: PackagePlan,
    descriptor: ProjectDescriptor,
    provider: Arc<dyn LanguageProvider>,
    folder: tempfile::TempDir,
}

struct RunEntry {
    run: PackageRun,
    rx: Option<Receiver<Outcome>>,
    cancel: CancelToken,
    _folder: Option<tempfile::TempDir>,
}

/// A file a change touches, read on the worker.
pub(crate) struct Changed {
    pub(crate) path: PathBuf,
    /// The original text and its version on disk; `None` for a new file.
    before: Option<(String, crate::fsio::Fingerprint)>,
    /// `None`: the change deletes it.
    after: Option<String>,
}

enum Result_ {
    Answer(PackageAnswer),
    Changes(Vec<Changed>, ChangeSummary),
    Done,
    Unavailable(String),
}

struct Outcome {
    result: Result<Result_, String>,
    output: Vec<String>,
}

/// Package operations: state of the dependencies subsystem.
#[derive(Default)]
pub(crate) struct PackageOps {
    plans: VecDeque<StoredPlan>,
    runs: VecDeque<RunEntry>,
    next: u64,
    /// The last answers by project, longer than their runs.
    answers: std::collections::BTreeMap<String, Answers>,
}

/// Seconds since the Unix epoch.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(i64::MAX))
}

/// What the package manager last said of a project's packages, and when
/// (seconds since the Unix epoch). Kept until Sorite ends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    pub outdated: Option<(i64, Arc<Vec<OutdatedPackage>>)>,
    pub audit: Option<(i64, Arc<AuditReport>)>,
}

impl std::fmt::Debug for PackageOps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageOps")
            .field("plans", &self.plans.len())
            .field("runs", &self.runs.len())
            .finish()
    }
}

impl PackageOps {
    /// `project` has another toolchain: previewed plans name the old one.
    pub(crate) fn toolchain_changed(&mut self, project: &str) {
        self.plans.retain(|p| p.view.project != project);
    }

    /// The most recent audit of `project` that has an outcome.
    pub(crate) fn latest_audit(&self, project: &str) -> Option<PackageRun> {
        self.runs
            .iter()
            .rev()
            .map(|r| &r.run)
            .find(|r| r.project == project && r.audit_status().is_some())
            .cloned()
    }

    /// The newest answered unused-dependency check of each project, newest
    /// first (P4-017).
    pub(crate) fn unused_reports(&self) -> Vec<UnusedDependencies> {
        let mut out: Vec<UnusedDependencies> = Vec::new();
        for r in self.runs.iter().rev().map(|r| &r.run) {
            if let PackageRunState::Answered(PackageAnswer::Unused(report)) = &r.state
                && !out.iter().any(|o| o.project == r.project)
            {
                out.push(UnusedDependencies {
                    project: r.project.clone(),
                    run: r.id,
                    report: report.clone(),
                });
            }
        }
        out
    }

    /// The last answers about `project`.
    pub(crate) fn answers(&self, project: &str) -> Option<&Answers> {
        self.answers.get(project)
    }

    /// Forget the answers about projects that are gone.
    pub(crate) fn keep_projects(&mut self, kept: impl Fn(&str) -> bool) {
        self.answers.retain(|project, _| kept(project));
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Take finished runs' results. Returns whether anything changed.
    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.runs {
            let Some(rx) = &entry.rx else { continue };
            let outcome = match rx.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Outcome {
                    result: Err("the worker stopped".into()),
                    output: Vec::new(),
                },
            };
            entry.rx = None;
            entry._folder = None;
            entry.run.output = outcome.output;
            entry.run.state = if entry.cancel.is_cancelled() {
                PackageRunState::Cancelled
            } else {
                match outcome.result {
                    Ok(Result_::Answer(answer)) => {
                        let answer = answer.bounded();
                        let of = self.answers.entry(entry.run.project.clone()).or_default();
                        match &answer {
                            PackageAnswer::Outdated(list) => {
                                of.outdated = Some((unix_now(), Arc::new(list.clone())));
                            }
                            PackageAnswer::Audit(report) => {
                                of.audit = Some((unix_now(), Arc::new(report.clone())));
                            }
                            _ => {}
                        }
                        PackageRunState::Answered(answer)
                    }
                    Ok(Result_::Done) => PackageRunState::Done,
                    Ok(Result_::Unavailable(why)) => PackageRunState::Unavailable(why),
                    Ok(Result_::Changes(changes, _)) if changes.is_empty() => {
                        PackageRunState::Unchanged
                    }
                    Ok(Result_::Changes(changes, summary)) => {
                        let mut evidence = entry.run.notes.clone();
                        evidence.extend(summary_lines(&summary));
                        entry.run.summary = Some(summary);
                        PackageRunState::Proposed(Box::new(proposal(
                            &entry.run.label,
                            MADE_IN_A_COPY,
                            &evidence,
                            changes,
                        )))
                    }
                    Err(why) if why == "cancelled" => PackageRunState::Cancelled,
                    Err(why) => PackageRunState::Failed(why),
                }
            };
            changed = true;
        }
        changed
    }

    /// Stop every run (trust taken away, shutdown). Returns whether any
    /// was running.
    pub(crate) fn cancel_all(&mut self, mut stop: impl FnMut(&str) -> bool) -> bool {
        let mut any = false;
        for entry in &self.runs {
            if entry.rx.is_some() && stop(&entry.run.project) {
                entry.cancel.cancel();
                any = true;
            }
        }
        any
    }
}

/// The reviewed change: each file replaced whole, against the text and
/// version the preview read; new files created, with the folders they need;
/// deleted files as file
/// operations.
pub(crate) fn proposal(
    label: &str,
    explanation: &str,
    notes: &[String],
    changes: Vec<Changed>,
) -> EditProposal {
    let mut files = Vec::new();
    let mut resources = Vec::new();
    for c in changes {
        match (c.before, c.after) {
            (Some((before, version)), Some(after)) => files.push(FileChange {
                target: ChangeTarget::File {
                    path: c.path,
                    version: Some(version),
                },
                edits: vec![TextChange::chars(0..before.chars().count(), after).expecting(before)],
            }),
            (None, Some(after)) => {
                let missing: Vec<&Path> = (c.path.ancestors().skip(1))
                    .take_while(|folder| !folder.exists())
                    .collect();
                for folder in missing.into_iter().rev() {
                    let make = crate::resources::ResourceOp::CreateFolder {
                        path: folder.to_path_buf(),
                    };
                    if !resources.contains(&make) {
                        resources.push(make);
                    }
                }
                files.push(FileChange {
                    target: ChangeTarget::NewFile { path: c.path },
                    edits: vec![TextChange::chars(0..0, after)],
                })
            }
            (Some(_), None) => resources.push(crate::resources::ResourceOp::Delete {
                path: c.path,
                discard_unsaved: false,
            }),
            (None, None) => {}
        }
    }
    EditProposal {
        kind: Default::default(),
        title: label.to_owned(),
        source: ProposalSource::User,
        explanation: explanation.to_owned(),
        evidence: notes.to_vec(),
        changes: files,
        resources,
    }
}

impl Ide {
    /// What `request` would do in `project`: the provider's plan, kept for
    /// review. Runs nothing.
    pub fn plan_package_operation(
        &mut self,
        project: &str,
        request: PackageRequest,
    ) -> Result<PackagePlanView, String> {
        let (descriptor, provider) = self.dependency_provider(project)?;
        let folder =
            crate::tool_runs::private_folder(&self.config_paths().cache_base(), "sorite-packages-")
                .map_err(|e| format!("could not make a temporary folder: {e}"))?;
        let texts = crate::dependencies::project_sources(
            &descriptor,
            provider.as_ref(),
            &self.snapshot_limits,
        );
        let sources: Vec<DependencySource<'_>> = texts
            .iter()
            .map(|(f, t)| DependencySource {
                path: &f.path,
                role: f.role,
                text: t,
            })
            .collect();
        let plan = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.plan_package(&descriptor, &request, &sources, folder.path())
        }))
        .map_err(|_| "the dependencies provider panicked".to_string())?
        .map_err(|e| {
            // A refused audit is unavailable, said so.
            if request == PackageRequest::Audit {
                format!("the audit is unavailable: {e}")
            } else {
                e.to_string()
            }
        })?;
        plan.check()?;
        if request.changes_project() && plan.preview != Preview::Files {
            return Err("the provider cannot preview this change, so it is not offered".into());
        }
        // Said with every change: the copy is not a security boundary.
        let mut notes = plan.notes.clone();
        if request.changes_project() {
            notes.push(COPY_IS_NOT_A_SANDBOX.into());
        }
        let ops = self.package_ops();
        let id = ops.id();
        let view = PackagePlanView {
            id,
            project: project.to_owned(),
            label: plan.label.clone(),
            commands: plan
                .steps
                .iter()
                .map(|s| {
                    let mut words = vec![s.program.display().to_string()];
                    words.extend(s.args.iter().cloned());
                    ide_process::redact(&words.join(" "))
                })
                .collect(),
            edits: plan.edits.iter().map(|e| e.path.clone()).collect(),
            network: plan.network,
            hooks: plan.hooks.clone(),
            preview: plan.preview.clone(),
            requires: plan.requires.clone(),
            notes,
            request,
        };
        if ops.plans.len() >= MAX_PLANS {
            ops.plans.pop_front();
        }
        ops.plans.push_back(StoredPlan {
            view: view.clone(),
            plan,
            descriptor,
            provider,
            folder,
        });
        Ok(view)
    }

    /// Run the reviewed plan `plan` with `consent`. Needs a trusted folder,
    /// and consent to the network and to project or package code when the
    /// plan says it needs them.
    pub fn run_package_operation(
        &mut self,
        plan: u64,
        consent: PackageConsent,
    ) -> Result<u64, String> {
        let index = self
            .package_ops()
            .plans
            .iter()
            .position(|p| p.view.id == plan)
            .ok_or("review the operation again")?;
        {
            let stored = &self.package_ops().plans[index];
            let root = stored.descriptor.root.clone();
            let label = stored.view.label.clone();
            let network = stored.plan.network;
            let hooks = stored.plan.hooks.clone();
            let cx = self.parts(std::time::Instant::now()).cx;
            if !cx.may_execute_in(&root) {
                return Err(format!(
                    "{label} runs the project's package manager: trust the folder first"
                ));
            }
            if network && !consent.network {
                return Err(format!("{label} reaches the network: allow it to run"));
            }
            if let Some(code) = hooks
                && !consent.code
            {
                return Err(format!("{label} may run code ({code}): allow it to run"));
            }
        }
        let stored = self.package_ops().plans.remove(index).expect("found above");
        let project = stored.view.project.clone();
        if self
            .package_ops()
            .runs
            .iter()
            .any(|r| r.rx.is_some() && r.run.project == project && r.run.request.changes_project())
            && stored.view.request.changes_project()
        {
            return Err("another change to this project's packages is running".into());
        }
        self.launch_toolchain(&stored.descriptor)?;
        let environment = self.task_environment(Some(&stored.descriptor));
        let limits = self.snapshot_limits.clone();
        let cancel = CancelToken::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let supervisor = self.dependency_supervisor();
        // Taken first: the run's processes carry it, so the resource
        // monitor can name the run they belong to.
        let id = self.package_ops().id();
        let job = OperationJob {
            id,
            plan: stored.plan,
            request: stored.view.request.clone(),
            descriptor: stored.descriptor,
            provider: stored.provider,
            folder: stored.folder.path().to_path_buf(),
            path: environment.path,
            homes: environment.homes,
            limits,
            cancel: cancel.clone(),
            supervisor,
            before: std::sync::OnceLock::new(),
        };
        std::thread::Builder::new()
            .name("package-operation".into())
            .spawn(move || {
                let _ = tx.send(job.run());
                waker();
            })
            .map_err(|e| format!("could not start: {e}"))?;
        let ops = self.package_ops();
        while ops.runs.len() >= MAX_RUNS {
            match ops.runs.iter().position(|r| r.rx.is_none()) {
                Some(i) => {
                    ops.runs.remove(i);
                }
                None => break,
            }
        }
        let title = stored.view.label.clone();
        ops.runs.push_back(RunEntry {
            run: PackageRun {
                id,
                project,
                label: stored.view.label,
                request: stored.view.request,
                state: PackageRunState::Running,
                output: Vec::new(),
                notes: stored.view.notes,
                commands: stored.view.commands,
                summary: None,
            },
            rx: Some(rx),
            cancel,
            _folder: Some(stored.folder),
        });
        self.mark_dependencies();
        // Progress and the outcome go through the notification service;
        // cancelling the notification cancels the run.
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("dependencies"),
            title,
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.awaited = true;
        spec.key = Some(format!("package:{id}"));
        self.notify_operation(spec, Some(crate::notifications::Operation::Package(id)));
        Ok(id)
    }

    /// Finish a run's notification once it has an outcome.
    pub(crate) fn sync_package_notification(
        &mut self,
        id: crate::notifications::NotificationId,
        run: u64,
    ) {
        use crate::notifications::NotificationLevel as L;
        let Some(state) = self
            .package_ops()
            .runs
            .iter()
            .find(|r| r.run.id == run)
            .map(|r| r.run.state.clone())
        else {
            self.finish_notification(id, L::Info, "No longer tracked");
            return;
        };
        let (level, text) = match state {
            PackageRunState::Running => return,
            PackageRunState::Answered(PackageAnswer::Audit(r)) if !r.is_complete() => (
                L::Warning,
                format!("Incomplete: {}", answer_summary(&PackageAnswer::Audit(r))),
            ),
            PackageRunState::Answered(answer) => (L::Success, answer_summary(&answer)),
            PackageRunState::Proposed(_) => (L::Success, "A change is ready to review".into()),
            PackageRunState::Unchanged => (L::Info, "No file changed".into()),
            PackageRunState::Done => (L::Success, "Finished".into()),
            PackageRunState::Unavailable(why) => (L::Warning, format!("Unavailable: {why}")),
            PackageRunState::Failed(why) => (L::Error, why),
            PackageRunState::Cancelled => (L::Info, "Cancelled".into()),
        };
        self.finish_notification(id, level, &text);
    }

    /// Plans waiting for review.
    pub fn package_plans(&mut self) -> Vec<PackagePlanView> {
        self.package_ops()
            .plans
            .iter()
            .map(|p| p.view.clone())
            .collect()
    }

    /// Forget a plan the person declined.
    pub fn discard_package_plan(&mut self, plan: u64) {
        self.package_ops().plans.retain(|p| p.view.id != plan);
    }

    /// Recent runs, oldest first.
    pub fn package_runs(&mut self) -> Vec<PackageRun> {
        self.package_ops()
            .runs
            .iter()
            .map(|r| r.run.clone())
            .collect()
    }

    pub fn cancel_package_operation(&mut self, run: u64) {
        if let Some(r) = self.package_ops().runs.iter().find(|r| r.run.id == run) {
            r.cancel.cancel();
        }
    }
}

/// One line for a query's answer.
fn answer_summary(answer: &PackageAnswer) -> String {
    let count = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    match answer {
        PackageAnswer::Found(v) => count(v.len(), "package found", "packages found"),
        PackageAnswer::Versions(v) => count(v.len(), "version", "versions"),
        PackageAnswer::Outdated(v) => count(v.len(), "outdated package", "outdated packages"),
        PackageAnswer::Audit(r) if r.is_complete() => format!(
            "{} ({})",
            count(r.findings.len(), "advisory", "advisories"),
            r.source
        ),
        PackageAnswer::Audit(r) => format!(
            "{}, {} ({})",
            count(r.findings.len(), "advisory", "advisories"),
            count(
                r.unchecked.len(),
                "package not checked",
                "packages not checked"
            ),
            r.source
        ),
        PackageAnswer::Unused(r) => format!(
            "{} ({}; heuristic)",
            count(
                r.findings.len(),
                "dependency finding",
                "dependency findings"
            ),
            r.tool
        ),
        PackageAnswer::Done => "Finished".into(),
    }
}

struct OperationJob {
    id: u64,
    plan: PackagePlan,
    request: PackageRequest,
    descriptor: ProjectDescriptor,
    provider: Arc<dyn LanguageProvider>,
    folder: PathBuf,
    path: Vec<PathBuf>,
    homes: Vec<(String, PathBuf)>,
    limits: ide_languages::provider::SnapshotLimits,
    cancel: CancelToken,
    supervisor: ide_process::Supervisor,
    before: std::sync::OnceLock<Option<std::time::SystemTime>>,
}

impl OperationJob {
    fn run(self) -> Outcome {
        let mut output = Vec::new();
        let result = self.run_into(&mut output);
        if output.len() > MAX_OUTPUT_LINES {
            output.drain(..output.len() - MAX_OUTPUT_LINES);
        }
        Outcome { result, output }
    }

    /// Where the answer is read from, when not standard output, with the
    /// file's modification time before the run (a file in the project may
    /// be left over from an earlier run).
    fn answer_file(&self) -> Option<(PathBuf, Option<std::time::SystemTime>)> {
        let path = match (&self.plan.output_file, &self.plan.project_output) {
            // Both are relative paths inside their folder ([`PackagePlan::check`]).
            (Some(name), _) => self.folder.join(name),
            (_, Some(rel)) => self.descriptor.root.join(rel),
            _ => return None,
        };
        let before = self
            .before
            .get_or_init(|| std::fs::metadata(&path).and_then(|m| m.modified()).ok());
        Some((path, *before))
    }

    /// The dependency graph of the project's files and of the copy's, by
    /// the provider's reader, and what differs.
    fn summarise(&self, copy: &Path, changes: &[Changed]) -> ChangeSummary {
        let mut summary = ChangeSummary::default();
        let read = |root: &Path| -> Result<(Vec<(String, FileRole)>, DependencyGraph), String> {
            let mut descriptor = self.descriptor.clone();
            descriptor.root = root.to_path_buf();
            let files = crate::dependencies::project_sources(
                &descriptor,
                self.provider.as_ref(),
                &self.limits,
            );
            let sources: Vec<DependencySource<'_>> = files
                .iter()
                .map(|(f, t)| DependencySource {
                    path: &f.path,
                    role: f.role,
                    text: t,
                })
                .collect();
            let graph = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.provider.read_dependencies(&descriptor, &sources)
            }))
            .map_err(|_| "the dependencies provider panicked".to_string())?
            .map_err(|e| e.to_string())?;
            Ok((
                files
                    .iter()
                    .map(|(f, _)| (f.path.clone(), f.role))
                    .collect(),
                graph,
            ))
        };
        let (before, after) = match (read(&self.descriptor.root), read(copy)) {
            (Ok(b), Ok(a)) => (b, a),
            (Err(why), _) | (_, Err(why)) => {
                summary
                    .notes
                    .push(format!("The dependency changes could not be read: {why}"));
                return summary;
            }
        };
        let root = &self.descriptor.root;
        for c in changes {
            let Ok(rel) = c.path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if before.0.iter().chain(&after.0).any(|(p, _)| *p == rel)
                && !summary.files.contains(&rel)
            {
                summary.files.push(rel);
            }
        }
        summary.facts = Some(after.1.facts);
        if after.1.facts == Facts::Declared {
            summary.notes.push(
                "The project has no lockfile: the change shows requirements, not resolved versions, and no transitive packages".into(),
            );
        }
        if before.1.truncated || after.1.truncated {
            summary.notes.push(
                "A dependency graph reached its bound: some packages are not compared".into(),
            );
        }
        let (b, a) = (versions(&before.1), versions(&after.1));
        for name in b.keys().chain(a.keys()).collect::<BTreeSet<_>>() {
            let (old, new) = (b.get(name), a.get(name));
            if old.map(|o| &o.0) == new.map(|n| &n.0) {
                continue;
            }
            if summary.changes.len() >= MAX_SUMMARY {
                summary.truncated = true;
                break;
            }
            summary.changes.push(DependencyChange {
                name: name.clone(),
                before: old.and_then(|o| o.0.clone()),
                after: new.and_then(|n| n.0.clone()),
                direct: new.or(old).is_some_and(|v| v.1),
            });
        }
        // Direct changes first, then by name.
        summary
            .changes
            .sort_by(|x, y| y.direct.cmp(&x.direct).then(x.name.cmp(&y.name)));
        summary
    }

    fn run_into(&self, output: &mut Vec<String>) -> Result<Result_, String> {
        let root = &self.descriptor.root;
        // Note the answer file's time before anything runs.
        let _ = self.answer_file();
        let changes = self.request.changes_project();
        let copy = if changes {
            let dir = self.folder.join("project");
            let copied = copy_project(root, &dir, SKIPPED, &self.cancel)?;
            Some((dir, copied))
        } else {
            None
        };
        let base = copy.as_ref().map_or(root.as_path(), |(d, _)| d.as_path());
        for edit in &self.plan.edits {
            let path = base.join(&edit.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, &edit.text)
                .map_err(|e| format!("could not write {}: {e}", edit.path))?;
        }
        let mut last = None;
        for (i, step) in self.plan.steps.iter().enumerate() {
            if self.cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            let report = match run_tool(&ToolRun {
                invocation: step,
                root,
                cwd_base: base,
                path: &self.path,
                homes: &self.homes,
                supervisor: &self.supervisor,
                cancel: &self.cancel,
                owner: format!("packages:{}", self.provider.id()),
                operation: self.id,
                holder: ide_process::Holder::Person,
                deadline: OPERATION_TIME,
                limit: MAX_OPERATION_OUTPUT,
                stderr_lines: if self.plan.answer_on_stderr {
                    ide_languages::packages::MAX_ERROR_LINES
                } else {
                    40
                },
            }) {
                Ok(report) => report,
                Err(ToolError::Cancelled) => return Err("cancelled".into()),
                Err(ToolError::Refused(why)) => return Err(why),
                Err(ToolError::Missing(why)) => {
                    return Ok(Result_::Unavailable(format!(
                        "{why}. This needs {}",
                        self.plan.requires
                    )));
                }
                Err(ToolError::Failed(why)) => {
                    return Err(format!("{why}. This needs {}", self.plan.requires));
                }
            };
            let is_last = i + 1 == self.plan.steps.len();
            let stdout = if is_last && self.plan.answer_on_stderr {
                report.stderr_tail.join("\n")
            } else {
                String::from_utf8_lossy(&report.stdout).into_owned()
            };
            // A query's answer is read, not echoed; other output is kept.
            if !(is_last && !changes && self.request != PackageRequest::Restore) {
                output.extend(stdout.lines().map(ide_process::redact));
            }
            if !(is_last && self.plan.answer_on_stderr) {
                output.extend(report.stderr_tail.iter().cloned());
            }
            if report.stdout_truncated {
                return Err(format!(
                    "the tool printed more than {} MiB",
                    MAX_OPERATION_OUTPUT / (1024 * 1024)
                ));
            }
            let query = is_last && !changes && self.request != PackageRequest::Restore;
            if !report.success
                && let Some(marker) = self.plan.unavailable.iter().find(|u| {
                    stdout.contains(&u.marker)
                        || report.stderr_tail.iter().any(|l| l.contains(&u.marker))
                })
            {
                return Ok(Result_::Unavailable(marker.reason.clone()));
            }
            // A query whose tool exits non-zero when it finds something
            // still answers, on standard output or in its file.
            let answered = !stdout.trim().is_empty()
                || self.answer_file().is_some_and(|(path, before)| {
                    std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .is_ok_and(|now| Some(now) != before)
                });
            if !report.success && !(query && answered) {
                let why = report
                    .stderr_tail
                    .iter()
                    .rev()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("no message")
                    .to_owned();
                return Err(format!(
                    "{} failed ({}): {why}",
                    self.plan.label, report.status
                ));
            }
            last = Some((stdout, report.success));
        }
        if let Some((dir, copied)) = &copy {
            let changes = compare(root, dir, copied, SKIPPED, &|_| true)?;
            let summary = if changes.is_empty() {
                ChangeSummary::default()
            } else {
                self.summarise(dir, &changes)
            };
            return Ok(Result_::Changes(changes, summary));
        }
        if self.request == PackageRequest::Restore {
            return Ok(Result_::Done);
        }
        let (stdout, success) = last.unwrap_or_default();
        let text = match self.answer_file() {
            Some((path, before)) => {
                let meta =
                    std::fs::metadata(&path).map_err(|_| "the tool wrote no answer".to_string())?;
                // A report left by an earlier run is not this run's answer.
                if meta.modified().ok() == before && before.is_some() {
                    return Err("the tool wrote no new answer".into());
                }
                if meta.len() > MAX_OPERATION_OUTPUT as u64 {
                    return Err("the tool's answer is larger than its bound".into());
                }
                std::fs::read_to_string(&path).map_err(|e| e.to_string())?
            }
            None => stdout,
        };
        let files = crate::dependencies::project_sources(
            &self.descriptor,
            self.provider.as_ref(),
            &self.limits,
        );
        let sources: Vec<DependencySource<'_>> = files
            .iter()
            .map(|(f, t)| DependencySource {
                path: &f.path,
                role: f.role,
                text: t,
            })
            .collect();
        let out = PackageOutput {
            text: &text,
            success,
            files: &sources,
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.provider
                .read_package_output(&self.descriptor, &self.request, &out)
        }))
        .map_err(|_| "the dependencies provider panicked".to_string())?
        .map(Result_::Answer)
        .map_err(|e| e.to_string())
    }
}

/// Each external package's version (else its requirement) and whether a
/// member requires it directly. Members are the project itself; several
/// versions of one name are listed together.
fn versions(graph: &DependencyGraph) -> std::collections::BTreeMap<String, (Option<String>, bool)> {
    let mut out: std::collections::BTreeMap<String, (Vec<String>, bool)> = Default::default();
    for (i, p) in graph.packages.iter().enumerate() {
        if p.origin == Origin::Member {
            continue;
        }
        let direct_edges: Vec<_> = graph
            .edges
            .iter()
            .filter(|e| {
                e.to == i
                    && !e.indirect
                    && graph
                        .packages
                        .get(e.from)
                        .is_some_and(|f| f.origin == Origin::Member)
            })
            .collect();
        let text = p
            .version
            .clone()
            .or_else(|| direct_edges.iter().find_map(|e| e.requested.clone()));
        let entry = out.entry(p.name.clone()).or_default();
        if let Some(t) = text
            && !entry.0.contains(&t)
        {
            entry.0.push(t);
        }
        entry.1 |= !direct_edges.is_empty();
    }
    out.into_iter()
        .map(|(name, (mut v, direct))| {
            v.sort();
            (name, ((!v.is_empty()).then(|| v.join(", ")), direct))
        })
        .collect()
}

/// The summary as lines for the reviewed change's evidence.
fn summary_lines(summary: &ChangeSummary) -> Vec<String> {
    let mut lines = Vec::new();
    if !summary.files.is_empty() {
        lines.push(format!(
            "Dependency files changed: {}",
            summary.files.join(", ")
        ));
    }
    for c in &summary.changes {
        let kind = if c.direct { "Direct" } else { "Transitive" };
        let what = match (&c.before, &c.after) {
            (None, Some(a)) => format!("adds {} {a}", c.name),
            (Some(b), None) => format!("removes {} {b}", c.name),
            (Some(b), Some(a)) => format!("{} {b} -> {a}", c.name),
            (None, None) => format!("changes {}", c.name),
        };
        lines.push(format!("{kind}: {what}"));
    }
    if summary.truncated {
        lines.push(format!(
            "More than {MAX_SUMMARY} dependency changes; the rest are not listed"
        ));
    }
    lines.extend(summary.notes.iter().cloned());
    lines
}

/// Copy `root` into `to` for a preview, skipping build output, installed
/// packages and version control, without following links. Returns the
/// relative paths copied.
pub(crate) fn copy_project(
    root: &Path,
    to: &Path,
    skipped: &[&str],
    cancel: &CancelToken,
) -> Result<BTreeSet<PathBuf>, String> {
    let mut copied = BTreeSet::new();
    let mut bytes = 0u64;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let dir = root.join(&rel);
        std::fs::create_dir_all(to.join(&rel)).map_err(|e| e.to_string())?;
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let child = rel.join(&name);
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let text = child.to_string_lossy().replace('\\', "/");
                if skipped
                    .iter()
                    .any(|s| *s == name.to_string_lossy() || *s == text)
                {
                    continue;
                }
                stack.push(child);
            } else if kind.is_file() {
                let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                bytes += len;
                if copied.len() >= MAX_COPY_FILES || bytes > MAX_COPY_BYTES {
                    return Err(format!(
                        "the project is too large to preview in a copy (more than {MAX_COPY_FILES} files or {} MiB outside build and package folders)",
                        MAX_COPY_BYTES / (1024 * 1024)
                    ));
                }
                std::fs::copy(entry.path(), to.join(&child))
                    .map_err(|e| format!("could not copy {}: {e}", child.display()))?;
                copied.insert(child);
            }
        }
    }
    Ok(copied)
}

/// The files the operation changed in the copy, against the project.
/// Only files that `wanted` takes are looked at.
pub(crate) fn compare(
    root: &Path,
    copy: &Path,
    copied: &BTreeSet<PathBuf>,
    skipped: &[&str],
    wanted: &dyn Fn(&Path) -> bool,
) -> Result<Vec<Changed>, String> {
    let mut now = BTreeSet::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(copy.join(&rel)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let child = rel.join(&name);
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let text = child.to_string_lossy().replace('\\', "/");
                if !skipped
                    .iter()
                    .any(|s| *s == name.to_string_lossy() || *s == text)
                {
                    stack.push(child);
                }
            } else if kind.is_file() && now.len() < MAX_COPY_FILES * 2 {
                now.insert(child);
            }
        }
    }
    let mut changes = Vec::new();
    for rel in copied.union(&now).filter(|rel| wanted(rel)) {
        let original = root.join(rel);
        let after_path = copy.join(rel);
        let after = if now.contains(rel) {
            if std::fs::metadata(&after_path).map(|m| m.len()).unwrap_or(0) > MAX_COMPARED {
                continue;
            }
            Some(std::fs::read(&after_path).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let before = if copied.contains(rel) {
            let (bytes, version) = crate::fsio::read_bounded(&original, MAX_COMPARED as usize)
                .map_err(|e| format!("could not read {}: {e:?}", rel.display()))?;
            Some((bytes, version))
        } else {
            None
        };
        if before.as_ref().map(|(b, _)| b) == after.as_ref() {
            continue;
        }
        // As the editor holds it: line endings and a byte order mark are
        // the file's own and stay, so they are no part of the change. The
        // tools rewrite lock files with the system's endings.
        let text = |b: Vec<u8>| {
            crate::documents::text_as_edited(&b).map_err(|e| format!("{}: {e}", rel.display()))
        };
        let before = match before {
            Some((b, v)) => Some((text(b)?, v)),
            None => None,
        };
        let after = after.map(text).transpose()?;
        if before.as_ref().map(|(b, _)| b) == after.as_ref() {
            continue;
        }
        changes.push(Changed {
            path: original,
            before,
            after,
        });
    }
    Ok(changes)
}
