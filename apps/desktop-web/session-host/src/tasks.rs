//! Tasks for the workbench: project discovery, the task list, runs and
//! their output, problems and test results, and the toolchain a project
//! uses. Everything goes through the core, which checks trust (a task runs
//! only in a trusted folder) and its limits (queue, output rings, results).
//!
//! The owner announces any change (discovery, a run's state, results or new
//! output) with one coalesced `tasksChanged`; the page pulls what it shows.
//! Output is read incrementally from byte offsets in bounded chunks, so a
//! chatty task never sends more than the page asks for.

use std::hash::Hash;

use ide_core::ProjectsState;
use ide_core::languages::provider::{
    OutputStream, TaskAction, TaskSeverity, TestOutcome, ToolchainStatus,
};
use ide_core::tasks::{EnvOverride, RunId, RunState, RunView, TaskCommand, TaskConfig, TaskId};
use serde::{Deserialize, Serialize};

use crate::diagnostics::bounded;
use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Largest output chunk per request.
pub const MAX_OUTPUT_CHUNK: usize = 64 * 1024;
/// Problems and test results sent per run (the core keeps at most 2,000).
pub const MAX_RESULTS: usize = 2000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum WireTaskAction {
    Build,
    Check,
    Restore,
    Run,
    Test,
}

impl From<TaskAction> for WireTaskAction {
    fn from(a: TaskAction) -> Self {
        match a {
            TaskAction::Build => Self::Build,
            TaskAction::Check => Self::Check,
            TaskAction::Restore => Self::Restore,
            TaskAction::Run => Self::Run,
            TaskAction::Test => Self::Test,
        }
    }
}

impl From<WireTaskAction> for TaskAction {
    fn from(a: WireTaskAction) -> Self {
        match a {
            WireTaskAction::Build => Self::Build,
            WireTaskAction::Check => Self::Check,
            WireTaskAction::Restore => Self::Restore,
            WireTaskAction::Run => Self::Run,
            WireTaskAction::Test => Self::Test,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireDiscovery {
    NotRequested,
    Discovering,
    Ready {
        projects: usize,
        /// Providers that could not read their projects.
        failures: Vec<String>,
        truncated: bool,
    },
    Failed {
        message: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTask {
    pub id: String,
    pub label: String,
    pub action: WireTaskAction,
    pub project: Option<String>,
    pub custom: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireRunState {
    Queued,
    Starting,
    Running,
    Cancelling,
    Exited { success: bool, status: String },
    Cancelled,
    Failed { reason: String },
}

impl From<&RunState> for WireRunState {
    fn from(s: &RunState) -> Self {
        match s {
            RunState::Queued => Self::Queued,
            RunState::Starting => Self::Starting,
            RunState::Running => Self::Running,
            RunState::Cancelling => Self::Cancelling,
            RunState::Exited {
                success, status, ..
            } => Self::Exited {
                success: *success,
                status: status.clone(),
            },
            RunState::Cancelled => Self::Cancelled,
            RunState::Failed(reason) => Self::Failed {
                reason: bounded(reason),
            },
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireRun {
    /// Decimal run id.
    pub run: String,
    pub task: String,
    pub label: String,
    pub action: WireTaskAction,
    pub state: WireRunState,
    /// "provider rust" or "custom command".
    pub provenance: String,
    pub duration_ms: Option<u32>,
    pub problems: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskListReply {
    pub discovery: WireDiscovery,
    pub tasks: Vec<WireTask>,
    /// Oldest first; the core keeps the last few finished runs.
    pub runs: Vec<WireRun>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireTaskSeverity {
    Error,
    Warning,
    Note,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTaskProblem {
    pub severity: WireTaskSeverity,
    /// As the tool printed it.
    pub path: String,
    /// One-based, as tools print them.
    pub line: u32,
    pub column: Option<u32>,
    pub message: String,
    /// Inside the open folder (`open_task_result` can go there).
    pub navigable: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireTestOutcome {
    Passed,
    Failed,
    Skipped,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTestResult {
    pub name: String,
    pub outcome: WireTestOutcome,
    pub message: Option<String>,
    pub navigable: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunResultsReply {
    pub problems: Vec<WireTaskProblem>,
    pub tests: Vec<WireTestResult>,
    /// Lines that looked like results but could not be read.
    pub malformed: Vec<String>,
    /// Results the core did not keep (its limit).
    pub dropped: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireStream {
    Stdout,
    Stderr,
}

/// Output from `start` to `end` (decimal byte offsets in the stream).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutputChunkReply {
    pub start: String,
    pub end: String,
    /// Bytes dropped between the requested offset and `start`.
    pub skipped: String,
    pub text: String,
    /// More output is waiting: ask again from `end`.
    pub more: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireToolchainCandidate {
    pub label: String,
    /// Shown as a hint; the page selects by index, never by path.
    pub path: String,
    pub problem: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainReply {
    /// "Toolchain: Python 3.13" or why it is missing; empty if unknown.
    pub status: String,
    pub candidates: Vec<WireToolchainCandidate>,
    /// Index into `candidates`; `None` with `custom` set means a chosen
    /// path that is not among them.
    pub selected: Option<usize>,
    pub custom: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireResultKind {
    Problem,
    Test,
}

fn parse_run(run: &str) -> Result<RunId, BridgeError> {
    if run.len() > 20 {
        return Err(BridgeError::invalid("run id"));
    }
    run.parse()
        .map(RunId)
        .map_err(|_| BridgeError::invalid("run id"))
}

fn wire_run(v: &RunView) -> WireRun {
    let count = |o: TestOutcome| v.tests.iter().filter(|t| t.result.outcome == o).count();
    WireRun {
        run: v.id.0.to_string(),
        task: v.task.0.clone(),
        label: v.label.clone(),
        action: v.action.into(),
        state: (&v.state).into(),
        provenance: v.provenance.to_string(),
        duration_ms: v
            .duration
            .map(|d| u32::try_from(d.as_millis()).unwrap_or(u32::MAX)),
        problems: v.problems.len(),
        passed: count(TestOutcome::Passed),
        failed: count(TestOutcome::Failed) + count(TestOutcome::Errored),
        skipped: count(TestOutcome::Skipped),
    }
}

impl Owner {
    fn discovery(&self) -> WireDiscovery {
        match self.ide.projects() {
            ProjectsState::NotRequested => WireDiscovery::NotRequested,
            ProjectsState::Discovering => WireDiscovery::Discovering,
            ProjectsState::Ready(report) => WireDiscovery::Ready {
                projects: report.projects.len(),
                failures: report
                    .failures
                    .iter()
                    .map(|(p, m)| bounded(&format!("{p}: {m}")))
                    .collect(),
                truncated: report.truncated,
            },
            ProjectsState::Failed(message) => WireDiscovery::Failed {
                message: bounded(message),
            },
        }
    }

    /// Tasks, runs and discovery. Starts project discovery the first time
    /// (it reads file names and small manifests; nothing runs).
    pub fn task_list(&mut self) -> Result<TaskListReply, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        self.ide.request_projects().map_err(|_| BridgeError::Busy)?;
        Ok(TaskListReply {
            discovery: self.discovery(),
            tasks: self
                .ide
                .task_configs()
                .iter()
                .map(|c| WireTask {
                    id: c.id.0.clone(),
                    label: c.label.clone(),
                    action: c.action.into(),
                    project: c.project.clone(),
                    custom: c.is_custom(),
                })
                .collect(),
            runs: self.ide.task_runs().iter().map(wire_run).collect(),
        })
    }

    fn known_task(&self, task: &str) -> Result<TaskId, BridgeError> {
        let id = TaskId(task.to_owned());
        if self.ide.task_config(&id).is_none() {
            return Err(BridgeError::NotFound("task".into()));
        }
        Ok(id)
    }

    /// Queue a task; the core refuses it in an untrusted folder or when
    /// the queue is full (the message says why).
    pub fn run_task(&mut self, task: &str) -> Result<String, BridgeError> {
        let id = self.known_task(task)?;
        self.ide
            .run_task(&id)
            .map(|r| r.0.to_string())
            .map_err(|m| BridgeError::Refused(bounded(&m)))
    }

    /// Run the build or test task of the project that owns `doc` (or the
    /// first such task), as the Build and Test commands do.
    pub fn run_task_action(
        &mut self,
        action: WireTaskAction,
        doc: Option<&str>,
    ) -> Result<String, BridgeError> {
        let file = match doc {
            Some(doc) => {
                let id = self.document_id(doc)?;
                Some(self.ide.document(id).expect("exists").path.clone())
            }
            None => None,
        };
        // Tasks come from discovery; start it if it has not run.
        let _ = self.ide.request_projects();
        self.ide
            .run_task_action_for(action.into(), file.as_deref())
            .map(|r| r.0.to_string())
            .map_err(|m| BridgeError::Refused(bounded(&m)))
    }

    pub fn cancel_task(&mut self, run: &str) -> Result<(), BridgeError> {
        let run = parse_run(run)?;
        if self.ide.task_run(run).is_none() {
            return Err(BridgeError::NotFound("task".into()));
        }
        self.ide.cancel_task(run);
        Ok(())
    }

    pub fn run_results(&self, run: &str) -> Result<RunResultsReply, BridgeError> {
        let view = self
            .ide
            .task_run(parse_run(run)?)
            .ok_or(BridgeError::NotFound("task".into()))?;
        Ok(RunResultsReply {
            problems: view
                .problems
                .iter()
                .take(MAX_RESULTS)
                .map(|p| WireTaskProblem {
                    severity: match p.diagnostic.severity {
                        TaskSeverity::Error => WireTaskSeverity::Error,
                        TaskSeverity::Warning => WireTaskSeverity::Warning,
                        TaskSeverity::Note => WireTaskSeverity::Note,
                    },
                    path: p.diagnostic.path.display().to_string(),
                    line: p.diagnostic.line,
                    column: p.diagnostic.column,
                    message: bounded(&p.diagnostic.message),
                    navigable: p.location.is_some(),
                })
                .collect(),
            tests: view
                .tests
                .iter()
                .take(MAX_RESULTS)
                .map(|t| WireTestResult {
                    name: bounded(&t.result.name),
                    outcome: match t.result.outcome {
                        TestOutcome::Passed => WireTestOutcome::Passed,
                        // The frozen wire vocabulary has no `errored`: an
                        // error is shown as a failure (Phase 3 026).
                        TestOutcome::Failed | TestOutcome::Errored => WireTestOutcome::Failed,
                        TestOutcome::Skipped => WireTestOutcome::Skipped,
                    },
                    message: t.result.message.as_deref().map(bounded),
                    navigable: t.location.is_some() && t.result.location.is_some(),
                })
                .collect(),
            malformed: view
                .malformed
                .iter()
                .take(100)
                .map(|m| bounded(m))
                .collect(),
            dropped: view.dropped_items,
        })
    }

    /// Output of one stream from `offset` (decimal) on, at most
    /// [`MAX_OUTPUT_CHUNK`] bytes.
    pub fn task_output(
        &self,
        run: &str,
        stream: WireStream,
        offset: &str,
    ) -> Result<OutputChunkReply, BridgeError> {
        let run = parse_run(run)?;
        if offset.len() > 20 {
            return Err(BridgeError::invalid("offset"));
        }
        let offset: u64 = offset.parse().map_err(|_| BridgeError::invalid("offset"))?;
        let stream = match stream {
            WireStream::Stdout => OutputStream::Stdout,
            WireStream::Stderr => OutputStream::Stderr,
        };
        let chunk = self
            .ide
            .task_output_since(run, stream, offset, MAX_OUTPUT_CHUNK)
            .ok_or(BridgeError::NotFound("task".into()))?;
        Ok(OutputChunkReply {
            start: chunk.start.to_string(),
            end: chunk.end.to_string(),
            skipped: chunk.skipped.to_string(),
            more: chunk.end < chunk.total,
            text: chunk.text,
        })
    }

    /// Go to a problem or failed test of a run (`navigate` follows).
    pub fn open_task_result(
        &mut self,
        run: &str,
        kind: WireResultKind,
        index: usize,
    ) -> Result<(), BridgeError> {
        let run = parse_run(run)?;
        let view = self
            .ide
            .task_run(run)
            .ok_or(BridgeError::NotFound("task".into()))?;
        let len = match kind {
            WireResultKind::Problem => view.problems.len(),
            WireResultKind::Test => view.tests.len(),
        };
        if index >= len {
            return Err(BridgeError::invalid("result index"));
        }
        let events = match kind {
            WireResultKind::Problem => self.ide.open_task_problem(run, index),
            WireResultKind::Test => self.ide.open_task_test(run, index),
        };
        self.handle_ide_events(events);
        Ok(())
    }

    fn known_project(&self, project: &str) -> Result<(), BridgeError> {
        match self.ide.projects() {
            ProjectsState::Ready(r) if r.projects.iter().any(|p| p.id == project) => Ok(()),
            _ => Err(BridgeError::NotFound("task".into())),
        }
    }

    /// The project's toolchain line and the toolchains it can use. Reading
    /// them touches the disk; nothing is run.
    pub fn task_toolchain(&self, project: &str) -> Result<ToolchainReply, BridgeError> {
        self.known_project(project)?;
        let status = match self.ide.toolchain_status(project) {
            Some(Ok(ToolchainStatus::Found { name, version, .. })) => {
                format!("Toolchain: {name} {}", version.unwrap_or_default())
                    .trim_end()
                    .to_owned()
            }
            Some(Ok(ToolchainStatus::Missing { name, guidance })) => {
                format!("Toolchain missing ({name}): {guidance}")
            }
            Some(Err(err)) => format!("Toolchain unknown: {err}"),
            None => String::new(),
        };
        let candidates = self.ide.toolchain_candidates(project);
        let chosen = self.ide.selected_toolchain(project);
        let selected = chosen.and_then(|p| candidates.iter().position(|c| c.path == p));
        Ok(ToolchainReply {
            status: bounded(&status),
            custom: match (chosen, selected) {
                (Some(p), None) => Some(p.display().to_string()),
                _ => None,
            },
            selected,
            candidates: candidates
                .iter()
                .map(|c| WireToolchainCandidate {
                    label: c.label.clone(),
                    path: c.path.display().to_string(),
                    problem: c.problem.clone(),
                })
                .collect(),
        })
    }

    /// Use candidate `index` for the project (`None`: the default).
    pub fn select_toolchain(
        &mut self,
        project: &str,
        index: Option<usize>,
    ) -> Result<(), BridgeError> {
        self.known_project(project)?;
        let path = match index {
            Some(i) => {
                let candidates = self.ide.toolchain_candidates(project);
                let candidate = candidates
                    .get(i)
                    .ok_or_else(|| BridgeError::invalid("toolchain index"))?;
                if let Some(problem) = &candidate.problem {
                    return Err(BridgeError::Refused(problem.clone()));
                }
                Some(candidate.path.clone())
            }
            None => None,
        };
        self.ide
            .select_toolchain(project, path.as_deref())
            .map_err(|m| BridgeError::Refused(bounded(&m)))?;
        Ok(())
    }

    /// What `tasksChanged` followed before the core marked task changes
    /// (PF-004); kept for the test that no change goes unmarked.
    #[cfg(test)]
    pub(crate) fn tasks_fingerprint(&self) -> u64 {
        use std::hash::Hasher as _;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.discovery().hash(&mut h);
        for c in self.ide.task_configs() {
            c.id.0.hash(&mut h);
            c.label.hash(&mut h);
        }
        for r in self.ide.task_runs() {
            wire_run(&r).hash(&mut h);
            self.ide.task_output_totals(r.id).hash(&mut h);
            r.malformed.len().hash(&mut h);
        }
        h.finish()
    }
}

/// An environment variable in the task editor. A secret's value is never
/// sent to the page: `value` is `None`, and saving `None` keeps it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireEnv {
    pub name: String,
    pub value: Option<String>,
    pub secret: bool,
}

/// A task as the editor shows it. Arguments are passed exactly as written,
/// one per entry (no shell). For a provider task only the label, extra
/// arguments, folder and environment can change.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireTaskDraft {
    /// `None` for a new command.
    pub id: Option<String>,
    pub label: String,
    pub action: WireTaskAction,
    /// The program of a custom command; `None` for a provider task.
    pub program: Option<String>,
    /// Who provides the command (read-only), for a provider task.
    pub provider: Option<String>,
    pub args: Vec<String>,
    /// Folder relative to the workspace root; empty for the default.
    pub cwd: String,
    pub env: Vec<WireEnv>,
}

/// Arguments and variables a draft may carry (the core also bounds bytes).
pub const MAX_DRAFT_ITEMS: usize = 256;

impl Owner {
    pub fn task_draft(&self, task: &str) -> Result<WireTaskDraft, BridgeError> {
        let id = self.known_task(task)?;
        let config = self.ide.task_config(&id).expect("known");
        let (program, provider, args) = match &config.command {
            TaskCommand::Custom { program, args } => (Some(program.clone()), None, args.clone()),
            TaskCommand::Provider { provider, .. } => {
                (None, Some(provider.to_string()), config.extra_args.clone())
            }
            // Never in the task list: a run configuration of the person's.
            TaskCommand::Service { service, .. } => (None, Some(service.clone()), Vec::new()),
        };
        Ok(WireTaskDraft {
            id: Some(config.id.0.clone()),
            label: config.label.clone(),
            action: config.action.into(),
            program,
            provider,
            args,
            cwd: config
                .cwd
                .as_ref()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
            env: config
                .env
                .iter()
                .map(|e| WireEnv {
                    name: e.name.clone(),
                    value: (!e.secret).then(|| e.value.clone()),
                    secret: e.secret,
                })
                .collect(),
        })
    }

    /// Add a command or change a task; the core checks names, arguments,
    /// the folder (inside the workspace) and the environment.
    pub fn save_task(&mut self, draft: WireTaskDraft) -> Result<String, BridgeError> {
        if draft.args.len() > MAX_DRAFT_ITEMS || draft.env.len() > MAX_DRAFT_ITEMS {
            return Err(BridgeError::invalid("too many arguments or variables"));
        }
        let base = match &draft.id {
            Some(id) => Some(
                self.ide
                    .task_config(&self.known_task(id)?)
                    .expect("known")
                    .clone(),
            ),
            None => None,
        };
        let mut env = Vec::with_capacity(draft.env.len());
        for var in draft.env.iter().filter(|v| !v.name.trim().is_empty()) {
            let name = var.name.trim().to_owned();
            let value = match &var.value {
                Some(value) => value.clone(),
                // A secret the page never saw: keep the stored value.
                None => base
                    .as_ref()
                    .and_then(|b| b.env.iter().find(|e| e.name == name && e.secret))
                    .map(|e| e.value.clone())
                    .ok_or_else(|| BridgeError::invalid(format!("no value for {name}")))?,
            };
            env.push(EnvOverride {
                name,
                value,
                secret: var.secret,
            });
        }
        let mut config = base.clone().unwrap_or_else(|| {
            TaskConfig::custom(
                draft.label.clone(),
                draft.action.into(),
                draft.program.clone().unwrap_or_default(),
            )
        });
        config.label = draft.label.trim().to_owned();
        if config.is_custom() {
            config.action = draft.action.into();
            config.command = TaskCommand::Custom {
                program: draft
                    .program
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                args: draft.args,
            };
        } else {
            config.extra_args = draft.args;
        }
        let cwd = draft.cwd.trim();
        config.cwd = (!cwd.is_empty()).then(|| std::path::PathBuf::from(cwd));
        config.env = env;
        let result = match base {
            Some(_) => {
                let id = config.id.0.clone();
                self.ide.update_task(config).map(|()| id)
            }
            None => self.ide.add_custom_task(config).map(|id| id.0),
        };
        result.map_err(|m| BridgeError::Refused(bounded(&m)))
    }

    pub fn remove_task(&mut self, task: &str) -> Result<(), BridgeError> {
        let id = self.known_task(task)?;
        self.ide
            .remove_custom_task(&id)
            .map_err(|m| BridgeError::Refused(bounded(&m)))
    }
}
