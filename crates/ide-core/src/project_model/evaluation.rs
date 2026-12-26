//! Evaluated project models (P4-008, ADR 0104).
//!
//! Some project facts only the build tool can answer: MSBuild conditions,
//! imports and multi-targeting, Cargo's resolved targets and features. A
//! project provider that can ask its tool says so
//! ([`LanguageProvider::evaluation_consent`]) and drives the evaluation one
//! command at a time ([`LanguageProvider::evaluation_step`]); this module
//! runs those commands and keeps the result.
//!
//! **Permission.** Evaluation executes project-controlled logic. It runs
//! only when the person asks for it, only in a folder with the execution
//! permission, and stops when that permission is taken away. Opening a
//! folder never starts one.
//!
//! **Host.** Each step is a supervised one-shot process of the project's
//! own tool (no input, captured and bounded output, a deadline, cancel);
//! nothing stays loaded once the evaluation ends. Steps run on one worker
//! thread per evaluation; the owner thread only starts it, takes the
//! result and rebuilds the model (bounded bookkeeping).
//!
//! **Freshness.** A result names the files the evaluation read. A watcher
//! change to one of them, or one seen while the evaluation ran, marks the
//! result stale: the model then shows the static facts again with a note
//! to evaluate again, never a mix.
//!
//! Bounds: [`MAX_RUNNING`] evaluations at once (more is refused with a
//! message); [`MAX_EVALUATION_STEPS`] steps of at most [`STEP_TIME`] and
//! [`MAX_EVALUATION_OUTPUT`] bytes each; [`MAX_EVALUATION_INPUTS`] inputs;
//! [`MAX_KEPT`] results (the oldest is dropped).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ide_languages::project_model::{
    EvaluatedModel, EvaluationOutput, FactOrigin, MAX_EVALUATION_INPUTS, MAX_EVALUATION_OUTPUT,
    MAX_EVALUATION_STEPS, ProjectFacts,
};
use ide_languages::provider::{CancelToken, LanguageProvider, ProjectDescriptor};

use crate::invalidations::Invalidation;
use crate::subsystem::Cx;
use crate::tool_runs::{ToolError, ToolRun, run_tool};

/// Evaluations running at once.
pub const MAX_RUNNING: usize = 2;
/// Results kept; more drops the oldest.
pub const MAX_KEPT: usize = 256;
/// Time one step may take.
pub const STEP_TIME: Duration = Duration::from_secs(120);
/// Changed paths remembered while an evaluation runs.
const MAX_CHANGED_WHILE_RUNNING: usize = 256;
/// Standard-error lines kept per step.
const STDERR_LINES: usize = 12;
/// At most this many evaluated input files are watched for staleness, over
/// all projects (their folders are watched, at most one per input).
pub(crate) const MAX_WATCHED_INPUTS: usize = 1024;

/// Where a project's evaluation stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvaluationStatus {
    /// Never evaluated (or the result was forgotten).
    None,
    /// Running; `steps` commands have finished.
    Running {
        steps: usize,
    },
    /// The model shows the evaluated facts.
    Ready {
        command: String,
    },
    /// A file the evaluation read changed, or the project has another
    /// toolchain: static facts again until the person evaluates again.
    Stale {
        cause: Cause,
    },
    Failed(String),
}

/// Why an evaluation is out of date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// This file, which it read, changed.
    File(PathBuf),
    /// Another toolchain was chosen for the project.
    Toolchain,
}

/// A finished evaluation.
#[derive(Debug, Clone)]
pub(crate) struct Done {
    pub(crate) model: EvaluatedModel,
    pub(crate) inputs: BTreeSet<PathBuf>,
    pub(crate) order: u64,
}

#[derive(Debug)]
enum Entry {
    Running {
        rx: Receiver<Result<EvaluatedModel, String>>,
        cancel: CancelToken,
        progress: Arc<AtomicUsize>,
        root: PathBuf,
        changed: Vec<PathBuf>,
    },
    Ready(Done),
    Stale(Done, Cause),
    Failed(String),
}

/// The evaluations of the current workspace, by project id.
#[derive(Debug, Default)]
pub(crate) struct Evaluations {
    entries: BTreeMap<String, Entry>,
    /// Started on the first evaluation.
    supervisor: Option<ide_process::Supervisor>,
    next_order: u64,
    /// A result arrived or went stale: the root rebuilds the model.
    rebuild: bool,
}

impl Evaluations {
    /// The files that ready results read, whose change makes them stale
    /// (bounded by [`MAX_WATCHED_INPUTS`]), and a key that changes when
    /// that set may have.
    pub(crate) fn watched_inputs(&self) -> (u64, Vec<PathBuf>) {
        let mut ready = 0u64;
        let mut inputs = Vec::new();
        for entry in self.entries.values() {
            if let Entry::Ready(done) = entry {
                ready += 1;
                for p in &done.inputs {
                    if inputs.len() < MAX_WATCHED_INPUTS {
                        inputs.push(p.clone());
                    }
                }
            }
        }
        (self.next_order.wrapping_mul(1 << 20) ^ ready, inputs)
    }

    pub(crate) fn status(&self, project: &str) -> EvaluationStatus {
        match self.entries.get(project) {
            None => EvaluationStatus::None,
            Some(Entry::Running { progress, .. }) => EvaluationStatus::Running {
                steps: progress.load(Ordering::Relaxed),
            },
            Some(Entry::Ready(done)) => EvaluationStatus::Ready {
                command: command_of(&done.model.facts),
            },
            Some(Entry::Stale(_, cause)) => EvaluationStatus::Stale {
                cause: cause.clone(),
            },
            Some(Entry::Failed(why)) => EvaluationStatus::Failed(why.clone()),
        }
    }

    pub(crate) fn running(&self) -> usize {
        self.entries
            .values()
            .filter(|e| matches!(e, Entry::Running { .. }))
            .count()
    }

    pub(crate) fn is_running(&self, project: &str) -> bool {
        matches!(self.entries.get(project), Some(Entry::Running { .. }))
    }

    pub(crate) fn supervisor(&mut self) -> ide_process::Supervisor {
        self.supervisor
            .get_or_insert_with(ide_process::Supervisor::new)
            .clone()
    }

    pub(crate) fn start(
        &mut self,
        cx: &mut Cx<'_>,
        project: String,
        root: PathBuf,
        rx: Receiver<Result<EvaluatedModel, String>>,
        cancel: CancelToken,
        progress: Arc<AtomicUsize>,
    ) {
        self.entries.insert(
            project,
            Entry::Running {
                rx,
                cancel,
                progress,
                root,
                changed: Vec::new(),
            },
        );
        cx.mark(Invalidation::Projects);
    }

    /// Take finished evaluations.
    pub(crate) fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut finished = Vec::new();
        for (id, entry) in &self.entries {
            if let Entry::Running { rx, .. } = entry {
                match rx.try_recv() {
                    Ok(result) => finished.push((id.clone(), result)),
                    Err(TryRecvError::Disconnected) => {
                        finished.push((id.clone(), Err("the evaluation stopped".into())))
                    }
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
        for (id, result) in finished {
            let Some(Entry::Running { changed, .. }) = self.entries.remove(&id) else {
                continue;
            };
            let entry = match result {
                Ok(model) => {
                    let inputs: BTreeSet<PathBuf> = model.inputs.iter().cloned().collect();
                    self.next_order += 1;
                    let done = Done {
                        model,
                        inputs,
                        order: self.next_order,
                    };
                    match changed.into_iter().find(|p| done.inputs.contains(p)) {
                        Some(path) => Entry::Stale(done, Cause::File(path)),
                        None => Entry::Ready(done),
                    }
                }
                Err(why) => Entry::Failed(why),
            };
            self.entries.insert(id, entry);
            self.rebuild = true;
            cx.mark(Invalidation::Projects);
        }
        self.trim();
    }

    /// Drop the oldest results beyond [`MAX_KEPT`].
    fn trim(&mut self) {
        let kept = self
            .entries
            .values()
            .filter(|e| matches!(e, Entry::Ready(_) | Entry::Stale(..)))
            .count();
        if kept <= MAX_KEPT {
            return;
        }
        let mut orders: Vec<(u64, String)> = self
            .entries
            .iter()
            .filter_map(|(id, e)| match e {
                Entry::Ready(d) | Entry::Stale(d, _) => Some((d.order, id.clone())),
                _ => None,
            })
            .collect();
        orders.sort();
        for (_, id) in orders.into_iter().take(kept - MAX_KEPT) {
            self.entries.remove(&id);
        }
    }

    /// Files changed on disk.
    pub(crate) fn paths_changed(&mut self, cx: &mut Cx<'_>, paths: &[PathBuf]) {
        let mut stale = false;
        for entry in self.entries.values_mut() {
            match entry {
                Entry::Running { changed, .. } => {
                    for p in paths {
                        if changed.len() < MAX_CHANGED_WHILE_RUNNING && !changed.contains(p) {
                            changed.push(p.clone());
                        }
                    }
                }
                Entry::Ready(done) => {
                    if let Some(p) = paths.iter().find(|p| done.inputs.contains(*p)) {
                        let path = p.clone();
                        let Entry::Ready(done) =
                            std::mem::replace(entry, Entry::Failed(String::new()))
                        else {
                            unreachable!()
                        };
                        *entry = Entry::Stale(done, Cause::File(path));
                        stale = true;
                    }
                }
                _ => {}
            }
        }
        if stale {
            self.rebuild = true;
            cx.mark(Invalidation::Projects);
        }
    }

    /// The facts the model should show for `descriptor`: evaluated facts
    /// while fresh, static facts with a note while stale, `None` to keep
    /// the descriptor's own.
    pub(crate) fn overlay(&self, descriptor: &ProjectDescriptor) -> Option<ProjectFacts> {
        match self.entries.get(&descriptor.id)? {
            Entry::Ready(done) => Some(done.model.facts.clone()),
            Entry::Stale(_, cause) => {
                let mut facts = descriptor.model.clone();
                let what = match cause {
                    Cause::File(changed) => format!(
                        "{} changed since the evaluation",
                        changed.file_name().map_or_else(
                            || changed.display().to_string(),
                            |n| n.to_string_lossy().into_owned()
                        )
                    ),
                    Cause::Toolchain => {
                        "another toolchain was chosen since the evaluation".to_owned()
                    }
                };
                facts
                    .unresolved
                    .insert(0, format!("{what}: evaluate again"));
                Some(facts)
            }
            Entry::Failed(why) => {
                let mut facts = descriptor.model.clone();
                facts
                    .unresolved
                    .insert(0, format!("evaluation failed: {why}"));
                Some(facts)
            }
            Entry::Running { .. } => None,
        }
    }

    /// Keep only the projects in `ids`; running evaluations of others stop.
    pub(crate) fn retain(&mut self, ids: &BTreeSet<&str>) {
        self.entries.retain(|id, entry| {
            let keep = ids.contains(id.as_str());
            if !keep && let Entry::Running { cancel, .. } = entry {
                cancel.cancel();
            }
            keep
        });
    }

    /// Stop running evaluations whose root `stop` names.
    pub(crate) fn cancel_where(&mut self, mut stop: impl FnMut(&str, &Path) -> bool) -> bool {
        let mut any = false;
        for (id, entry) in &self.entries {
            if let Entry::Running { cancel, root, .. } = entry
                && stop(id, root)
            {
                cancel.cancel();
                any = true;
            }
        }
        any
    }

    pub(crate) fn forget(&mut self, project: &str) -> bool {
        match self.entries.remove(project) {
            Some(Entry::Running { cancel, .. }) => {
                cancel.cancel();
                self.rebuild = true;
                true
            }
            Some(_) => {
                self.rebuild = true;
                true
            }
            None => false,
        }
    }

    /// The project's toolchain changed: see
    /// [`crate::Ide::project_model_toolchain_changed`].
    pub(crate) fn toolchain_changed(&mut self, project: &str) {
        let Some(entry) = self.entries.remove(project) else {
            return;
        };
        self.rebuild = true;
        match entry {
            Entry::Running { cancel, .. } => cancel.cancel(),
            Entry::Ready(done) | Entry::Stale(done, _) => {
                self.entries
                    .insert(project.to_owned(), Entry::Stale(done, Cause::Toolchain));
            }
            // It says nothing about the new one.
            Entry::Failed(_) => {}
        }
    }

    /// The toolchain `project`'s fresh evaluation said it ran with.
    pub(crate) fn reported_toolchain(&self, project: &str) -> Option<&str> {
        let Some(Entry::Ready(done)) = self.entries.get(project) else {
            return None;
        };
        let key = ide_languages::project_model::REPORTED_TOOLCHAIN;
        let facts = &done.model.facts;
        let (_, value) = facts.metadata.iter().find(|(k, _)| k == key)?;
        Some(value)
    }

    pub(crate) fn clear(&mut self) {
        self.cancel_where(|_, _| true);
        self.entries.clear();
    }

    pub(crate) fn take_rebuild(&mut self) -> bool {
        std::mem::take(&mut self.rebuild)
    }

    pub(crate) fn shutdown(&mut self) {
        self.clear();
        if let Some(supervisor) = self.supervisor.take() {
            supervisor.shutdown(Duration::from_millis(500));
        }
    }
}

fn command_of(facts: &ProjectFacts) -> String {
    match &facts.origin {
        FactOrigin::Evaluated(e) => e.command.clone(),
        _ => String::new(),
    }
}

/// One evaluation, on its worker thread.
pub(crate) struct Job {
    pub(crate) descriptor: ProjectDescriptor,
    pub(crate) provider: Arc<dyn LanguageProvider>,
    pub(crate) path: Vec<PathBuf>,
    pub(crate) homes: Vec<(String, PathBuf)>,
    pub(crate) supervisor: ide_process::Supervisor,
    pub(crate) cancel: CancelToken,
    pub(crate) progress: Arc<AtomicUsize>,
}

fn guarded<T>(
    call: impl FnOnce() -> Result<T, ide_languages::provider::ProviderError>,
) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .map_err(|_| "the project provider panicked".to_string())?
        .map_err(|e| e.to_string())
}

impl Job {
    pub(crate) fn run(self) -> Result<EvaluatedModel, String> {
        let root = &self.descriptor.root;
        let mut outputs: Vec<EvaluationOutput> = Vec::new();
        loop {
            if self.cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            let step = guarded(|| self.provider.evaluation_step(&self.descriptor, &outputs))?;
            let Some(step) = step else {
                break;
            };
            if outputs.len() >= MAX_EVALUATION_STEPS {
                return Err(format!(
                    "the evaluation needed more than {MAX_EVALUATION_STEPS} commands"
                ));
            }
            let report = run_tool(&ToolRun {
                invocation: &step.invocation,
                root,
                cwd_base: root,
                path: &self.path,
                homes: &self.homes,
                supervisor: &self.supervisor,
                cancel: &self.cancel,
                owner: format!("project-model:{}", self.provider.id()),
                operation: 0,
                holder: ide_process::Holder::Person,
                deadline: STEP_TIME,
                limit: MAX_EVALUATION_OUTPUT,
                stderr_lines: STDERR_LINES,
            })
            .map_err(|e| match e {
                ToolError::Cancelled => "cancelled".to_owned(),
                ToolError::Refused(why) | ToolError::Missing(why) | ToolError::Failed(why) => {
                    format!("{}: {why}", step.label)
                }
            })?;
            if report.stdout_truncated {
                return Err(format!(
                    "{} printed more than {} MiB; the model is not read",
                    step.label,
                    MAX_EVALUATION_OUTPUT / (1024 * 1024)
                ));
            }
            outputs.push(EvaluationOutput {
                label: step.label,
                success: report.success,
                status: report.status.clone(),
                stdout: String::from_utf8_lossy(&report.stdout).into_owned(),
                stderr_tail: report.stderr_tail.clone(),
            });
            self.progress.store(outputs.len(), Ordering::Relaxed);
        }
        let mut model = guarded(|| self.provider.read_evaluation(&self.descriptor, &outputs))?;
        if !model.facts.origin.is_evaluated() {
            return Err("the provider did not label its model as evaluated".into());
        }
        model.inputs.retain(|p| p.is_absolute());
        for p in &mut model.inputs {
            *p = ide_languages::project_model::normalize(p);
        }
        model.inputs.sort();
        model.inputs.dedup();
        model.inputs.truncate(MAX_EVALUATION_INPUTS);
        Ok(model)
    }
}

impl crate::Ide {
    /// For the watcher: the files evaluations read, and a key for the set.
    pub(crate) fn project_model_watched_inputs(&self) -> (u64, Vec<PathBuf>) {
        self.project_model.evaluations.watched_inputs()
    }

    /// The discovered (static) descriptor of `project`, while discovery is
    /// current.
    fn discovered_project(&self, project: &str) -> Option<&ProjectDescriptor> {
        match &self.projects {
            crate::ProjectsState::Ready(report) => report.projects.iter().find(|p| p.id == project),
            _ => None,
        }
    }

    fn project_provider_of(
        &self,
        descriptor: &ProjectDescriptor,
    ) -> Option<Arc<dyn LanguageProvider>> {
        self.providers.get(&descriptor.provider).cloned()
    }

    /// What the person is told before `project`'s model is evaluated, or
    /// `None` when its provider has static facts only.
    pub fn project_evaluation_consent(&self, project: &str) -> Option<String> {
        let descriptor = self.discovered_project(project)?;
        let provider = self.project_provider_of(descriptor)?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.evaluation_consent(descriptor)
        }))
        .ok()
        .flatten()
    }

    /// Evaluate `project`'s model with its build tool (P4-008). Runs
    /// project-controlled logic: only in a folder with the execution
    /// permission, and only when the person asks. The model updates when
    /// it finishes ([`Invalidation::Projects`]).
    pub fn evaluate_project(&mut self, project: &str) -> Result<(), String> {
        let descriptor = self
            .discovered_project(project)
            .ok_or_else(|| format!("{project} is not a discovered project"))?
            .clone();
        let provider = self
            .project_provider_of(&descriptor)
            .ok_or_else(|| format!("{project} has no project provider"))?;
        if self.project_evaluation_consent(project).is_none() {
            return Err(format!(
                "{project}'s model cannot be evaluated: it has static facts only"
            ));
        }
        if self.project_model.evaluations.is_running(project) {
            return Ok(());
        }
        if self.project_model.evaluations.running() >= MAX_RUNNING {
            return Err(format!(
                "{MAX_RUNNING} project evaluations are running already: try again when one finishes"
            ));
        }
        {
            let cx = self.parts(std::time::Instant::now()).cx;
            if !cx.may_execute_in(&descriptor.root) {
                return Err(
                    "evaluating the project model runs the project's build tool: trust the folder first"
                        .into(),
                );
            }
        }
        self.launch_toolchain(&descriptor)?;
        let environment = self.task_environment(Some(&descriptor));
        let cancel = CancelToken::new();
        let progress = Arc::new(AtomicUsize::new(0));
        let root = descriptor.root.clone();
        let job = Job {
            descriptor,
            provider,
            path: environment.path,
            homes: environment.homes,
            supervisor: self.project_model.evaluations.supervisor(),
            cancel: cancel.clone(),
            progress: Arc::clone(&progress),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name("project-evaluation".into())
            .spawn(move || {
                let _ = tx.send(job.run());
                waker();
            })
            .map_err(|e| format!("could not start the evaluation: {e}"))?;
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        project_model
            .evaluations
            .start(&mut cx, project.to_owned(), root, rx, cancel, progress);
        Ok(())
    }

    /// The project an Evaluate command acts on: the active context of
    /// `path` when its provider can evaluate, else the first such project
    /// of the model.
    pub fn project_to_evaluate(&self, path: Option<&Path>) -> Option<String> {
        let evaluable = |id: &str| self.project_evaluation_consent(id).is_some();
        if let Some(d) = path.and_then(|p| self.project_context_for(p))
            && evaluable(&d.id)
        {
            return Some(d.id.clone());
        }
        let model = self.project_model();
        model
            .projects
            .iter()
            .map(|p| p.id())
            .find(|id| evaluable(id))
            .map(str::to_owned)
    }

    /// Where `project`'s evaluation stands.
    pub fn project_evaluation(&self, project: &str) -> EvaluationStatus {
        self.project_model.evaluations.status(project)
    }

    /// Stop a running evaluation of `project`.
    pub fn cancel_project_evaluation(&mut self, project: &str) {
        self.project_model
            .evaluations
            .cancel_where(|id, _| id == project);
    }

    /// Forget `project`'s evaluated model: the static facts show again.
    pub fn forget_project_evaluation(&mut self, project: &str) {
        if self.project_model.evaluations.forget(project) {
            self.project_model_tick();
        }
    }

    /// Files changed on disk: evaluated models that read one go stale.
    pub(crate) fn project_model_paths_changed(&mut self, paths: &[PathBuf]) {
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        project_model.evaluations.paths_changed(&mut cx, paths);
    }

    /// The toolchain `project`'s fresh evaluation said it ran with.
    pub(crate) fn reported_toolchain(&self, project: &str) -> Option<String> {
        let evaluations = &self.project_model.evaluations;
        evaluations.reported_toolchain(project).map(str::to_owned)
    }

    /// `project` has another toolchain: what the old one answered is out of
    /// date, and an evaluation still running with it stops.
    pub(crate) fn project_model_toolchain_changed(&mut self, project: &str) {
        self.project_model.evaluations.toolchain_changed(project);
    }

    /// Rebuild the model when an evaluation finished or went stale.
    pub(crate) fn project_model_tick(&mut self) {
        if self.project_model.evaluations.take_rebuild() {
            self.project_model_rebuild();
        }
    }
}
