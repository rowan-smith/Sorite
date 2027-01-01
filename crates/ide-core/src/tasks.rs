//! Task execution: build, check, restore, run and test commands under the
//! process supervisor.
//!
//! A task comes from a language provider (discovered with the project) or
//! is a custom command the user configured. Either way it is an executable
//! and an argument vector; nothing goes through a shell. Running needs
//! workspace execution trust, which is checked when the task is queued and
//! again just before the process starts; revoking trust cancels everything.
//!
//! Output is read on background threads into two bounded byte rings
//! (stdout and stderr) with a marker for what was dropped. The provider's
//! [`OutputParser`] turns lines into diagnostics and test results; nothing
//! is inferred from the exit code.

use crate::invalidations::Invalidation;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use ide_languages::provider::BuildResults;
use ide_languages::provider::{
    BuildArtifact, BuildBlocked, BuildDefinition, BuildVariables, CancelToken, DebugConfig,
    DebugRequest, LanguageProvider, LaunchPlan, OutputParser, OutputStream, ParsedItem,
    Preparation, ProjectDescriptor, ProviderError, ProviderId, ProviderRole, RawOutput, TaskAction,
    TaskDescriptor, TaskOptions, TaskPlan, TaskSeverity, TestOutcome, TestResult, ToolchainRequest,
    ToolchainStatus,
};
use ide_process::{ErrorMode, ExitReason, Input, OutputMode, Owner, ProcessSpec, Supervisor};

use super::{Ide, IdeEvent, Notice, ProjectsState};
use crate::build_fingerprint::{Compared, Fingerprint};
use crate::build_outputs::{AgentOutput, Done, Finished, Folders, ProjectFiles};
use crate::build_records::{BuildRecord, Ended, Looking, ProgramCheck};
use crate::launch_record::{LaunchRecord, Planned, VariableSource};
pub use crate::shared_ids::RunId;
use crate::subsystem::{Cx, Subsystem};
pub(crate) use crate::task_requests::FinishedTests;
pub use crate::task_requests::{
    EnvOverride, RunState, TaskCommand, TaskConfig, TaskId, TaskProblem, TaskTest,
};
use crate::text::Utf16Position;
use crate::tool_runs::on_service_path;
use crate::trust::Permission;

/// Bounds of task execution. Tests inject small values.
#[derive(Debug, Clone)]
pub struct TaskLimits {
    /// Tasks running at once; more wait in the queue.
    pub max_running: usize,
    /// Tasks waiting; more are refused.
    pub max_queued: usize,
    /// Bytes kept per output stream (the newest).
    pub output_bytes: usize,
    /// Longer lines are cut before parsing.
    pub max_line_bytes: usize,
    /// Diagnostics and test results kept per run.
    pub max_items: usize,
    /// Finished runs kept for display.
    pub history: usize,
    /// How long a cancelled task may take to stop before it is killed.
    pub cancel_grace: Duration,
    /// Environment overrides per task.
    pub max_env: usize,
}

impl Default for TaskLimits {
    fn default() -> Self {
        Self {
            // Four: a compound run (Phase 3 018) keeps a few services
            // running together.
            max_running: 4,
            max_queued: 8,
            output_bytes: 1 << 20,
            max_line_bytes: 8 * 1024,
            max_items: 2_000,
            history: 20,
            cancel_grace: Duration::from_secs(2),
            max_env: 64,
        }
    }
}

/// Build artifacts kept per run.
const MAX_ARTIFACTS: usize = 100;

/// Output read incrementally: the bytes from `start` to `end` of a stream
/// (counted from the run's first byte), as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChunk {
    pub start: u64,
    pub end: u64,
    /// Bytes between the requested offset and `start` that were dropped
    /// (the ring keeps only the newest output).
    pub skipped: u64,
    pub text: String,
    /// Bytes received so far; more can be read while `end < total`.
    pub total: u64,
}

/// What Build or Test starts ([`Ide::task_for_action`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionTask {
    Run(TaskId),
    /// Several fit and none was chosen before.
    Choose(Vec<TaskId>),
    None,
}

/// Bounded byte ring keeping the newest output.
#[derive(Debug)]
struct ByteRing {
    capacity: usize,
    bytes: VecDeque<u8>,
    dropped: u64,
}

impl ByteRing {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            bytes: VecDeque::new(),
            dropped: 0,
        }
    }

    fn push(&mut self, data: &[u8]) {
        let data = if data.len() > self.capacity {
            self.dropped += (data.len() - self.capacity) as u64;
            &data[data.len() - self.capacity..]
        } else {
            data
        };
        let overflow = (self.bytes.len() + data.len()).saturating_sub(self.capacity);
        if overflow > 0 {
            self.bytes.drain(..overflow);
            self.dropped += overflow as u64;
        }
        self.bytes.extend(data);
    }

    fn text(&self) -> String {
        let (a, b) = self.bytes.as_slices();
        let mut all = Vec::with_capacity(self.bytes.len());
        all.extend_from_slice(a);
        all.extend_from_slice(b);
        let text = String::from_utf8_lossy(&all);
        if self.dropped > 0 {
            // Start at a line boundary after the cut, when there is one.
            let start = text.find('\n').map_or(0, |i| i + 1);
            format!(
                "[… {} earlier bytes were dropped …]\n{}",
                self.dropped,
                &text[start..]
            )
        } else {
            text.into_owned()
        }
    }

    /// Bytes received so far (kept and dropped).
    fn total(&self) -> u64 {
        self.dropped + self.bytes.len() as u64
    }

    /// Up to `max` bytes received from `offset` on (clamped to what is
    /// kept), never ending inside a UTF-8 sequence unless the sequence is
    /// longer than `max`.
    fn since(&self, offset: u64, max: usize) -> OutputChunk {
        let total = self.total();
        let start = offset.clamp(self.dropped, total);
        let from = (start - self.dropped) as usize;
        let mut to = from + max.min(self.bytes.len() - from);
        if to < self.bytes.len() {
            // Back off to the start of a sequence the cut would split.
            let mut lead = to - 1;
            while lead > from && to - lead < 4 && (self.bytes[lead] & 0xC0) == 0x80 {
                lead -= 1;
            }
            let first = self.bytes[lead];
            let length = match first {
                0xF0.. => 4,
                0xE0.. => 3,
                0xC0.. => 2,
                _ => 1,
            };
            if lead > from && lead + length > to {
                to = lead;
            }
        }
        let bytes: Vec<u8> = self.bytes.range(from..to).copied().collect();
        OutputChunk {
            start,
            end: start + (to - from) as u64,
            skipped: start - offset.min(start),
            text: String::from_utf8_lossy(&bytes).into_owned(),
            total,
        }
    }

    fn tail(&self, bytes: usize) -> String {
        let skip = self.bytes.len().saturating_sub(bytes);
        let tail: Vec<u8> = self.bytes.iter().skip(skip).copied().collect();
        String::from_utf8_lossy(&tail).into_owned()
    }
}

#[derive(Debug)]
struct RunInner {
    state: RunState,
    stdout: ByteRing,
    stderr: ByteRing,
    problems: Vec<TaskProblem>,
    tests: Vec<TaskTest>,
    malformed: Vec<String>,
    /// Executables the tool reported building (newest last, bounded).
    artifacts: Vec<BuildArtifact>,
    /// Results not kept because of [`TaskLimits::max_items`].
    dropped_items: usize,
    /// Tests a listing task reported (Phase 3 026), bounded by
    /// [`ide_languages::testing::MAX_TEST_ITEMS`].
    discovered: Vec<ide_languages::testing::TestItem>,
    handle: Option<ide_process::ProcessHandle>,
    program: Option<PathBuf>,
    cwd: Option<PathBuf>,
    /// What it was started with, made safe to show.
    launch: Option<Arc<LaunchRecord>>,
    /// How an agent's run compared with what the person approved.
    agent: Option<AgentStart>,
    /// Files its build tool said it made.
    made: Vec<PathBuf>,
    /// The manifests of the packages it said it built.
    manifests: BTreeSet<PathBuf>,
    /// A message of the tool was too long to be read.
    cut: bool,
    /// The same and more, as they were when it said that they were done.
    done: Done,
    /// Applied proposals that were on disk when it started, and still when
    /// it ended.
    in_place: Vec<u64>,
    terminal: Option<TaskTerminal>,
    started: Option<Instant>,
    finished: Option<Instant>,
}

/// Shared between the UI side and the run's threads.
struct RunShared {
    id: RunId,
    config: TaskConfig,
    /// How many of the configuration's variables are its own; the ones
    /// after them are the project's.
    own_env: usize,
    provenance: Provenance,
    root: PathBuf,
    inner: Mutex<RunInner>,
    /// Set by cancel and by trust revocation; checked before spawning.
    cancel: AtomicBool,
    /// Trust was revoked (or the workspace closed): kill without grace.
    revoked: AtomicBool,
    /// The extension whose provider produced the run was disabled (its
    /// generation ended, EM-008): the run is cancelled and nothing it
    /// reports later is kept.
    disabled_by: Mutex<Option<String>>,
    parser: Mutex<Box<dyn OutputParser>>,
    limits: TaskLimits,
    /// A test listing or run (Phase 3 026): resolved with the provider's
    /// `resolve_tests` instead of `resolve_task`.
    tests: Option<ide_languages::testing::TestRequest>,
    /// Who answers for the run's process tree: an agent session's test
    /// runs (AG-013) start contained under its own supervisor (ADR 0102).
    holder: ide_process::Holder,
    /// An agent's build or test run: what the person approved (ADR 0118).
    agent: Option<AgentForm>,
    /// Record what the programs it builds were built from.
    records: Option<Records>,
    /// Proposals already applied when it was queued.
    applied: Vec<crate::applied_changes::AppliedChange>,
    /// Open documents with unsaved changes then, by their real paths.
    unsaved: Vec<PathBuf>,
    waker: Arc<dyn Fn() + Send + Sync>,
    /// [`TaskState::changed`].
    changed: Arc<AtomicBool>,
}

/// A run thread changed what the task panel shows: record it, then wake.
fn notify(run: &RunShared) {
    run.changed.store(true, Ordering::Release);
    (run.waker)();
}

impl fmt::Debug for RunShared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunShared")
            .field("id", &self.id)
            .field("task", &self.config.id)
            .finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Who produced a run's command and results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    Provider(ProviderId),
    Custom,
    /// A service, by the full id of its kind.
    Service(String),
}

impl fmt::Display for Provenance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Provenance::Provider(id) => write!(f, "provider {id}"),
            Provenance::Custom => f.write_str("custom command"),
            Provenance::Service(id) => write!(f, "service {id}"),
        }
    }
}

/// A run as the UI shows it.
#[derive(Debug, Clone)]
pub struct RunView {
    pub id: RunId,
    pub task: TaskId,
    pub label: String,
    pub action: TaskAction,
    pub state: RunState,
    pub provenance: Provenance,
    pub problems: Vec<TaskProblem>,
    pub tests: Vec<TaskTest>,
    /// Lines that looked like results but could not be read.
    pub malformed: Vec<String>,
    /// Executables the tool reported building, as the tool named them.
    pub artifacts: Vec<BuildArtifact>,
    pub dropped_items: usize,
    pub stdout_dropped: u64,
    pub stderr_dropped: u64,
    pub duration: Option<Duration>,
    /// The terminal the program runs in (its output is there).
    pub terminal: Option<crate::shared_ids::TerminalId>,
}

/// A read-only result for the AI host, with where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskResultSnapshot {
    pub run: RunId,
    pub task: String,
    pub action: TaskAction,
    pub provenance: String,
    pub workspace: PathBuf,
    /// The folder the task ran in, once started.
    pub cwd: Option<PathBuf>,
    pub state: String,
    pub problems: Vec<TaskProblem>,
    pub failed_tests: Vec<TestResult>,
    pub passed_tests: usize,
    pub skipped_tests: usize,
    /// The last few KiB of each stream, redacted.
    pub stdout_tail: String,
    pub stderr_tail: String,
}

impl TaskResultSnapshot {
    /// Plain-text rendering for a model prompt.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "Task: {} ({})\nSource: {}\nResult: {}\n",
            self.task,
            self.action.label(),
            self.provenance,
            self.state
        );
        if !self.problems.is_empty() {
            out.push_str("Problems:\n");
            for p in &self.problems {
                let d = &p.diagnostic;
                out.push_str(&format!(
                    "- {:?} {}:{}{}: {}\n",
                    d.severity,
                    d.path.display(),
                    d.line,
                    d.column.map(|c| format!(":{c}")).unwrap_or_default(),
                    d.message
                ));
            }
        }
        if !self.failed_tests.is_empty() || self.passed_tests > 0 {
            out.push_str(&format!(
                "Tests: {} passed, {} failed, {} skipped\n",
                self.passed_tests,
                self.failed_tests.len(),
                self.skipped_tests
            ));
            for t in &self.failed_tests {
                out.push_str(&format!(
                    "- FAILED {}{}\n",
                    t.name,
                    t.message
                        .as_deref()
                        .map(|m| format!(": {m}"))
                        .unwrap_or_default()
                ));
            }
        }
        if !self.stderr_tail.is_empty() {
            out.push_str("stderr (end):\n");
            out.push_str(&self.stderr_tail);
            out.push('\n');
        }
        if !self.stdout_tail.is_empty() {
            out.push_str("stdout (end):\n");
            out.push_str(&self.stdout_tail);
            out.push('\n');
        }
        out
    }
}

const SNAPSHOT_TAIL_BYTES: usize = 4 * 1024;
const SNAPSHOT_ITEMS: usize = 50;

/// Task configurations, runs and the queue of the open workspace.
pub(crate) struct TaskState {
    configs: Vec<TaskConfig>,
    runs: VecDeque<Arc<RunShared>>,
    queue: VecDeque<RunId>,
    supervisor: Supervisor,
    limits: TaskLimits,
    next_run: u64,
    next_custom: u64,
    /// Set by run threads when a run's state or output moved; the owner
    /// turns it into an `Invalidation::Tasks` in its `poll`.
    changed: Arc<AtomicBool>,
    /// Build artifacts over all runs, as last announced (the debugger
    /// view offers them as targets).
    artifacts_seen: usize,
    /// Provider restore runs (a CMake configure, `meson setup`, an
    /// install) whose success was already turned into a discovery request.
    restores_seen: Vec<RunId>,
    /// A provider restore run succeeded since the root last looked: what
    /// it wrote (often in a build folder nothing watches) can change the
    /// project model, so discovery runs again.
    restored: bool,
    /// What the programs built lately were built from (ADR 0118).
    records: Records,
}

/// Shared with the run threads.
pub(crate) type Records = Arc<Mutex<Vec<BuildRecord>>>;

impl fmt::Debug for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskState")
            .field("configs", &self.configs.len())
            .field("runs", &self.runs.len())
            .finish()
    }
}

impl TaskState {
    pub(crate) fn new(limits: TaskLimits, supervisor: Supervisor) -> Self {
        Self {
            configs: Vec::new(),
            runs: VecDeque::new(),
            queue: VecDeque::new(),
            supervisor,
            limits,
            next_run: 1,
            next_custom: 1,
            changed: Arc::new(AtomicBool::new(false)),
            artifacts_seen: 0,
            restores_seen: Vec::new(),
            restored: false,
            records: Records::default(),
        }
    }

    /// How agent run `id` compared with what was approved.
    pub(crate) fn agent_start(&self, id: RunId) -> Option<AgentStart> {
        lock(&self.run(id)?.inner).agent.clone()
    }

    /// The applied proposals run `id` had on disk from its start to its end.
    pub(crate) fn in_place(&self, id: RunId) -> Vec<u64> {
        self.run(id)
            .map_or_else(Vec::new, |r| lock(&r.inner).in_place.clone())
    }

    /// Active runs in `root` that build, test or run something, with who
    /// answers for them.
    pub(crate) fn building_in(&self, root: &Path) -> Vec<(RunId, ide_process::Holder, String)> {
        self.runs
            .iter()
            .filter(|r| r.root == root && lock(&r.inner).state.is_active())
            .filter(|r| !matches!(r.config.command, TaskCommand::Service { .. }))
            .map(|r| (r.id, r.holder, r.config.label.clone()))
            .collect()
    }

    /// The project a run belongs to, if any.
    /// A finished test task's results and listed tests (Phase 3 026):
    /// `None` while it runs or when it is gone.
    pub(crate) fn finished_tests(&self, id: RunId) -> Option<FinishedTests> {
        let shared = self.run(id)?;
        let inner = lock(&shared.inner);
        inner.finished?;
        Some(FinishedTests {
            state: inner.state.clone(),
            results: inner.tests.clone(),
            discovered: inner.discovered.clone(),
            dropped: inner.dropped_items,
            problems: inner.problems.len(),
            malformed: inner.malformed.len(),
            duration: inner
                .started
                .zip(inner.finished)
                .map(|(a, b)| b.saturating_duration_since(a)),
        })
    }

    /// Who answers for a run.
    pub(crate) fn run_holder(&self, id: RunId) -> Option<ide_process::Holder> {
        self.run(id).map(|shared| shared.holder)
    }

    pub(crate) fn run_project(&self, id: RunId) -> Option<String> {
        self.run(id)
            .and_then(|shared| shared.config.project.clone())
    }

    fn run(&self, id: RunId) -> Option<&Arc<RunShared>> {
        self.runs.iter().find(|r| r.id == id)
    }

    /// Whether the run is known and has not ended.
    pub(crate) fn is_active(&self, id: RunId) -> bool {
        self.run(id)
            .is_some_and(|r| lock(&r.inner).state.is_active())
    }

    pub(crate) fn running(&self) -> usize {
        self.runs
            .iter()
            .filter(|r| {
                matches!(
                    lock(&r.inner).state,
                    RunState::Starting | RunState::Running | RunState::Cancelling
                )
            })
            .count()
    }

    /// Drop the oldest finished runs beyond the history bound.
    fn trim_history(&mut self) {
        let mut finished = self
            .runs
            .iter()
            .filter(|r| !lock(&r.inner).state.is_active())
            .count();
        while finished > self.limits.history {
            let Some(pos) = self
                .runs
                .iter()
                .position(|r| !lock(&r.inner).state.is_active())
            else {
                break;
            };
            self.runs.remove(pos);
            finished -= 1;
        }
    }

    pub(crate) fn shutdown(&self, timeout: Duration) {
        for run in &self.runs {
            run.revoked.store(true, Ordering::SeqCst);
            run.cancel.store(true, Ordering::SeqCst);
        }
        self.supervisor.shutdown(timeout);
    }
}

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn task_supervisor(&self) -> ide_process::Supervisor {
        self.tasks.supervisor.clone()
    }

    // ---- configuration ----------------------------------------------------

    /// Tasks of the open workspace: provider tasks (after project
    /// discovery) followed by custom ones.
    pub fn task_configs(&self) -> &[TaskConfig] {
        &self.tasks.configs
    }

    pub fn task_config(&self, id: &TaskId) -> Option<&TaskConfig> {
        self.tasks.configs.iter().find(|c| &c.id == id)
    }

    /// Add a custom command; returns its id.
    pub fn add_custom_task(&mut self, mut config: TaskConfig) -> Result<TaskId, String> {
        if !config.is_custom() {
            return Err("only custom commands can be added".into());
        }
        check_config(&config, &self.tasks.limits)?;
        config.id = TaskId(format!("custom:{}", self.tasks.next_custom));
        self.tasks.next_custom += 1;
        let id = config.id.clone();
        self.tasks.configs.push(config);
        self.mark(Invalidation::Tasks);
        Ok(id)
    }

    /// Change a task's label, arguments, working directory or environment.
    /// A provider task keeps its provider command.
    pub fn update_task(&mut self, config: TaskConfig) -> Result<(), String> {
        check_config(&config, &self.tasks.limits)?;
        let existing = self
            .tasks
            .configs
            .iter_mut()
            .find(|c| c.id == config.id)
            .ok_or("the task no longer exists")?;
        if existing.is_custom() != config.is_custom()
            || (!config.is_custom() && existing.command != config.command)
        {
            return Err("a provider task's command cannot be replaced".into());
        }
        *existing = config;
        self.mark(Invalidation::Tasks);
        Ok(())
    }

    pub fn remove_custom_task(&mut self, id: &TaskId) -> Result<(), String> {
        let pos = self
            .tasks
            .configs
            .iter()
            .position(|c| &c.id == id && c.is_custom())
            .ok_or("only custom commands can be removed")?;
        self.tasks.configs.remove(pos);
        self.mark(Invalidation::Tasks);
        Ok(())
    }

    /// Bring provider tasks in line with the latest discovery, keeping the
    /// user's adjustments to tasks that still exist.
    pub(crate) fn sync_provider_tasks(&mut self) {
        let ProjectsState::Ready(report) = &self.projects else {
            return;
        };
        // Most discoveries find the tasks there are already.
        let (configs, tasks) = (&self.tasks.configs, &report.tasks);
        let same = configs.len() >= tasks.len()
            && configs.iter().zip(tasks).all(|(c, t)| c.is_of(t))
            && configs[tasks.len()..].iter().all(TaskConfig::is_custom);
        if !same {
            let discovered = tasks.iter().map(TaskConfig::from_descriptor).collect();
            self.replace_provider_tasks(discovered);
        }
        self.tests_projects_changed();
        self.dependencies_projects_changed();
    }

    fn replace_provider_tasks(&mut self, discovered: Vec<TaskConfig>) {
        let old = std::mem::take(&mut self.tasks.configs);
        // The first of an id counts, as in a search from the front.
        let mut known: HashMap<&TaskId, &TaskConfig> = HashMap::with_capacity(old.len());
        for c in &old {
            known.entry(&c.id).or_insert(c);
        }
        let mut configs: Vec<TaskConfig> = discovered
            .into_iter()
            .map(|fresh| {
                known
                    .get(&fresh.id)
                    .map(|&c| TaskConfig {
                        label: fresh.label.clone(),
                        action: fresh.action,
                        target: fresh.target.clone(),
                        command: fresh.command.clone(),
                        ..c.clone()
                    })
                    .unwrap_or(fresh)
            })
            .collect();
        configs.extend(old.into_iter().filter(TaskConfig::is_custom));
        self.tasks.configs = configs;
        self.mark(Invalidation::Tasks);
    }

    // ---- running ----------------------------------------------------------

    /// Queue `task`. Needs workspace execution trust now and again when the
    /// process starts.
    pub fn run_task(&mut self, task: &TaskId) -> Result<RunId, String> {
        let config = self
            .task_config(task)
            .cloned()
            .ok_or_else(|| format!("unknown task `{task}`"))?;
        self.run_task_config(config)
    }

    /// Queue a task that is not in the task list (a run configuration's
    /// step), with the same checks as [`Ide::run_task`].
    pub(crate) fn run_task_config(&mut self, config: TaskConfig) -> Result<RunId, String> {
        self.run_task_config_in(config, None)
    }

    /// [`Ide::run_task_config`] with a custom command run in, and relative
    /// to, the open folder `folder` (a run configuration's own folder)
    /// instead of the first one.
    pub(crate) fn run_task_config_in(
        &mut self,
        config: TaskConfig,
        folder: Option<&Path>,
    ) -> Result<RunId, String> {
        self.run_task_config_held(config, folder, ide_process::Holder::Person)
    }

    /// [`Ide::run_task_config_in`] for `holder`: an agent session's
    /// profile (AG-014) starts contained under its supervisor.
    pub(crate) fn run_task_config_held(
        &mut self,
        config: TaskConfig,
        folder: Option<&Path>,
        holder: ide_process::Holder,
    ) -> Result<RunId, String> {
        self.queue_task(config, folder, None, holder, None)
    }

    /// Queue an agent's build (ADR 0118): started only if it is still what
    /// the person approved.
    pub(crate) fn run_agent_build(
        &mut self,
        config: TaskConfig,
        holder: ide_process::Holder,
        form: AgentForm,
    ) -> Result<RunId, String> {
        self.queue_task(config, None, None, holder, Some(form))
    }

    /// Queue a test listing or run of `project` (Phase 3 026) as a task,
    /// with every check a task has.
    pub(crate) fn run_tests_task(
        &mut self,
        project: &str,
        label: String,
        request: ide_languages::testing::TestRequest,
        holder: ide_process::Holder,
    ) -> Result<RunId, String> {
        let config = self.tests_task(project, label)?;
        // An agent's run is held to the build definition the person
        // approved with the charter (ADR 0118).
        let form = match holder {
            ide_process::Holder::AgentSession(session) => {
                Some(self.agent_tests_form(ide_contracts::wire::AgentSessionId(session), project)?)
            }
            ide_process::Holder::Person => None,
        };
        self.queue_task(config, None, Some(request), holder, form)
    }

    /// The task of `project`'s test runs.
    pub(crate) fn tests_task(&self, project: &str, label: String) -> Result<TaskConfig, String> {
        let provider = self
            .tests_provider_of(project)
            .ok_or_else(|| "this project has no tests provider".to_string())?;
        Ok(TaskConfig {
            id: TaskId(format!("tests:{project}")),
            label,
            action: TaskAction::Test,
            project: Some(project.to_owned()),
            target: None,
            command: TaskCommand::Provider {
                provider: provider.id().clone(),
                project: project.to_owned(),
                task: "tests".into(),
            },
            extra_args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            configuration: None,
            terminal: false,
            problems: None,
        })
    }

    /// The tasks provider id of `project`'s language.
    pub(crate) fn tasks_provider_id_of(&self, project: &str) -> Option<ProviderId> {
        let project = self.project(project)?;
        self.languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Tasks))
            .cloned()
    }

    /// The tests provider of `project`'s language, if it has the role.
    pub(crate) fn tests_provider_of(&self, project: &str) -> Option<Arc<dyn LanguageProvider>> {
        self.tests_provider_for(self.project(project)?)
    }

    /// The same, for a project at hand: nothing is looked up by its id.
    pub(crate) fn tests_provider_for(
        &self,
        project: &ProjectDescriptor,
    ) -> Option<Arc<dyn LanguageProvider>> {
        self.languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Tests))
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.roles().contains(&ProviderRole::Tests))
            .cloned()
    }

    fn queue_task(
        &mut self,
        mut config: TaskConfig,
        folder: Option<&Path>,
        tests: Option<ide_languages::testing::TestRequest>,
        holder: ide_process::Holder,
        agent: Option<AgentForm>,
    ) -> Result<RunId, String> {
        if holder != ide_process::Holder::Person {
            self.apply_agent_limits();
        }
        // A project's task runs in (and is authorised by) the root that owns
        // the project; a custom task is relative to the folder it was given,
        // else the primary root.
        let home = match folder {
            Some(folder) if config.is_of_folder() => self
                .owner_root(folder)
                .filter(|r| r.root() == folder)
                .map(|r| r.root().to_path_buf())
                .ok_or_else(|| format!("{} is not an open folder", folder.display()))?,
            _ => self.task_home(&config).ok_or("no workspace is open")?,
        };
        self.target_ready(&home).map_err(|e| e.to_string())?;
        if holder == ide_process::Holder::Person && !config.is_service() {
            self.agent_build_in_the_way(&home, holder)?;
        }
        let authorization = self.authorize_in(Permission::WorkspaceExecution, &home)?;
        if self.tasks.queue.len() >= self.tasks.limits.max_queued {
            return Err(format!(
                "{} tasks are already waiting; cancel one or wait",
                self.tasks.queue.len()
            ));
        }
        // A provider task needs its toolchain; say what is missing instead
        // of letting the tool fail with its own message.
        if let Some(project) = &config.project
            && let Some(Ok(ToolchainStatus::Missing { guidance, .. })) =
                self.toolchain_status(project)
        {
            return Err(guidance);
        }
        // Refuse early where the scope is known (the project, or the
        // configured working folder); the launch checks the final one.
        let scope = match (&config.project, &config.cwd) {
            (_, Some(rel)) => relative_inside(rel).map(|rel| authorization.root.join(rel)),
            (Some(project), None) => self.fresh_project(project).map(|p| p.root.clone()),
            (None, None) => Some(authorization.root.clone()),
        };
        if let Some(scope) = scope {
            self.authorize_scope(Permission::WorkspaceExecution, &scope)?;
        }
        // The person's variables for the project (P4-037), whoever asked
        // for the task; the task's own win.
        let project = config.project.clone();
        let own_env = config.env.len();
        self.add_project_env(project.as_deref(), &mut config.env)?;
        let provenance = match &config.command {
            TaskCommand::Provider { provider, .. } => Provenance::Provider(provider.clone()),
            TaskCommand::Custom { .. } => Provenance::Custom,
            TaskCommand::Service { service, .. } => Provenance::Service(service.clone()),
        };
        let id = RunId(self.tasks.next_run);
        self.tasks.next_run += 1;
        let title = config.label.clone();
        let limits = self.tasks.limits.clone();
        let run = Arc::new(RunShared {
            id,
            config,
            own_env,
            provenance,
            root: authorization.root.clone(),
            inner: Mutex::new(RunInner {
                state: RunState::Queued,
                stdout: ByteRing::new(limits.output_bytes),
                stderr: ByteRing::new(limits.output_bytes),
                problems: Vec::new(),
                tests: Vec::new(),
                malformed: Vec::new(),
                artifacts: Vec::new(),
                dropped_items: 0,
                discovered: Vec::new(),
                handle: None,
                program: None,
                cwd: None,
                launch: None,
                agent: None,
                made: Vec::new(),
                manifests: BTreeSet::new(),
                cut: false,
                done: Done::default(),
                in_place: Vec::new(),
                terminal: None,
                started: None,
                finished: None,
            }),
            cancel: AtomicBool::new(false),
            revoked: AtomicBool::new(false),
            disabled_by: Mutex::new(None),
            parser: Mutex::new(Box::new(RawOutput)),
            limits,
            tests,
            holder,
            agent,
            records: self
                .agent_session_live()
                .then(|| Arc::clone(&self.tasks.records)),
            applied: self.proposals.applied_changes(),
            unsaved: if self.agent_session_live() {
                self.documents()
                    .filter(|d| d.is_dirty())
                    .filter_map(|d| crate::workspace::canonicalize(&d.path).ok())
                    .collect()
            } else {
                Vec::new()
            },
            waker: Arc::clone(&self.waker),
            changed: Arc::clone(&self.tasks.changed),
        });
        self.mark(Invalidation::Tasks);
        self.tasks.runs.push_back(run);
        self.tasks.queue.push_back(id);
        self.start_queued_tasks();
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("tasks"),
            title,
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.target = Some(crate::notifications::NotificationTarget::View(
            "tasks".into(),
        ));
        spec.awaited = true;
        self.notify_operation(spec, Some(crate::notifications::Operation::Task(id)));
        Ok(id)
    }

    /// The root folder a task belongs to.
    fn task_home(&self, config: &TaskConfig) -> Option<PathBuf> {
        let project_root = config
            .project
            .as_ref()
            .and_then(|project| self.fresh_project(project).map(|p| p.root.clone()));
        match project_root {
            Some(root) => self.owner_root(&root).map(|r| r.root().to_path_buf()),
            None => self.workspace().map(|w| w.root().to_path_buf()),
        }
    }

    /// What Build or Test starts for the active file: the only task that
    /// fits, or the one chosen before; otherwise the person is asked.
    /// Tasks of the innermost project containing `file` and the folder's own
    /// fit; without such a project, every task of `action` does.
    pub fn task_for_action(
        &mut self,
        action: TaskAction,
        file: Option<&std::path::Path>,
    ) -> ActionTask {
        let (owner, fitting) = self.fitting_tasks(action, file);
        match fitting.as_slice() {
            [] => ActionTask::None,
            [only] => ActionTask::Run(only.clone()),
            _ => {
                let chosen = self.chosen_task(owner.as_deref(), action.label());
                match chosen.and_then(|c| fitting.iter().find(|t| t.0 == c)) {
                    Some(task) => ActionTask::Run(task.clone()),
                    None => ActionTask::Choose(fitting),
                }
            }
        }
    }

    /// Every task Build or Test could start for `file`, to choose from.
    pub fn tasks_for_action(
        &self,
        action: TaskAction,
        file: Option<&std::path::Path>,
    ) -> Vec<TaskId> {
        self.fitting_tasks(action, file).1
    }

    /// Keep `task` as what `action` starts for `file`'s project from now
    /// on. Kept privately for this workspace, never in it.
    pub fn choose_action_task(
        &mut self,
        action: TaskAction,
        file: Option<&std::path::Path>,
        task: &TaskId,
    ) -> Result<(), String> {
        let (owner, fitting) = self.fitting_tasks(action, file);
        if !fitting.contains(task) {
            return Err(format!(
                "this task is not one {} can start here",
                action.label()
            ));
        }
        self.remember_chosen_task(owner.as_deref(), action.label(), &task.0);
        Ok(())
    }

    /// The project whose tasks count for `file` (when it has any of
    /// `action`), and the tasks that fit, in their order.
    fn fitting_tasks(
        &self,
        action: TaskAction,
        file: Option<&std::path::Path>,
    ) -> (Option<String>, Vec<TaskId>) {
        let of_action = || self.tasks.configs.iter().filter(|c| c.action == action);
        // While a manifest change re-runs discovery the previous report
        // still says which project owns the file; the run itself waits for
        // the new report before it starts.
        let owner = file
            .and_then(|file| self.project_context_for(file).map(|p| p.id.clone()))
            .filter(|o| of_action().any(|c| c.project.as_deref() == Some(o)));
        let fitting = of_action()
            .filter(|c| owner.is_none() || c.project.is_none() || c.project == owner)
            .map(|c| c.id.clone())
            .collect();
        (owner, fitting)
    }

    /// Run the first task of `action` (for frontends that cannot ask).
    pub fn run_task_action(&mut self, action: TaskAction) -> Result<RunId, String> {
        self.run_task_action_for(action, None)
    }

    /// Like [`Ide::run_task_action`], but in a workspace with several
    /// projects the task of the innermost discovered project containing
    /// `file` (the active file) wins over the first configured one.
    pub fn run_task_action_for(
        &mut self,
        action: TaskAction,
        file: Option<&std::path::Path>,
    ) -> Result<RunId, String> {
        let id = match self.task_for_action(action, file) {
            ActionTask::Run(id) => id,
            // The project's own before the folder's.
            ActionTask::Choose(ids) => ids
                .iter()
                .find(|id| self.task_config(id).is_some_and(|c| c.project.is_some()))
                .or(ids.first())
                .cloned()
                .expect("several to choose from"),
            ActionTask::None => {
                return Err(format!(
                    "no {} task is configured",
                    action.label().to_lowercase()
                ));
            }
        };
        self.run_task(&id)
    }

    /// Cancel a run: a queued run is dropped, a running one is asked to stop
    /// and its whole process tree is killed after the grace period.
    pub fn cancel_task(&mut self, run: RunId) {
        self.mark(Invalidation::Tasks);
        self.tasks.queue.retain(|r| *r != run);
        let Some(shared) = self.tasks.run(run).cloned() else {
            return;
        };
        shared.cancel.store(true, Ordering::SeqCst);
        let mut inner = lock(&shared.inner);
        match inner.state {
            RunState::Queued => {
                inner.state = RunState::Cancelled;
                inner.finished = Some(Instant::now());
            }
            RunState::Starting | RunState::Running => {
                inner.state = RunState::Cancelling;
                if let Some(handle) = &inner.handle {
                    handle.terminate(shared.limits.cancel_grace);
                }
            }
            _ => {}
        }
    }

    /// Cancel the live runs whose provider is one of `providers` because
    /// `extension` is being disabled (EM-008): later results are dropped.
    /// Returns how many were asked to stop.
    pub(crate) fn tasks_cancel_owned(
        &mut self,
        extension: &str,
        providers: &BTreeSet<String>,
    ) -> usize {
        let owned: Vec<RunId> = self
            .tasks
            .runs
            .iter()
            .filter(|r| {
                matches!(&r.provenance, Provenance::Provider(p) if providers.contains(p.as_str()))
                    && lock(&r.inner).state.is_active()
            })
            .map(|r| r.id)
            .collect();
        for id in &owned {
            if let Some(run) = self.tasks.run(*id) {
                *lock(&run.disabled_by) = Some(extension.to_owned());
            }
            self.cancel_task(*id);
        }
        owned.len()
    }

    /// Runs cancelled for `extension`'s disable that are still ending.
    pub(crate) fn tasks_owned_live(&self, extension: &str) -> usize {
        self.tasks
            .runs
            .iter()
            .filter(|r| {
                lock(&r.disabled_by).as_deref() == Some(extension)
                    && lock(&r.inner).state.is_active()
            })
            .count()
    }

    /// Provider task configurations depend on discovery over every root:
    /// drop them until discovery runs again. Custom tasks stay.
    pub(crate) fn reset_task_configs(&mut self) {
        self.mark(Invalidation::Tasks);
        self.tasks.configs.retain(TaskConfig::is_custom);
    }

    /// Start queued runs while there is capacity. Called from `poll`.
    pub(crate) fn start_queued_tasks(&mut self) {
        if !self.tasks.queue.is_empty() {
            self.mark(Invalidation::Tasks);
        }
        while self.tasks.running() < self.tasks.limits.max_running {
            let Some(id) = self.tasks.queue.pop_front() else {
                break;
            };
            let Some(run) = self.tasks.run(id).cloned() else {
                continue;
            };
            // A manifest change (for example the lock file a build writes)
            // re-runs project discovery. A provider task waits for the new
            // report instead of failing against a missing one.
            if matches!(run.config.command, TaskCommand::Provider { .. })
                && !matches!(self.projects, ProjectsState::Ready(_))
            {
                if matches!(
                    self.projects,
                    ProjectsState::NotRequested | ProjectsState::Failed(_)
                ) {
                    let _ = self.request_projects();
                }
                if matches!(self.projects, ProjectsState::Discovering) {
                    self.tasks.queue.push_front(id);
                    break;
                }
            }
            // Re-check trust at start, not only when queued.
            let authorized = self
                .authorize_in(Permission::WorkspaceExecution, &run.root)
                .ok()
                .filter(|a| a.root == run.root);
            if authorized.is_none() {
                let mut inner = lock(&run.inner);
                inner.state =
                    RunState::Failed("this folder is restricted; trust it to run its tools".into());
                inner.finished = Some(Instant::now());
                continue;
            }
            let provider = match &run.config.command {
                TaskCommand::Provider {
                    provider, project, ..
                } => {
                    let found = self.providers.get(provider).cloned();
                    let project = match &self.projects {
                        ProjectsState::Ready(report) => {
                            report.projects.iter().find(|p| &p.id == project).cloned()
                        }
                        _ => None,
                    };
                    match (found, project) {
                        (Some(p), Some(project)) => Some((p, project)),
                        _ => {
                            let mut inner = lock(&run.inner);
                            inner.state = RunState::Failed(
                                "the task's provider or project is no longer available".into(),
                            );
                            inner.finished = Some(Instant::now());
                            continue;
                        }
                    }
                }
                TaskCommand::Custom { .. } | TaskCommand::Service { .. } => None,
            };
            lock(&run.inner).state = RunState::Starting;
            let supervisor = self.tasks.supervisor.clone();
            let (path_var, homes) = self.resolved_environment(provider.as_ref().map(|(_, p)| p));
            let Some(scope) = self.scope_check_for(Permission::WorkspaceExecution, &run.root)
            else {
                continue;
            };
            let spawned = std::thread::Builder::new()
                .name("task-launch".into())
                .spawn(move || launch(&run, provider, &supervisor, path_var, homes, &scope));
            if let Err(err) = spawned {
                log::error!("could not start task thread: {err}");
            }
        }
        self.tasks.trim_history();
    }

    /// The explicit environment from resolved installations (shown by
    /// [`Ide::task_environment`] before anything runs).
    fn resolved_environment(&self, project: Option<&ProjectDescriptor>) -> LaunchEnvironment {
        let environment = self.task_environment(project);
        (environment.path_value(), environment.homes)
    }

    /// Find out on a thread of its own what an agent's build or test run
    /// `config` would run, without running it.
    pub(crate) fn read_agent_plan(
        &mut self,
        mut config: TaskConfig,
        kind: AgentKind,
        key: std::hash::RandomState,
    ) -> Result<Arc<Reading>, String> {
        let TaskCommand::Provider {
            provider, project, ..
        } = &config.command
        else {
            return Err("only a project's own build can be approved".into());
        };
        // The last known project will do while discovery runs again (a
        // build that writes a lock file starts that): nothing is run here,
        // and the start waits for the new report and compares with this.
        let project = self
            .project(project)
            .cloned()
            .ok_or("the project is no longer available")?;
        let provider = self
            .providers
            .get(provider)
            .cloned()
            .ok_or("the project's build tool is no longer available")?;
        let home = self.task_home(&config).ok_or("no workspace is open")?;
        self.authorize_in(Permission::WorkspaceExecution, &home)?;
        self.authorize_scope(Permission::WorkspaceExecution, &project.root)?;
        self.add_project_env(Some(&project.id), &mut config.env)?;
        let (path_var, homes) = self.resolved_environment(Some(&project));
        let reading = Arc::new(Reading::default());
        let slot = Arc::clone(&reading);
        let waker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name("agent-build-plan".into())
            .spawn(move || {
                let asked = Preparing {
                    config: &config,
                    root: &home,
                    tests: None,
                    holder: ide_process::Holder::Person,
                    run: 0,
                    agent: Some(&kind),
                };
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let prepared = prepare(&asked, Some((provider, project)), path_var, homes)?;
                    AgentPlan::of(&prepared, &home, &key).map(Arc::new)
                }))
                .unwrap_or_else(|_| Err("the build could not be read".into()));
                slot.fill(found);
                waker();
            })
            .map_err(|e| format!("could not start a thread: {e}"))?;
        Ok(reading)
    }

    /// Look at `program` of `project` on a thread of its own.
    pub(crate) fn look_at_program(&self, project: &str, program: &Path) -> Arc<Looking> {
        let provider = self
            .tasks_provider_id_of(project)
            .and_then(|id| self.providers.get(&id).cloned());
        let records = Arc::clone(&self.tasks.records);
        let program = program.to_path_buf();
        let looking = Arc::new(Looking::default());
        let slot = Arc::clone(&looking);
        let waker = Arc::clone(&self.waker);
        let spawned = std::thread::Builder::new()
            .name("program-check".into())
            .spawn(move || {
                let record = lock(&records)
                    .iter()
                    .find(|r| r.program == program)
                    .cloned();
                slot.fill(crate::build_records::check(
                    record.as_ref(),
                    provider.as_deref(),
                    &program,
                ));
                waker();
            });
        if let Err(err) = spawned {
            log::error!("could not start a thread: {err}");
            looking.fill(ProgramCheck::unknown("Sorite could not look at it"));
        }
        looking
    }

    /// Why the build of an agent `run` ended without building, where its
    /// tool says so.
    pub(crate) fn agent_build_blocked(&self, run: RunId, project: &str) -> Option<BuildBlocked> {
        let errors = self.task_output(run, OutputStream::Stderr)?;
        let provider = self.tasks_provider_id_of(project)?;
        self.providers.get(&provider)?.build_blocked(&errors)
    }

    /// How agent run `run` compared with what was approved.
    pub(crate) fn agent_start(&self, run: RunId) -> Option<AgentStart> {
        self.tasks.agent_start(run)
    }

    /// The applied proposals `run` had on disk from its start to its end.
    pub(crate) fn task_in_place(&self, run: RunId) -> Vec<u64> {
        self.tasks.in_place(run)
    }

    pub(crate) fn task_active(&self, run: RunId) -> bool {
        self.tasks.is_active(run)
    }

    pub(crate) fn tasks_building_in(
        &self,
        root: &Path,
    ) -> Vec<(RunId, ide_process::Holder, String)> {
        self.tasks.building_in(root)
    }

    pub(crate) fn forget_build_records(&self) {
        lock(&self.tasks.records).clear();
    }

    // ---- results ----------------------------------------------------------

    /// Runs, oldest first.
    pub fn task_runs(&self) -> Vec<RunView> {
        self.tasks.runs.iter().map(|r| view(r)).collect()
    }

    /// Runs that have not ended, oldest first: what the toolbar asks for
    /// each picture. [`Ide::task_runs`] copies every problem and test.
    pub fn active_task_runs(&self) -> Vec<(RunId, TaskId)> {
        let active = |r: &&Arc<RunShared>| lock(&r.inner).state.is_active();
        let runs = self.tasks.runs.iter().filter(active);
        runs.map(|r| (r.id, r.config.id.clone())).collect()
    }

    pub fn task_run(&self, run: RunId) -> Option<RunView> {
        self.tasks.run(run).map(|r| view(r))
    }

    /// What a task was started with; `None` before it starts. Secrets are
    /// not in it.
    pub fn task_launch(&self, run: RunId) -> Option<Arc<LaunchRecord>> {
        lock(&self.tasks.run(run)?.inner).launch.clone()
    }

    /// The toolchain a discovered project would use: found (with the
    /// version it selects, such as the .NET SDK `global.json` picks) or
    /// missing (with setup guidance). Reads files only; runs nothing.
    pub fn toolchain_status(&self, project: &str) -> Option<Result<ToolchainStatus, String>> {
        let descriptor = self.fresh_project(project)?;
        let provider = self
            .languages
            .get(&descriptor.language)
            .and_then(|l| l.providers.get(ProviderRole::Toolchain))
            .and_then(|id| self.providers.get(id))?;
        let request = ToolchainRequest {
            project: Some(descriptor.clone()),
            tools: self.resolved_tools(&descriptor.language, Some(descriptor)),
        };
        Some(
            provider
                .discover_toolchain(&request, &CancelToken::new())
                .map_err(|e| e.to_string()),
        )
    }

    /// A debugger launch plan for an executable that `run` reported
    /// building. The program path is the tool's own artifact path, never a
    /// guess; the provider checks it exists and finds the user's adapter.
    /// Needs workspace execution trust.
    pub fn debug_launch_plan(
        &self,
        run: RunId,
        target: &str,
        args: Vec<String>,
    ) -> Result<LaunchPlan, String> {
        self.debug_launch_plan_with(
            run,
            target,
            crate::debug_requests::LaunchOptions {
                args,
                ..Default::default()
            },
        )
    }

    /// [`Ide::debug_launch_plan`] with a run configuration's options.
    pub(crate) fn debug_launch_plan_with(
        &self,
        run: RunId,
        target: &str,
        options: crate::debug_requests::LaunchOptions,
    ) -> Result<LaunchPlan, String> {
        self.authorize(Permission::WorkspaceExecution)?;
        let shared = self.tasks.run(run).ok_or("that task run is gone")?;
        let artifact = {
            let inner = lock(&shared.inner);
            inner
                .artifacts
                .iter()
                .rev()
                .find(|a| a.target == target && !a.test)
                .or_else(|| inner.artifacts.iter().rev().find(|a| a.target == target))
                .cloned()
        }
        .ok_or_else(|| {
            format!(
                "`{}` did not build an executable named `{target}`",
                shared.config.label
            )
        })?;
        let project = shared
            .config
            .project
            .as_deref()
            // While discovery re-runs after a manifest change (a build
            // writes `Cargo.lock`, for example), the previous report still
            // names the project.
            .and_then(|id| self.project(id))
            .ok_or("the task has no discovered project to debug")?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        options_supported(provider.as_ref(), &options)?;
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: artifact.target.clone(),
            project: Some(project.id.clone()),
            request: DebugRequest::Launch {
                program: artifact.executable.clone(),
                args: options.args,
            },
            env: options.env,
            cwd: options.cwd,
            adapter: options.adapter,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// The innermost discovered project containing `file` whose debug
    /// provider launches single source files
    /// ([`LanguageProvider::debugs_single_files`]), so the file itself can
    /// be offered as a debug target.
    pub fn single_file_debug_project(&self, file: &Path) -> Option<&ProjectDescriptor> {
        let model = self.project_model.model();
        if model.freshness != crate::project_model::Freshness::Ready {
            return None;
        }
        model
            .projects
            .iter()
            .map(|p| &p.descriptor)
            .filter(|p| file.starts_with(&p.root))
            .filter(|p| {
                self.languages
                    .get(&p.language)
                    .and_then(|l| l.providers.get(ProviderRole::Debug))
                    .and_then(|id| self.providers.get(id))
                    .is_some_and(|provider| provider.debugs_single_files())
            })
            .max_by_key(|p| p.root.components().count())
    }

    /// A debugger launch plan for a source program in the workspace (for
    /// languages that run sources directly, such as a Python script), with
    /// the project's selected toolchain. Needs workspace execution trust.
    pub fn debug_launch_plan_for_program(
        &self,
        project: &str,
        program: &Path,
        args: Vec<String>,
    ) -> Result<LaunchPlan, String> {
        self.debug_launch_plan_for_program_with(
            project,
            program,
            crate::debug_requests::LaunchOptions {
                args,
                ..Default::default()
            },
        )
    }

    /// [`Ide::debug_launch_plan_for_program`] with a run configuration's
    /// options.
    pub(crate) fn debug_launch_plan_for_program_with(
        &self,
        project: &str,
        program: &Path,
        options: crate::debug_requests::LaunchOptions,
    ) -> Result<LaunchPlan, String> {
        let mut options = options;
        let program = if let Some(built) = options.built.take() {
            // In the agent run's own folder. The permission is that of the
            // folder it was built from.
            let root = self.project(project).map(|p| p.root.clone());
            let owner = root
                .as_deref()
                .and_then(|r| self.owner_root(r))
                .map(|r| r.root().to_path_buf())
                .ok_or("the project is outside the open folders")?;
            self.authorize_in(Permission::WorkspaceExecution, &owner)?;
            if !built.is_file() {
                return Err("the agent's build left no program; build it again".into());
            }
            // Not in the folder the build tool takes its results from.
            let usual = program.parent().filter(|p| {
                crate::workspace::canonicalize(p).is_ok_and(|p| p.is_dir() && p.starts_with(&owner))
            });
            options.cwd = options.cwd.or(usual.map(Path::to_path_buf)).or(root);
            built
        } else {
            let owner = crate::workspace::canonicalize(program)
                .ok()
                .and_then(|p| self.owner_root(&p).map(|r| r.root().to_path_buf()))
                .ok_or("the program must be a file inside the open folders")?;
            let authorization = self.authorize_in(Permission::WorkspaceExecution, &owner)?;
            inside(&authorization.root, &authorization.root, program)
                .filter(|p| p.is_file())
                .ok_or("the program must be a file inside the open folder")?
        };
        if self.project_model().projects.is_empty() && self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet".into());
        }
        let project = self
            .project(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        options_supported(provider.as_ref(), &options)?;
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: program
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            project: Some(project.id.clone()),
            request: DebugRequest::Launch {
                program,
                args: options.args,
            },
            env: options.env,
            cwd: options.cwd,
            adapter: options.adapter,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// A debugger plan to run `module` of `project` by name (Python's
    /// `python -m`, contract 3.24), from the project's folder unless the
    /// options name another. A provider older than 3.24, or whose
    /// language has no module launch, refuses.
    pub(crate) fn debug_launch_plan_for_module(
        &self,
        project: &str,
        module: &str,
        mut options: crate::debug_requests::LaunchOptions,
    ) -> Result<LaunchPlan, String> {
        if !DebugRequest::valid_module(module) {
            return Err(format!("`{module}` is not a module name"));
        }
        if self.project_model().projects.is_empty() && self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet".into());
        }
        let project = self
            .project(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        let owner = self
            .owner_root(&project.root)
            .map(|r| r.root().to_path_buf())
            .ok_or("the project is outside the open folders")?;
        self.authorize_in(Permission::WorkspaceExecution, &owner)?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        if provider.contract() < ide_contracts::ContractVersion::new(3, 24) {
            return Err(format!(
                "the debugger of {} cannot start a module (it was written for provider contract {})",
                provider.id(),
                provider.contract()
            ));
        }
        options.cwd.get_or_insert_with(|| project.root.clone());
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: module.to_owned(),
            project: Some(project.id.clone()),
            request: DebugRequest::Module {
                module: module.to_owned(),
                args: options.args,
            },
            env: options.env,
            cwd: options.cwd,
            adapter: options.adapter,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// Tasks that may run at once.
    pub(crate) fn max_running_tasks(&self) -> usize {
        self.tasks.limits.max_running
    }

    /// A debugger plan to attach to process `process` with the debug
    /// provider of `project`. Needs workspace execution trust.
    pub fn debug_attach_plan(&self, project: &str, process: u32) -> Result<LaunchPlan, String> {
        self.debug_attach_plan_with(project, process, None)
    }

    pub(crate) fn debug_attach_plan_with(
        &self,
        project: &str,
        process: u32,
        adapter: Option<String>,
    ) -> Result<LaunchPlan, String> {
        if self.project_model().projects.is_empty() && self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet".into());
        }
        let project = self
            .project(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        let owner = self
            .owner_root(&project.root)
            .map(|r| r.root().to_path_buf())
            .ok_or("the project is outside the open folders")?;
        self.authorize_in(Permission::WorkspaceExecution, &owner)?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: format!("process {process}"),
            project: Some(project.id.clone()),
            request: DebugRequest::Attach {
                process_id: process,
            },
            env: Default::default(),
            cwd: None,
            adapter,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// A debugger plan to attach, with the debug provider of `project`,
    /// to a program listening for a debugger at `endpoint` (`host:port`,
    /// loopback only; P4-026). Needs workspace execution trust.
    pub fn debug_endpoint_plan(&self, project: &str, endpoint: &str) -> Result<LaunchPlan, String> {
        let (host, port) = crate::attach::parse_endpoint(endpoint)?;
        if self.project_model().projects.is_empty() && self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet".into());
        }
        let project = self
            .project(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        let owner = self
            .owner_root(&project.root)
            .map(|r| r.root().to_path_buf())
            .ok_or("the project is outside the open folders")?;
        self.authorize_in(Permission::WorkspaceExecution, &owner)?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        if provider.contract() < ide_contracts::ContractVersion::new(3, 26) {
            return Err(format!(
                "the debugger of {} cannot attach to an endpoint (it was written for provider contract {})",
                provider.id(),
                provider.contract()
            ));
        }
        crate::attach::check_endpoint(&host, port)?;
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: format!("{host}:{port}"),
            project: Some(project.id.clone()),
            request: DebugRequest::Connect { host, port },
            env: Default::default(),
            cwd: None,
            adapter: None,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// A debugger plan to open the page `url` of this computer in a
    /// browser with the debug provider of `project` (P4-037). Needs
    /// workspace execution trust.
    pub(crate) fn debug_page_plan(
        &self,
        project: &str,
        url: &str,
        root: &Path,
        profile: &Path,
    ) -> Result<LaunchPlan, String> {
        crate::run_pages::local_page(url)?;
        if self.project_model().projects.is_empty() && self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet".into());
        }
        let project = self
            .project(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        let owner = self
            .owner_root(&project.root)
            .map(|r| r.root().to_path_buf())
            .ok_or("the project is outside the open folders")?;
        self.authorize_in(Permission::WorkspaceExecution, &owner)?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Debug))
            .and_then(|id| self.providers.get(id))
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        if provider.contract() < ide_contracts::ContractVersion::new(3, 43) {
            return Err(format!(
                "the debugger of {} cannot debug a page (it was written for provider contract {})",
                provider.id(),
                provider.contract()
            ));
        }
        let config = DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: url.to_owned(),
            project: Some(project.id.clone()),
            request: DebugRequest::Page {
                url: url.to_owned(),
                root: root.to_path_buf(),
                profile: profile.to_path_buf(),
            },
            env: Default::default(),
            cwd: None,
            adapter: None,
        };
        provider.debug_plan(&config).map_err(|e| e.to_string())
    }

    /// The kept output of one stream, with a marker for dropped bytes.
    pub fn task_output(&self, run: RunId, stream: OutputStream) -> Option<String> {
        let shared = self.tasks.run(run)?;
        let inner = lock(&shared.inner);
        Some(match stream {
            OutputStream::Stdout => inner.stdout.text(),
            OutputStream::Stderr => inner.stderr.text(),
        })
    }

    /// Bytes received per stream so far (stdout, stderr): cheap, for
    /// noticing new output.
    pub fn task_output_totals(&self, run: RunId) -> Option<(u64, u64)> {
        let shared = self.tasks.run(run)?;
        let inner = lock(&shared.inner);
        Some((inner.stdout.total(), inner.stderr.total()))
    }

    /// Output of one stream from byte `offset` on, at most `max` bytes.
    pub fn task_output_since(
        &self,
        run: RunId,
        stream: OutputStream,
        offset: u64,
        max: usize,
    ) -> Option<OutputChunk> {
        let shared = self.tasks.run(run)?;
        let inner = lock(&shared.inner);
        Some(match stream {
            OutputStream::Stdout => inner.stdout.since(offset, max),
            OutputStream::Stderr => inner.stderr.since(offset, max),
        })
    }

    /// Go to a problem reported by a run (only if it is in the workspace).
    pub fn open_task_problem(&mut self, run: RunId, index: usize) -> Vec<IdeEvent> {
        let target = self.tasks.run(run).and_then(|r| {
            let inner = lock(&r.inner);
            let p = inner.problems.get(index)?;
            Some((p.location.clone(), p.diagnostic.line, p.diagnostic.column))
        });
        self.open_task_location(target)
    }

    /// Go to where a test failed (only if it is in the workspace).
    pub fn open_task_test(&mut self, run: RunId, index: usize) -> Vec<IdeEvent> {
        let target = self.tasks.run(run).and_then(|r| {
            let inner = lock(&r.inner);
            let t = inner.tests.get(index)?;
            let line = t.result.location.as_ref().map(|(_, l)| *l)?;
            Some((t.location.clone(), line, None))
        });
        self.open_task_location(target)
    }

    fn open_task_location(
        &mut self,
        target: Option<(Option<PathBuf>, u32, Option<u32>)>,
    ) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        match target {
            Some((Some(path), line, column)) => {
                let position = Utf16Position {
                    line: line.saturating_sub(1),
                    character: column.unwrap_or(1).saturating_sub(1),
                };
                self.go_to_path(&path, position, &mut events);
            }
            Some((None, ..)) => events.push(IdeEvent::Notice(Notice::Info(
                "That location is outside the open folder".into(),
            ))),
            None => {}
        }
        events
    }

    /// A read-only, redacted result for the AI host. Environment values and
    /// arguments are never included.
    pub fn task_result_snapshot(&self, run: RunId) -> Option<TaskResultSnapshot> {
        let shared = self.tasks.run(run)?;
        let inner = lock(&shared.inner);
        // As a whole, not line by line: a private key is several lines.
        let redact = |text: String| {
            ide_process::redaction::redact(&text, ide_process::redaction::Profile::ModelContext).0
        };
        let count = |o: TestOutcome| inner.tests.iter().filter(|t| t.result.outcome == o).count();
        Some(TaskResultSnapshot {
            run,
            task: shared.config.label.clone(),
            action: shared.config.action,
            provenance: shared.provenance.to_string(),
            workspace: shared.root.clone(),
            cwd: inner.cwd.clone(),
            state: inner.state.label(),
            problems: inner
                .problems
                .iter()
                .take(SNAPSHOT_ITEMS)
                .cloned()
                .collect(),
            failed_tests: inner
                .tests
                .iter()
                .filter(|t| t.result.outcome == TestOutcome::Failed)
                .take(SNAPSHOT_ITEMS)
                .map(|t| t.result.clone())
                .collect(),
            passed_tests: count(TestOutcome::Passed),
            skipped_tests: count(TestOutcome::Skipped),
            stdout_tail: redact(inner.stdout.tail(SNAPSHOT_TAIL_BYTES)),
            stderr_tail: redact(inner.stderr.tail(SNAPSHOT_TAIL_BYTES)),
        })
    }

    /// Start queued runs that now have room. Called from `poll`; finished
    /// runs wake the UI, so no polling is needed.
    /// From `poll`, after the subsystem's own poll: start queued runs
    /// (a provider run may need project discovery, which the root owns).
    pub(crate) fn start_queued_tasks_if_any(&mut self) {
        // A provider's restore (configure, set up, install) succeeded:
        // discover again (consumers ask again on `Tasks`).
        if std::mem::take(&mut self.tasks.restored)
            && matches!(self.projects, ProjectsState::Ready(_))
        {
            self.rediscover_projects();
            self.mark(Invalidation::Tasks);
        }
        if self.tasks.has_queued() {
            self.start_queued_tasks();
        }
        self.sync_task_terminals();
    }

    /// Open the terminals that runs wait for, and end the runs whose
    /// program or terminal ended.
    fn sync_task_terminals(&mut self) {
        let runs: Vec<Arc<RunShared>> = (self.tasks.runs.iter())
            .filter(|r| r.config.terminal && lock(&r.inner).state.is_active())
            .cloned()
            .collect();
        for run in runs {
            let (wanted, open) = match &mut lock(&run.inner).terminal {
                Some(TaskTerminal::Open(id)) => (None, Some(*id)),
                other @ Some(_) => (other.take(), None),
                None => continue,
            };
            let revoked = run.revoked.load(Ordering::SeqCst);
            let cancelled = run.cancel.load(Ordering::SeqCst);
            if let Some(TaskTerminal::Wanted(spec)) = wanted {
                let state = if revoked {
                    Err(RunState::Failed("trust was revoked".into()))
                } else if cancelled {
                    Err(RunState::Cancelled)
                } else {
                    self.open_run_terminal(&run.root, &run.config.label, *spec)
                        .map_err(RunState::Failed)
                };
                match state {
                    Ok(id) => {
                        let mut inner = lock(&run.inner);
                        inner.terminal = Some(TaskTerminal::Open(id));
                        inner.started = Some(Instant::now());
                        inner.state = RunState::Running;
                    }
                    Err(state) => finish(&run, state),
                }
                self.mark(Invalidation::Tasks);
                continue;
            }
            let Some(id) = open else { continue };
            let exit = self.terminal(id).map(|t| t.exit());
            let state = match exit {
                // The person closed the terminal, or its folder left.
                None if revoked => RunState::Failed("stopped because trust was revoked".into()),
                None => RunState::Cancelled,
                Some(None) if revoked || cancelled => {
                    self.terminals.end(id);
                    continue;
                }
                Some(None) => continue,
                Some(Some(_)) if revoked => {
                    RunState::Failed("stopped because trust was revoked".into())
                }
                Some(Some(exit)) if exit.killed || cancelled => RunState::Cancelled,
                Some(Some(exit)) => RunState::Exited {
                    code: exit.own_code().and_then(|code| i32::try_from(code).ok()),
                    success: exit.success,
                    status: exit.describe(),
                },
            };
            finish(&run, state);
            self.mark(Invalidation::Tasks);
        }
    }

    pub(crate) fn shutdown_tasks(&mut self, timeout: Duration) {
        self.tasks.queue.clear();
        self.tasks.shutdown(timeout);
    }
}

impl TaskState {
    fn has_queued(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Kill runs (and drop queued ones) that `matches` selects.
    /// The service connections something is running under.
    pub(crate) fn of_services(&self) -> Vec<ide_contracts::ServiceConnectionId> {
        self.runs
            .iter()
            .filter_map(|r| match &r.config.command {
                TaskCommand::Service { connection, .. } => {
                    lock(&r.inner).state.is_active().then_some(*connection)
                }
                _ => None,
            })
            .collect()
    }

    /// Kill what runs under these connections, now.
    pub(crate) fn end_services(
        &mut self,
        cx: &mut Cx<'_>,
        ended: &BTreeSet<ide_contracts::ServiceConnectionId>,
        reason: &str,
    ) {
        self.cancel_where(
            cx,
            |run| {
                matches!(&run.config.command,
                    TaskCommand::Service { connection, .. } if ended.contains(connection))
            },
            reason,
        );
    }

    fn cancel_where(
        &mut self,
        cx: &mut Cx<'_>,
        matches: impl Fn(&RunShared) -> bool,
        reason: &str,
    ) {
        cx.mark(Invalidation::Tasks);
        let selected: Vec<RunId> = self
            .runs
            .iter()
            .filter(|r| matches(r))
            .map(|r| r.id)
            .collect();
        self.queue.retain(|id| !selected.contains(id));
        for run in self.runs.iter().filter(|r| selected.contains(&r.id)) {
            run.revoked.store(true, Ordering::SeqCst);
            run.cancel.store(true, Ordering::SeqCst);
            let mut inner = lock(&run.inner);
            match inner.state {
                RunState::Queued => {
                    inner.state = RunState::Failed(reason.into());
                    inner.finished = Some(Instant::now());
                }
                RunState::Starting | RunState::Running | RunState::Cancelling => {
                    inner.state = RunState::Cancelling;
                    if let Some(handle) = &inner.handle {
                        handle.kill();
                    }
                }
                _ => {}
            }
        }
    }
}

impl Subsystem for TaskState {
    /// Run threads set `changed` when a run's state or output moved.
    fn poll(&mut self, cx: &mut Cx<'_>) {
        if self.changed.swap(false, Ordering::Acquire) {
            cx.mark(Invalidation::Tasks);
            let artifacts: usize = self
                .runs
                .iter()
                .map(|r| lock(&r.inner).artifacts.len())
                .sum();
            if artifacts != self.artifacts_seen {
                self.artifacts_seen = artifacts;
                cx.mark(Invalidation::Debug);
            }
            let runs = &self.runs;
            self.restores_seen
                .retain(|id| runs.iter().any(|r| r.id == *id));
            for run in &self.runs {
                let restored = run.config.action == TaskAction::Restore
                    && matches!(run.config.command, TaskCommand::Provider { .. })
                    && matches!(
                        lock(&run.inner).state,
                        RunState::Exited { success: true, .. }
                    );
                if restored && !self.restores_seen.contains(&run.id) {
                    self.restores_seen.push(run.id);
                    self.restored = true;
                }
            }
        }
    }

    /// Kill runs whose folder may no longer run code: runs of other roots
    /// continue.
    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        let revoked: Vec<RunId> = self
            .runs
            .iter()
            .filter(|run| {
                let scope = lock(&run.inner)
                    .cwd
                    .clone()
                    .unwrap_or_else(|| run.root.clone());
                !cx.may_execute(&scope) || !cx.may_execute_in(&run.root)
            })
            .map(|run| run.id)
            .collect();
        self.cancel_where(cx, |run| revoked.contains(&run.id), "trust was revoked");
    }

    /// Kill runs of folders that left the workspace. When the workspace
    /// closed, forget its configurations and finished runs too.
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        if roots.is_empty() {
            self.cancel_where(cx, |_| true, "the folder was closed");
            self.configs.clear();
            self.runs.retain(|r| lock(&r.inner).state.is_active());
        } else if self.runs.iter().any(|r| !roots.contains(&r.root)) {
            self.cancel_where(
                cx,
                |run| !roots.contains(&run.root),
                "its folder was removed from the workspace",
            );
        }
    }

    fn shutdown(&mut self) {
        self.queue.clear();
        TaskState::shutdown(self, Duration::from_secs(2));
    }
}

fn view(run: &RunShared) -> RunView {
    let inner = lock(&run.inner);
    RunView {
        id: run.id,
        task: run.config.id.clone(),
        label: run.config.label.clone(),
        action: run.config.action,
        state: inner.state.clone(),
        provenance: run.provenance.clone(),
        problems: inner.problems.clone(),
        tests: inner.tests.clone(),
        malformed: inner.malformed.clone(),
        artifacts: inner.artifacts.clone(),
        dropped_items: inner.dropped_items,
        stdout_dropped: inner.stdout.dropped,
        stderr_dropped: inner.stderr.dropped,
        duration: inner.started.map(|s| {
            inner
                .finished
                .unwrap_or_else(Instant::now)
                .saturating_duration_since(s)
        }),
        terminal: match inner.terminal {
            Some(TaskTerminal::Open(id)) => Some(id),
            _ => None,
        },
    }
}

// ---- validation --------------------------------------------------------------

const MAX_ARGS_BYTES: usize = 256 * 1024;
const MAX_ENV_VALUE: usize = 32 * 1024;

fn check_config(config: &TaskConfig, limits: &TaskLimits) -> Result<(), String> {
    if config.label.trim().is_empty() {
        return Err("the task needs a name".into());
    }
    if let TaskCommand::Custom { program, args } = &config.command {
        if program.trim().is_empty() {
            return Err("the command needs a program".into());
        }
        check_args(std::iter::once(program).chain(args))?;
    }
    check_args(config.extra_args.iter())?;
    if let Some(cwd) = &config.cwd {
        relative_inside(cwd)
            .ok_or("the working directory must be a folder inside the workspace")?;
    }
    if config.env.len() > limits.max_env {
        return Err(format!("at most {} environment variables", limits.max_env));
    }
    for var in &config.env {
        check_env_name(&var.name)?;
        if var.value.contains('\0') || var.value.len() > MAX_ENV_VALUE {
            return Err(format!("the value of {} is not allowed", var.name));
        }
    }
    Ok(())
}

fn check_args<'a>(args: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let mut total = 0;
    for arg in args {
        if arg.contains('\0') {
            return Err("arguments cannot contain NUL characters".into());
        }
        total += arg.len();
    }
    if total > MAX_ARGS_BYTES {
        return Err("the arguments are too long".into());
    }
    Ok(())
}

fn check_env_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 256
        || name.contains('=')
        || name.contains('\0')
        || name.chars().any(char::is_whitespace)
    {
        return Err(format!("`{name}` is not a valid environment variable name"));
    }
    Ok(())
}

/// A relative path with no `..`, root or prefix parts.
fn relative_inside(path: &Path) -> Option<&Path> {
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then_some(path)
}

/// Resolve `path` (relative to `base`) and require it inside `root`.
/// Existing paths are canonicalised (following links); others are
/// normalised lexically below the canonical parent.
fn inside(root: &Path, base: &Path, path: &Path) -> Option<PathBuf> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    let resolved = crate::workspace::canonicalize(&joined).ok().or_else(|| {
        let mut out = PathBuf::new();
        for c in joined.components() {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                other => out.push(other),
            }
        }
        Some(out)
    })?;
    resolved.starts_with(root).then_some(resolved)
}

/// `PATH` and the homes of resolved tools.
type LaunchEnvironment = (Option<OsString>, Vec<(String, PathBuf)>);

/// Program, arguments, working directory, environment and output parser.
type Command = (
    String,
    Vec<String>,
    PathBuf,
    Vec<(String, String)>,
    Box<dyn OutputParser>,
);

/// What an agent's run is.
#[derive(Debug, Clone)]
pub(crate) enum AgentKind {
    /// Build this program, in a folder of the agent run's own.
    Build {
        program: PathBuf,
        /// Gone once the session is: a finished run is kept longer.
        output: Weak<AgentOutput>,
    },
    Tests,
}

/// An agent's run, held to what the person approved.
pub(crate) struct AgentForm {
    pub(crate) kind: AgentKind,
    pub(crate) approved: Arc<Reading>,
    pub(crate) key: std::hash::RandomState,
    /// How long it may run.
    pub(crate) limit: Option<Duration>,
}

/// What an agent's build or test run would run, as far as it can be told
/// without running it.
#[derive(Debug)]
pub(crate) struct AgentPlan {
    pub(crate) definition: BuildDefinition,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) command: Vec<String>,
    pub(crate) cwd: PathBuf,
    /// The program a build is to make, as its tool names it.
    pub(crate) made: Option<Made>,
    /// Whether what it runs is built by it.
    pub(crate) builds: bool,
    /// Variables the command itself sets.
    own: BTreeSet<String>,
    /// What a build leaves in its folder.
    results: Option<Arc<dyn BuildResults>>,
    /// Folders of the project that the person's builds fill.
    passed_over: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) target: String,
    pub(crate) kind: String,
    pub(crate) program: PathBuf,
    pub(crate) output: PathBuf,
}

impl AgentPlan {
    fn of(prepared: &Prepared, root: &Path, key: &std::hash::RandomState) -> Result<Self, String> {
        let form = prepared.agent.as_ref().ok_or("not an agent's run")?;
        let text = |s: &OsStr| s.to_string_lossy().into_owned();
        Ok(Self {
            fingerprint: Fingerprint::take(&prepared.spec, &form.definition, root, key)?,
            definition: form.definition.clone(),
            command: std::iter::once(prepared.spec.program.as_os_str())
                .chain(prepared.spec.args.iter().map(OsString::as_os_str))
                .map(text)
                .collect(),
            cwd: prepared.spec.cwd.clone(),
            made: form.made.clone(),
            builds: form.builds,
            own: form.own.clone(),
            results: form.results.clone(),
            passed_over: form.passed_over.clone(),
        })
    }

    /// The project and its packages elsewhere: what is built, and what code
    /// that runs in the build can read.
    fn folders(&self) -> Folders {
        let own = std::iter::once(&self.cwd).chain(&self.definition.folders);
        Folders {
            compared: own.cloned().collect(),
            passed_over: self.passed_over.clone(),
        }
    }

    /// What `now` would run that this one, which was approved, did not.
    fn changes(&self, now: &Self) -> Vec<String> {
        let compared = match &self.made {
            Some(_) => Compared::Whole,
            None => Compared::Definition { own: &now.own },
        };
        self.fingerprint.changes(&now.fingerprint, compared)
    }
}

/// A plan being read on another thread.
#[derive(Default)]
pub(crate) struct Reading {
    slot: Mutex<Option<Result<Arc<AgentPlan>, String>>>,
    filled: std::sync::Condvar,
}

impl fmt::Debug for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reading")
    }
}

impl Reading {
    pub(crate) fn done(plan: Arc<AgentPlan>) -> Arc<Self> {
        let reading = Self::default();
        reading.fill(Ok(plan));
        Arc::new(reading)
    }

    pub(crate) fn failed(why: String) -> Arc<Self> {
        let reading = Self::default();
        reading.fill(Err(why));
        Arc::new(reading)
    }

    fn fill(&self, found: Result<Arc<AgentPlan>, String>) {
        *lock(&self.slot) = Some(found);
        self.filled.notify_all();
    }

    pub(crate) fn now(&self) -> Option<Result<Arc<AgentPlan>, String>> {
        lock(&self.slot).clone()
    }

    /// Wait for it, on a run's own thread, for as long as the run may.
    fn wait(&self, cancelled: impl Fn() -> bool) -> Option<Result<Arc<AgentPlan>, String>> {
        let mut slot = lock(&self.slot);
        loop {
            if slot.is_some() || cancelled() {
                return slot.clone();
            }
            slot = self
                .filled
                .wait_timeout(slot, Duration::from_millis(100))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

/// How an agent's run compared with what the person approved.
#[derive(Debug, Clone)]
pub(crate) struct AgentStart {
    /// The digest of the approved plan.
    pub(crate) plan: String,
    /// What differed before it was started: it was not.
    pub(crate) refused: Option<(Vec<String>, Arc<AgentPlan>)>,
    /// What changed between the last look and the start: it was stopped
    /// at once.
    pub(crate) raced: Vec<String>,
    /// What changed while it ran.
    pub(crate) changed: Vec<String>,
    /// Whether the run builds what it runs.
    pub(crate) builds: bool,
    /// Why nothing can be said about what it took over.
    pub(crate) doubt: Option<String>,
}

/// A command to be worked out.
struct Preparing<'a> {
    config: &'a TaskConfig,
    root: &'a Path,
    tests: Option<&'a ide_languages::testing::TestRequest>,
    holder: ide_process::Holder,
    run: u64,
    agent: Option<&'a AgentKind>,
}

/// A command ready to be started.
struct Prepared {
    spec: ProcessSpec,
    parser: Box<dyn OutputParser>,
    /// What it expects to find.
    before: Vec<Preparation>,
    agent: Option<AgentParts>,
}

/// What the provider said about an agent's form of a run.
struct AgentParts {
    definition: BuildDefinition,
    made: Option<Made>,
    builds: bool,
    own: BTreeSet<String>,
    results: Option<Arc<dyn BuildResults>>,
    passed_over: BTreeSet<PathBuf>,
}

/// The value of `name` in what a task gets, for a provider to follow. The
/// person's settings for the task win, as in the task itself.
fn variable(
    config: &TaskConfig,
    path_var: Option<&OsString>,
    homes: &[(String, PathBuf)],
    inherited: &HashMap<OsString, OsString>,
    name: &str,
) -> Option<String> {
    if let Some(own) = config.env.iter().find(|v| v.name == name) {
        return Some(own.value.clone());
    }
    if name == "PATH"
        && let Some(path) = path_var
    {
        return path.to_str().map(str::to_owned);
    }
    homes
        .iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, home)| home.to_str().map(str::to_owned))
        .or_else(|| {
            inherited
                .get(OsStr::new(name))
                .and_then(|v| v.to_str().map(str::to_owned))
        })
}

/// The final command: resolve with the provider (if any), apply the user's
/// adjustments and check everything. Changes nothing on disk.
fn prepare(
    asked: &Preparing<'_>,
    provider: Option<(Arc<dyn LanguageProvider>, ProjectDescriptor)>,
    path_var: Option<OsString>,
    homes: Vec<(String, PathBuf)>,
) -> Result<Prepared, String> {
    let config = asked.config;
    let root = asked.root;
    let mut before = Vec::new();
    let mut agent = None;
    let (program, mut args, mut cwd, mut env, parser): Command = match (&config.command, provider) {
        (TaskCommand::Custom { program, args }, _) => (
            program.clone(),
            args.clone(),
            root.to_path_buf(),
            Vec::new(),
            crate::problem_format::parser(config.problems, &[]),
        ),
        (TaskCommand::Provider { task, .. }, Some((provider, project))) => {
            let descriptor = TaskDescriptor {
                id: task.clone(),
                label: config.label.clone(),
                provider: provider.id().clone(),
                project: project.id.clone(),
                target: config.target.clone(),
                action: config.action,
            };
            let inherited: HashMap<OsString, OsString> = if asked.agent.is_some() {
                ide_process::inherited_environment(ide_process::EnvPolicy::InheritWithoutSecrets)
                    .into_iter()
                    .collect()
            } else {
                HashMap::new()
            };
            let look = |name: &str| variable(config, path_var.as_ref(), &homes, &inherited, name);
            let variables = BuildVariables(&look);
            let own = |plan: &TaskPlan| plan.invocation.env.keys().cloned().collect();
            let plan = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match (asked.agent, asked.tests) {
                    (Some(AgentKind::Build { program, output }), _) => {
                        let output = output.upgrade().ok_or_else(|| {
                            ProviderError::Invalid("the agent session is over".into())
                        })?;
                        let build =
                            provider.agent_build(&project, program, output.path(), &variables)?;
                        agent = Some(AgentParts {
                            definition: build.definition,
                            made: Some(Made {
                                target: build.target,
                                kind: build.kind,
                                program: build.program,
                                output: build.output,
                            }),
                            builds: true,
                            own: own(&build.plan),
                            results: Some(build.results),
                            passed_over: build.passed_over,
                        });
                        Ok(build.plan)
                    }
                    (Some(AgentKind::Tests), request) => {
                        let tests = provider.agent_tests(&project, request, &variables)?;
                        agent = Some(AgentParts {
                            definition: tests.definition,
                            made: None,
                            builds: tests.builds,
                            own: own(&tests.plan),
                            results: None,
                            passed_over: BTreeSet::new(),
                        });
                        Ok(tests.plan)
                    }
                    (_, Some(request)) => provider.resolve_tests(&project, request),
                    (_, None) => provider.resolve_task_with(
                        &project,
                        &descriptor,
                        &TaskOptions {
                            configuration: config.configuration.clone(),
                            terminal: config.terminal,
                        },
                    ),
                }
            }))
            .map_err(|_| "the task provider panicked".to_string())?
            .map_err(|e| e.to_string())?;
            let TaskPlan {
                invocation,
                prepare,
                parser,
            } = plan;
            before = prepare;
            (
                invocation.program.to_string_lossy().into_owned(),
                invocation.args,
                invocation.cwd,
                invocation.env.into_iter().collect(),
                parser,
            )
        }
        (TaskCommand::Service { .. }, _) => return prepare_service(asked),
        (TaskCommand::Provider { .. }, None) => {
            return Err("the task's provider is not available".into());
        }
    };
    args.extend(config.extra_args.iter().cloned());
    // Homes of resolved tools the provider declares (JAVA_HOME), unless
    // the provider's plan or the task's own variables set them.
    for (name, home) in homes {
        if !env.iter().any(|(n, _)| *n == name)
            && !config.env.iter().any(|v| v.name == name)
            && let Some(value) = home.to_str()
        {
            env.push((name, value.to_owned()));
        }
    }
    if let Some(rel) = &config.cwd {
        cwd = root
            .join(relative_inside(rel).ok_or("the working directory is outside the workspace")?);
    }
    let cwd = inside(root, root, &cwd)
        .filter(|p| p.is_dir())
        .ok_or_else(|| {
            format!(
                "the working directory {} is not a folder in the workspace",
                cwd.display()
            )
        })?;
    for var in &config.env {
        check_env_name(&var.name)?;
        // An agent's run keeps what its provider worked out from them (the
        // toolchain, chosen without a launcher).
        if agent.as_ref().is_some_and(|a| a.own.contains(&var.name)) {
            continue;
        }
        env.retain(|(name, _)| name != &var.name);
        env.push((var.name.clone(), var.value.clone()));
    }
    for (name, _) in &env {
        check_env_name(name)?;
    }
    check_args(args.iter())?;
    // The program: a path (inside the workspace when relative) or a name on
    // the absolute entries of the task's PATH: its own, if it sets one, else
    // the environment built from resolved installations, which the task
    // then also gets.
    // Whichever it is, the task gets that PATH: programs it starts itself
    // are the project's, as the environment preview shows.
    let own_path = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, v)| OsString::from(v));
    let path = match own_path {
        Some(own) => Some(own),
        None => {
            if let Some(value) = path_var.as_ref().and_then(|p| p.to_str()) {
                env.push(("PATH".into(), value.to_owned()));
            }
            path_var
        }
    };
    let program_path = Path::new(&program);
    let resolved = if program_path.is_absolute() {
        program_path
            .is_file()
            .then(|| program_path.to_path_buf())
            .ok_or_else(|| format!("`{program}` does not exist"))?
    } else if program_path.components().count() > 1 {
        inside(root, &cwd, program_path)
            .filter(|p| p.is_file())
            .ok_or_else(|| format!("`{program}` is not a file inside the workspace"))?
    } else {
        on_service_path(&program, path.as_deref())
            .ok_or_else(|| format!("`{program}` was not found on PATH"))?
    };
    let owner = Owner {
        workspace: root.to_path_buf(),
        provider: format!("task:{}", config.id),
        operation: asked.run,
    };
    // A build, check, restore or test run gives way to the editor and the
    // language servers; the person's own program does not.
    let mut spec = ProcessSpec::new(&resolved, &cwd, owner)
        .args(&args)
        .held_by(asked.holder)
        .giving_way(config.action != TaskAction::Run);
    spec.env = env
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    // Build tools need their toolchain variables (CARGO_HOME, DOTNET_ROOT,
    // …); secrets are still filtered out.
    spec.env_policy = ide_process::EnvPolicy::InheritWithoutSecrets;
    // An agent's build gets what its tool reads and nothing else.
    if let Some(parts) = agent.as_ref().filter(|a| a.made.is_some()) {
        spec.env_policy = ide_process::EnvPolicy::Minimal;
        spec.inherit_prefixes = (parts.definition.variables.iter())
            .map(|p| (*p).to_owned())
            .collect();
    }
    spec.stdin = Input::Null;
    spec.stdout = OutputMode::Piped;
    // A parser that needs the order the tool wrote its streams in (a
    // header on stderr naming whose output follows on stdout) reads one
    // pipe: two pipes read on two threads interleave as they arrive.
    spec.stderr = if parser.merged_output() {
        ErrorMode::Merged
    } else {
        ErrorMode::Piped
    };
    Ok(Prepared {
        spec,
        parser,
        before,
        agent,
    })
}

/// What a test does between the last look at an agent's plan and the start,
/// by the folder of the run.
#[cfg(any(test, feature = "testing"))]
type AtStart = (PathBuf, StartStep, Box<dyn FnOnce() + Send>);
#[cfg(any(test, feature = "testing"))]
static AT_AGENT_START: Mutex<Vec<AtStart>> = Mutex::new(Vec::new());

/// Where a test can step in while an agent's run is started.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartStep {
    /// The plan was compared with what the person approved; the output
    /// folder and the like are prepared now.
    Compared,
    /// The last look is over; next the process is created.
    Creating,
    /// The process runs and the look after its start comes next.
    Started,
}

#[cfg(any(test, feature = "testing"))]
impl Ide {
    /// Whether `run` was told that the file `path` is done.
    pub fn task_noted_for_test(&self, run: RunId, path: &Path) -> bool {
        self.tasks
            .runs
            .iter()
            .find(|r| r.id == run)
            .is_some_and(|r| lock(&r.inner).done.has(path))
    }
}

/// Have `act` happen once at `step` of the next agent run in `root`.
#[cfg(any(test, feature = "testing"))]
pub fn at_agent_start_for_test(root: &Path, step: StartStep, act: impl FnOnce() + Send + 'static) {
    lock(&AT_AGENT_START).push((root.to_path_buf(), step, Box::new(act)));
}

#[cfg(any(test, feature = "testing"))]
fn at_agent_start(run: &RunShared, step: StartStep) {
    if run.agent.is_none() {
        return;
    }
    let act = {
        let mut acts = lock(&AT_AGENT_START);
        let at = acts
            .iter()
            .position(|(root, at, _)| *root == run.root && *at == step);
        at.map(|at| acts.remove(at).2)
    };
    if let Some(act) = act {
        act();
    }
}

/// Compare an agent's run with what the person approved, right before it
/// starts. `Err` is how the run ends instead.
fn admit(run: &RunShared, form: &AgentForm, prepared: &Prepared) -> Result<AgentPlan, RunState> {
    let stopped = || run.revoked.load(Ordering::SeqCst) || run.cancel.load(Ordering::SeqCst);
    let approved = match form.approved.wait(stopped) {
        None => return Err(RunState::Cancelled),
        Some(Err(why)) => return Err(RunState::Failed(why)),
        Some(Ok(plan)) => plan,
    };
    let now = AgentPlan::of(prepared, &run.root, &form.key).map_err(RunState::Failed)?;
    let changes = approved.changes(&now);
    let mut start = AgentStart {
        plan: approved.fingerprint.id(),
        refused: None,
        raced: Vec::new(),
        changed: Vec::new(),
        builds: now.builds,
        doubt: None,
    };
    if changes.is_empty() {
        lock(&run.inner).agent = Some(start);
        return Ok(now);
    }
    let what = changes.join(", ");
    start.refused = Some((changes, Arc::new(now)));
    lock(&run.inner).agent = Some(start);
    Err(RunState::Failed(format!(
        "not started: what it would run is not what was approved any more ({what})"
    )))
}

/// Record what a run built and whether it can be told from what.
fn record_programs(
    run: &RunShared,
    records: &Records,
    provider: &dyn LanguageProvider,
    started: std::time::SystemTime,
    ended_well: bool,
    definition: Option<&BuildDefinition>,
    files: Option<ProjectFiles>,
) {
    let Some(project) = run.config.project.as_deref() else {
        return;
    };
    let (artifacts, start) = {
        let inner = lock(&run.inner);
        (inner.artifacts.clone(), inner.agent.clone())
    };
    let in_place = lock(&run.inner).in_place.clone();
    let in_place: Vec<_> = run
        .applied
        .iter()
        .filter(|change| in_place.contains(&change.id))
        .collect();
    if !ended_well {
        crate::build_records::stopped(&mut lock(records), project);
        return;
    }
    let plan = start.as_ref().map(|s| s.plan.clone());
    let doubt = start.and_then(|s| {
        let moved = if s.changed.is_empty() {
            &s.raced
        } else {
            &s.changed
        };
        if moved.is_empty() {
            return s.doubt;
        }
        Some(format!(
            "what decides what the build runs changed while it ran ({})",
            moved.join(", ")
        ))
    });
    let ended = Ended {
        run: run.id.0,
        project,
        holder: run.holder,
        started,
        plan,
        applied: &in_place,
        doubt,
        files: files.map(Arc::new),
        unsaved: &run.unsaved,
        definition: definition
            .into_iter()
            .flat_map(|d| d.files.iter().chain(&d.absent))
            .cloned()
            .collect(),
        settings: definition
            .into_iter()
            .flat_map(|d| &d.settings)
            .cloned()
            .collect(),
        manifests: lock(&run.inner).manifests.iter().cloned().collect(),
    };
    let known = lock(records).clone();
    let made = artifacts
        .iter()
        .filter(|a| !a.test)
        .map(|a| {
            let seen = crate::build_records::seen(&known, &a.executable);
            BuildRecord::make(&ended, &a.executable, a.fresh, seen, provider)
        })
        .collect();
    crate::build_records::keep(&mut lock(records), made);
}

/// Make what a task's program expects to find, now that it is about to
/// start: resolving a task changes nothing on disk.
fn make(root: &Path, step: &Preparation) -> Result<(), String> {
    let (Preparation::Folder(path) | Preparation::EmptyFile(path)) = step;
    // The project's own folders, or a private output folder.
    let known =
        path.starts_with(root) || path.starts_with(ide_languages::support::private_temp_dir());
    if !known || path.components().any(|c| c == Component::ParentDir) {
        return Err(format!("{} is outside the workspace", path.display()));
    }
    let failed = |e: std::io::Error| format!("could not create {}: {e}", path.display());
    match step {
        Preparation::Folder(path) => std::fs::create_dir_all(path).map_err(failed),
        Preparation::EmptyFile(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(failed)?;
            }
            std::fs::write(path, b"").map_err(failed)
        }
    }
}

/// A service's command: every part was decided before. The environment is
/// a clean one, so that nothing Sorite was started with leads the program
/// anywhere else.
fn prepare_service(asked: &Preparing<'_>) -> Result<Prepared, String> {
    let config = asked.config;
    let TaskCommand::Service {
        program,
        args,
        env,
        input,
        folders,
        ..
    } = &config.command
    else {
        return Err("not a service's command".into());
    };
    check_args(args.iter())?;
    if !program.is_file() {
        return Err(format!("`{}` does not exist", program.display()));
    }
    let owner = Owner {
        workspace: asked.root.to_path_buf(),
        provider: format!("task:{}", config.id),
        operation: asked.run,
    };
    let mut spec = ProcessSpec::new(program, asked.root, owner)
        .args(args)
        .held_by(asked.holder);
    for var in &config.env {
        check_env_name(&var.name)?;
    }
    spec.env = env
        .iter()
        .map(|(k, v)| (k, v))
        .chain(config.env.iter().map(|v| (&v.name, &v.value)))
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    spec.env_policy = ide_process::EnvPolicy::Minimal;
    spec.stdin = match input {
        Some(_) => Input::Piped,
        None => Input::Null,
    };
    spec.stdout = OutputMode::Piped;
    spec.stderr = ErrorMode::Piped;
    Ok(Prepared {
        spec,
        parser: crate::problem_format::parser(config.problems, folders),
        before: Vec::new(),
        agent: None,
    })
}

fn finish(run: &RunShared, state: RunState) {
    {
        let mut inner = lock(&run.inner);
        inner.state = state;
        inner.finished = Some(Instant::now());
        inner.handle = None;
    }
    notify(run);
}

/// Where a run with [`TaskConfig::terminal`] is.
#[derive(Debug)]
enum TaskTerminal {
    /// Checked and ready to start.
    Wanted(Box<ProcessSpec>),
    Open(crate::shared_ids::TerminalId),
}

/// Runs on its own thread: prepare, start, read output, wait.
/// What `spec` starts, with where each variable came from.
fn launch_record(run: &RunShared, spec: &ProcessSpec, homes: &[String]) -> LaunchRecord {
    let text = |s: &OsStr| s.to_string_lossy().into_owned();
    let planned = spec
        .env
        .iter()
        .map(|(name, value)| {
            let name = text(name);
            let own = run.config.env.iter().position(|v| v.name == name);
            let source = match own {
                Some(at) if at < run.own_env => VariableSource::Run,
                Some(_) => VariableSource::Project,
                None if name == "PATH" || homes.contains(&name) => VariableSource::Tools,
                None => VariableSource::Command,
            };
            Planned {
                secret: own.is_some_and(|at| run.config.env[at].secret),
                value: text(value),
                name,
                source,
            }
        })
        .collect();
    let args: Vec<String> = spec.args.iter().map(|a| text(a)).collect();
    let inherited = ide_process::inherited_environment(spec.env_policy)
        .into_iter()
        .map(|(name, value)| (text(&name), text(&value)));
    LaunchRecord::new(
        spec.program.clone(),
        &args,
        spec.cwd.clone(),
        planned,
        inherited,
    )
}

fn launch(
    run: &Arc<RunShared>,
    provider: Option<(Arc<dyn LanguageProvider>, ProjectDescriptor)>,
    supervisor: &Supervisor,
    path_var: Option<OsString>,
    homes: Vec<(String, PathBuf)>,
    scope: &crate::trust::ScopeCheck,
) {
    let home_names: Vec<String> = homes.iter().map(|(name, _)| name.clone()).collect();
    let tool = provider.as_ref().map(|(p, _)| Arc::clone(p));
    let asked = Preparing {
        config: &run.config,
        root: &run.root,
        tests: run.tests.as_ref(),
        holder: run.holder,
        run: run.id.0,
        agent: run.agent.as_ref().map(|a| &a.kind),
    };
    // Worked out again for an agent's run, right after the start and at the
    // end.
    let again = run
        .agent
        .is_some()
        .then(|| (provider.clone(), path_var.clone(), homes.clone()));
    let recheck = |plan: &AgentPlan| -> Vec<String> {
        let moved = plan.fingerprint.moved();
        let (Some((provider, path_var, homes)), Some(form), true) =
            (again.clone(), run.agent.as_ref(), moved.is_empty())
        else {
            return moved;
        };
        let now = prepare(&asked, provider, path_var, homes)
            .and_then(|prepared| AgentPlan::of(&prepared, &run.root, &form.key));
        match now {
            Ok(now) => plan.changes(&now),
            Err(why) => vec![why],
        }
    };
    let prepared = match prepare(&asked, provider, path_var, homes) {
        Ok(prepared) => prepared,
        Err(reason) => return finish(run, RunState::Failed(reason)),
    };
    // The actual working folder and a program inside the workspace: the
    // nearest trust decision must allow them and nothing below the
    // working folder may be restricted.
    let spec = &prepared.spec;
    let program_inside = spec.program.starts_with(&run.root);
    if let Err(reason) = scope.allows_scope(&spec.cwd).and_then(|()| {
        if program_inside {
            scope.allows_path(&spec.program)
        } else {
            Ok(())
        }
    }) {
        return finish(run, RunState::Failed(reason));
    }
    // From here to the start nothing but the start itself.
    let plan = match run.agent.as_ref().map(|form| admit(run, form, &prepared)) {
        Some(Err(state)) => return finish(run, state),
        Some(Ok(plan)) => Some(plan),
        None => None,
    };
    #[cfg(any(test, feature = "testing"))]
    at_agent_start(run, StartStep::Compared);
    // The build tool takes what lies in its output folder for its own work,
    // so that is emptied.
    let output = match run.agent.as_ref().map(|form| &form.kind) {
        Some(AgentKind::Build { output, .. }) => match output.upgrade() {
            Some(output) => Some(output),
            None => return finish(run, RunState::Cancelled),
        },
        _ => None,
    };
    let compared = output.as_ref().zip(plan.as_ref()).and_then(|(o, p)| {
        let results = p.results.clone()?;
        Some((Arc::clone(o), p.folders(), results))
    });
    if let Some((output, folders, _)) = &compared
        && let Err(why) = output.begin(folders)
    {
        return finish(run, RunState::Failed(why));
    }
    let Prepared {
        mut spec,
        parser,
        before,
        ..
    } = prepared;
    spec.deadline = run.agent.as_ref().and_then(|a| a.limit);
    for step in before {
        if let Err(reason) = make(&run.root, &step) {
            return finish(run, RunState::Failed(reason));
        }
    }
    *lock(&run.parser) = parser;
    // Last check before the process exists.
    if run.revoked.load(Ordering::SeqCst) {
        return finish(run, RunState::Failed("trust was revoked".into()));
    }
    if run.cancel.load(Ordering::SeqCst) {
        return finish(run, RunState::Cancelled);
    }
    let program = spec.program.clone();
    let cwd = spec.cwd.clone();
    lock(&run.inner).launch = Some(Arc::new(launch_record(run, &spec, &home_names)));
    // The owner opens the terminal ([`Ide::sync_task_terminals`]).
    if run.config.terminal {
        {
            let mut inner = lock(&run.inner);
            inner.program = Some(program);
            inner.cwd = Some(cwd);
            inner.terminal = Some(TaskTerminal::Wanted(Box::new(spec)));
        }
        return notify(run);
    }
    let started_at = std::time::SystemTime::now();
    // What the disk holds is what the run sees, not what was applied.
    if !run.applied.is_empty() {
        lock(&run.inner).in_place = crate::applied_changes::in_place(&run.applied);
    }
    // Emptying the output folder takes time. Whatever changed meanwhile is
    // seen here, and then nothing is started.
    let moved = plan
        .as_ref()
        .map(|p| p.fingerprint.moved())
        .unwrap_or_default();
    if !moved.is_empty() {
        let why = format!(
            "not started: {} changed while it was prepared",
            moved.join(", ")
        );
        if let Some(start) = &mut lock(&run.inner).agent {
            start.raced = moved;
        }
        return finish(run, RunState::Failed(why));
    }
    #[cfg(any(test, feature = "testing"))]
    at_agent_start(run, StartStep::Creating);
    let mut handle = match supervisor.spawn(spec, None) {
        Ok(handle) => handle,
        Err(err) => return finish(run, RunState::Failed(err.to_string())),
    };
    // Nothing can keep another program from changing a file between the
    // look and the start. A second look right after it sees that this
    // happened, and ends what was started. It begins with what is quick to
    // see: a file can be gone again soon.
    #[cfg(any(test, feature = "testing"))]
    at_agent_start(run, StartStep::Started);
    let raced = plan.as_ref().map(&recheck).unwrap_or_default();
    if !raced.is_empty() {
        handle.kill();
        if let Some(start) = &mut lock(&run.inner).agent {
            start.raced.clone_from(&raced);
        }
    }
    log::info!("task {} started: {}", run.config.id, program.display());
    if let TaskCommand::Service {
        input: Some(input), ..
    } = &run.config.command
        && let Some(mut pipe) = handle.take_stdin()
    {
        let input = input.clone();
        // On its own: a program that does not read holds nothing up.
        let _ = std::thread::Builder::new()
            .name("task-input".into())
            .spawn(move || pipe.write_all(input.bytes()));
    }
    let readers: Vec<_> = [
        handle
            .take_stdout()
            .map(|s| (OutputStream::Stdout, Box::new(s) as Box<dyn Read + Send>)),
        handle
            .take_stderr()
            .map(|s| (OutputStream::Stderr, Box::new(s) as Box<dyn Read + Send>)),
        handle
            .take_merged()
            .map(|s| (OutputStream::Stdout, Box::new(s) as Box<dyn Read + Send>)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let watcher = handle.watcher();
    {
        let mut inner = lock(&run.inner);
        inner.program = Some(program);
        inner.cwd = Some(cwd);
        inner.started = Some(Instant::now());
        if inner.state == RunState::Starting {
            inner.state = RunState::Running;
        }
        // Cancelled or revoked while starting: stop it now.
        if run.revoked.load(Ordering::SeqCst) {
            handle.kill();
        } else if run.cancel.load(Ordering::SeqCst) {
            inner.state = RunState::Cancelling;
            handle.terminate(run.limits.cancel_grace);
        }
        inner.handle = Some(handle);
    }
    notify(run);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let count = readers.len();
    for (stream, reader) in readers {
        let run = Arc::clone(run);
        let done = done_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("task-output".into())
            .spawn(move || {
                read_stream(&run, stream, reader);
                let _ = done.send(());
            });
        if let Err(err) = spawned {
            log::error!("could not start task output thread: {err}");
            let _ = done_tx.send(());
        }
    }
    drop(done_tx);
    let mut too_large = false;
    let look_every = Duration::from_secs(if output.is_some() { 2 } else { 3600 });
    let report = loop {
        if let Some(report) = watcher.wait_timeout(look_every) {
            break report;
        }
        if !too_large && output.as_ref().is_some_and(|o| o.too_large()) {
            too_large = true;
            if let Some(handle) = &lock(&run.inner).handle {
                handle.kill();
            }
        }
    };
    // A descendant that escaped could hold a pipe open; do not wait forever.
    let deadline = Instant::now() + Duration::from_millis(500);
    for _ in 0..count {
        let left = deadline.saturating_duration_since(Instant::now());
        if done_rx.recv_timeout(left).is_err() {
            break;
        }
    }
    {
        let mut items = Vec::new();
        lock(&run.parser).finish(&mut items);
        let mut inner = lock(&run.inner);
        let cwd = inner.cwd.clone().unwrap_or_else(|| run.root.clone());
        if lock(&run.disabled_by).is_none() {
            for item in items {
                keep_item(&mut inner, item, &run.root, &cwd, item_limit(run));
            }
        }
    }
    let ended_itself = report.reason == ExitReason::Exited;
    let ended_well = report.success && ended_itself;
    if let Some(plan) = &plan {
        let changed = recheck(plan);
        if let Some(start) = &mut lock(&run.inner).agent {
            start.changed = changed;
        }
    }
    // One that was stopped or has errors made no program, and perhaps much.
    if !ended_well && let Some(output) = &output {
        output.discard();
    }
    let mut files = None;
    if ended_well && let Some((output, folders, results)) = &compared {
        let (made, done, cut) = {
            let mut inner = lock(&run.inner);
            (
                std::mem::take(&mut inner.made),
                std::mem::take(&mut inner.done),
                inner.cut,
            )
        };
        let mut finished = output.finish(folders, results.as_ref(), &made, &done);
        if cut {
            finished = Finished {
                doubt: Some("the build tool said more on one line than Sorite reads".into()),
                files: None,
            };
        }
        let Finished {
            doubt,
            files: found,
        } = finished;
        files = found;
        if let Some(start) = &mut lock(&run.inner).agent {
            start.doubt = doubt;
        }
    }
    if !run.applied.is_empty() {
        let still = crate::applied_changes::in_place(&run.applied);
        lock(&run.inner).in_place.retain(|id| still.contains(id));
    }
    if let (Some(records), Some(provider)) = (&run.records, &tool)
        && lock(&run.disabled_by).is_none()
    {
        // A build that failed changed nothing that a look does not show;
        // one that was stopped can have.
        if ended_well || !ended_itself {
            record_programs(
                run,
                records,
                provider.as_ref(),
                started_at,
                ended_well,
                plan.as_ref().map(|p| &p.definition),
                files,
            );
        }
    }
    let state = if run.revoked.load(Ordering::SeqCst) {
        RunState::Failed("stopped because trust was revoked".into())
    } else if !raced.is_empty() {
        RunState::Failed(format!(
            "stopped at once: {} changed while it was started",
            raced.join(", ")
        ))
    } else if too_large {
        RunState::Failed("stopped: it made more than Sorite keeps for an agent's build".into())
    } else if report.reason == ExitReason::DeadlineExceeded && run.agent.is_some() {
        RunState::Failed("stopped: it took longer than the person allowed".into())
    } else if report.reason == ExitReason::Killed || run.cancel.load(Ordering::SeqCst) {
        RunState::Cancelled
    } else {
        RunState::Exited {
            code: report.code,
            success: report.success,
            status: report.status.clone(),
        }
    };
    log::info!("task {} ended: {}", run.config.id, state.label());
    finish(run, state);
}

/// Read one stream into its ring, feeding complete lines to the parser.
fn read_stream(run: &RunShared, stream: OutputStream, mut reader: Box<dyn Read + Send>) {
    let mut buf = vec![0u8; 8192];
    let mut line: Vec<u8> = Vec::new();
    let max = run.limits.max_line_bytes;
    let mut last_wake = Instant::now();
    let secrets = secret_values(run);
    let line_overlap = secret_overlap(&secrets);
    let mut held: Vec<u8> = Vec::new();
    let mut cut = false;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let chunk = &buf[..n];
        if secrets.is_empty() {
            let mut inner = lock(&run.inner);
            match stream {
                OutputStream::Stdout => inner.stdout.push(chunk),
                OutputStream::Stderr => inner.stderr.push(chunk),
            }
        } else {
            // Kept line by line so a secret value is masked before it is
            // stored (a line longer than the line limit is kept in parts).
            let overlap = secret_overlap(&secrets);
            for &b in chunk {
                held.push(b);
                if b == b'\n' {
                    keep_masked(run, stream, &held, &secrets);
                    held.clear();
                } else if held.len() >= max + overlap {
                    // A long line is kept in parts; the last bytes wait
                    // for the next part so a value is never cut in two.
                    let (masked, used) = mask_prefix(&held, &secrets, held.len() - overlap);
                    keep_raw(run, stream, &masked);
                    held.drain(..used);
                }
            }
        }
        // Totals moved; the wake below is coalesced.
        run.changed.store(true, Ordering::Release);
        for &b in chunk {
            if b == b'\n' {
                parse_line(run, stream, &line);
                line.clear();
            } else if line.len() < parsed_limit(&line, max) + line_overlap {
                line.push(b);
            } else {
                cut |= structured(&line);
            }
        }
        // Coalesce repaints while output floods in.
        if last_wake.elapsed() >= Duration::from_millis(50) {
            last_wake = Instant::now();
            notify(run);
        }
    }
    if !held.is_empty() {
        keep_masked(run, stream, &held, &secrets);
    }
    if !line.is_empty() {
        parse_line(run, stream, &line);
    }
    if cut {
        lock(&run.inner).cut = true;
    }
    notify(run);
}

/// Longest message of a tool that is read, in bytes. Cargo names every
/// feature of a package in one.
const MAX_MESSAGE_LINE: usize = 1 << 20;

/// Whether a line is a tool's message to another program, which says
/// nothing at all once it is cut.
fn structured(line: &[u8]) -> bool {
    line.first() == Some(&b'{')
}

/// How much of a line that begins with `line` is read.
fn parsed_limit(line: &[u8], max: usize) -> usize {
    if structured(line) {
        max.max(MAX_MESSAGE_LINE)
    } else {
        max
    }
}

/// Values of the run's secret variables, longest first, so the longest
/// match wins. Every length is masked: a short value may mask ordinary
/// text too, which is the safe side.
fn secret_values(run: &RunShared) -> Vec<Vec<u8>> {
    let mut values: Vec<Vec<u8>> = run
        .config
        .env
        .iter()
        .filter(|v| v.secret && !v.value.is_empty())
        .map(|v| v.value.as_bytes().to_vec())
        .collect();
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values.dedup();
    values
}

/// What must stay held back between parts of a long line so a secret is
/// never split: one byte less than the longest value.
fn secret_overlap(secrets: &[Vec<u8>]) -> usize {
    secrets.first().map_or(0, |s| s.len().saturating_sub(1))
}

/// `text[..end]` with every secret value replaced by `******`, scanning
/// once; a match that starts before `end` is consumed whole (the caller
/// keeps enough after `end` for it). Returns the masked bytes and where
/// the scan stopped.
fn mask_prefix(text: &[u8], secrets: &[Vec<u8>], end: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < end.min(text.len()) {
        match secrets.iter().find(|s| text[i..].starts_with(s)) {
            Some(secret) => {
                out.extend_from_slice(b"******");
                i += secret.len();
            }
            None => {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    (out, i)
}

/// `text` with every secret value replaced by `******`.
fn mask_bytes(text: &[u8], secrets: &[Vec<u8>]) -> Vec<u8> {
    mask_prefix(text, secrets, text.len()).0
}

fn keep_masked(run: &RunShared, stream: OutputStream, bytes: &[u8], secrets: &[Vec<u8>]) {
    keep_raw(run, stream, &mask_bytes(bytes, secrets));
}

fn keep_raw(run: &RunShared, stream: OutputStream, bytes: &[u8]) {
    let mut inner = lock(&run.inner);
    match stream {
        OutputStream::Stdout => inner.stdout.push(bytes),
        OutputStream::Stderr => inner.stderr.push(bytes),
    }
}

fn parse_line(run: &RunShared, stream: OutputStream, line: &[u8]) {
    let secrets = secret_values(run);
    let line = if secrets.is_empty() {
        std::borrow::Cow::Borrowed(line)
    } else {
        // The line may run past the limit by less than a value, so a
        // value is masked whole before the line is cut to the limit.
        let mut masked = mask_bytes(line, &secrets);
        masked.truncate(parsed_limit(line, run.limits.max_line_bytes));
        std::borrow::Cow::Owned(masked)
    };
    let text = String::from_utf8_lossy(&line);
    let text = text.strip_suffix('\r').unwrap_or(&text);
    let mut items = Vec::new();
    // Provider code: a panic loses this line's results, not the run.
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        lock(&run.parser).line(stream, text, &mut items);
    }));
    if parsed.is_err() {
        items.push(ParsedItem::Malformed(
            "the output parser failed on a line".into(),
        ));
    }
    // Results of a run whose extension was disabled are dropped here, in
    // the core, whatever the provider's parser produced (EM-008).
    if items.is_empty() || lock(&run.disabled_by).is_some() {
        return;
    }
    let mut inner = lock(&run.inner);
    let cwd = inner.cwd.clone().unwrap_or_else(|| run.root.clone());
    for item in items {
        keep_item(&mut inner, item, &run.root, &cwd, item_limit(run));
    }
}

/// Results a run keeps: a test run keeps a whole project's tests.
fn item_limit(run: &RunShared) -> usize {
    if run.tests.is_some() {
        run.limits
            .max_items
            .max(ide_languages::testing::MAX_TEST_ITEMS)
    } else {
        run.limits.max_items
    }
}

/// Longest test failure message and details kept, in bytes.
const MAX_TEST_MESSAGE: usize = 4 * 1024;
/// Files kept of those a build tool says it made. Any more are not
/// explained, and then nothing is said about the program.
const MAX_MADE: usize = 100_000;
const MAX_TEST_DETAILS: usize = 16 * 1024;
/// Longest text of a diagnostic kept, in bytes.
const MAX_DIAGNOSTIC: usize = 8 * 1024;

fn cut(text: &mut String, max: usize) {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
}

fn keep_item(inner: &mut RunInner, item: ParsedItem, root: &Path, cwd: &Path, max: usize) {
    if let ParsedItem::Discovered(mut found) = item {
        if inner.discovered.len() >= ide_languages::testing::MAX_TEST_ITEMS {
            inner.dropped_items += 1;
        } else {
            found.id = ide_languages::testing::bounded(&found.id);
            found.label = ide_languages::testing::bounded(&found.label);
            inner.discovered.push(found);
        }
        return;
    }
    let agent = inner.agent.is_some();
    if let ParsedItem::Done(paths) = item {
        if agent {
            inner.done.note(&paths);
        }
        return;
    }
    if let ParsedItem::Made { files, manifest } = item {
        if inner.manifests.len() < MAX_MADE {
            inner.manifests.extend(manifest);
        }
        if agent {
            inner.done.note(&files);
        }
        let room = MAX_MADE.saturating_sub(inner.made.len());
        inner.made.extend(files.into_iter().take(room));
        return;
    }
    if let ParsedItem::Artifact(artifact) = item {
        // Only what the tool says it wrote, as an absolute path; a rebuild
        // replaces the earlier entry for the same file.
        if artifact.executable.is_absolute() {
            inner
                .artifacts
                .retain(|a| a.executable != artifact.executable);
            if inner.artifacts.len() >= MAX_ARTIFACTS {
                inner.artifacts.remove(0);
            }
            inner.artifacts.push(artifact);
        }
        return;
    }
    let kept = inner.problems.len() + inner.tests.len() + inner.malformed.len();
    if kept >= max {
        inner.dropped_items += 1;
        return;
    }
    match item {
        ParsedItem::Diagnostic(mut diagnostic) => {
            cut(&mut diagnostic.message, MAX_DIAGNOSTIC);
            let location = (diagnostic.line > 0)
                .then(|| inside(root, cwd, &diagnostic.path))
                .flatten();
            inner.problems.push(TaskProblem {
                diagnostic,
                location,
            });
            // Errors first, stable otherwise.
            inner
                .problems
                .sort_by_key(|p| p.diagnostic.severity != TaskSeverity::Error);
        }
        ParsedItem::Test(mut result) => {
            result.name = ide_languages::testing::bounded(&result.name);
            if let Some(m) = &mut result.message {
                cut(m, MAX_TEST_MESSAGE);
            }
            if let Some(d) = &mut result.details {
                cut(d, MAX_TEST_DETAILS);
            }
            let location = result
                .location
                .as_ref()
                .filter(|(_, line)| *line > 0)
                .and_then(|(path, _)| inside(root, cwd, path));
            inner.tests.push(TaskTest { result, location });
        }
        ParsedItem::Artifact(_)
        | ParsedItem::Discovered(_)
        | ParsedItem::Made { .. }
        | ParsedItem::Done(_) => {}
        ParsedItem::Malformed(text) => {
            let mut text = text;
            if text.len() > 512 {
                let mut end = 512;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                text.push('…');
            }
            inner.malformed.push(text);
        }
    }
}

#[cfg(test)]
mod ring_tests {
    use super::ByteRing;

    #[test]
    fn output_is_read_incrementally_without_splitting_characters() {
        let mut ring = ByteRing::new(16);
        ring.push("ab😀cd".as_bytes()); // 2 + 4 + 2 bytes
        let first = ring.since(0, 4);
        assert_eq!((first.start, first.end, first.text.as_str()), (0, 2, "ab"));
        let next = ring.since(first.end, 64);
        assert_eq!((next.end, next.text.as_str(), next.total), (8, "😀cd", 8));
        // Nothing new: an empty chunk at the end.
        assert_eq!(ring.since(8, 64).text, "");
        // A cut that would split the emoji keeps it whole in the next read.
        let cut = ring.since(1, 3);
        assert_eq!((cut.end, cut.text.as_str()), (2, "b"));
        // Dropped bytes are reported, and reading resumes at the oldest kept.
        ring.push(b"0123456789abcdef");
        let late = ring.since(3, 64);
        assert_eq!((late.start, late.skipped, late.end), (8, 5, 24));
        assert_eq!(late.text, "0123456789abcdef");
        // An offset past the end is clamped.
        assert_eq!(ring.since(99, 4).start, 24);
    }
}

/// A provider written before contract 3.1 does not know a debug
/// configuration's variables or working folder: say so rather than drop
/// them (ADR 0063).
fn options_supported(
    provider: &dyn LanguageProvider,
    options: &crate::debug_requests::LaunchOptions,
) -> Result<(), String> {
    let wanted: Vec<&str> = [
        (!options.env.is_empty()).then_some("environment variables"),
        options.cwd.is_some().then_some("a working folder"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !wanted.is_empty() && provider.contract() < ide_contracts::ContractVersion::new(3, 1) {
        return Err(format!(
            "the debugger of {} cannot take {} (it was written for provider contract {})",
            provider.id(),
            wanted.join(" or "),
            provider.contract()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod masking_tests {
    use super::*;

    #[test]
    fn every_value_is_masked_once_and_the_longest_wins() {
        let secrets = vec![b"abcd".to_vec(), b"ab".to_vec()];
        assert_eq!(mask_bytes(b"x abcd ab a", &secrets), b"x ****** ****** a");
    }

    #[test]
    fn a_prefix_scan_consumes_a_value_that_starts_before_its_end() {
        let secrets = vec![b"secret".to_vec()];
        let (out, used) = mask_prefix(b"0123secret45", &secrets, 6);
        assert_eq!(out, b"0123******");
        assert_eq!(used, 10);
        assert_eq!(secret_overlap(&secrets), 5);
    }
}
