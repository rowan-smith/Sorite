//! A task to run and what came of it, as values (P4-040, SI-4 and SI-7).
//!
//! The composition root takes a [`TaskConfig`] from whoever wants a
//! program run (a profile, a test run), gives it to `tasks`, and hands
//! back a state and results. Neither side sees the other.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use ide_languages::provider::{ProviderId, TaskAction, TaskDescriptor, TaskDiagnostic, TestResult};
use ide_languages::testing::TestSelection;

use crate::problem_format::ProblemFormat;

/// Stable identity of a task configuration within a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(pub String);

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where the command comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskCommand {
    /// Resolved by the provider when the task starts.
    Provider {
        provider: ProviderId,
        project: String,
        task: String,
    },
    /// A command the user configured: a program (a name looked up on
    /// `PATH`, or a path) and its arguments.
    Custom { program: String, args: Vec<String> },
    /// A service provider's declared command for a run configuration
    /// (DS-005), checked and complete: nothing is looked up or inherited.
    Service {
        connection: ide_contracts::ServiceConnectionId,
        /// The full id of the service kind.
        service: String,
        program: PathBuf,
        args: Vec<String>,
        /// What the program's installation needs.
        env: Vec<(String, String)>,
        /// What it reads from its input.
        input: Option<ide_contracts::services::ExecBody>,
        /// Folders it writes in its output, and the ones they are here.
        folders: Vec<(String, PathBuf)>,
    },
}

/// An environment variable set for a task. Values marked secret are masked
/// in the UI and never logged or shared.
#[derive(Clone, PartialEq, Eq)]
pub struct EnvOverride {
    pub name: String,
    pub value: String,
    pub secret: bool,
}

impl fmt::Debug for EnvOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnvOverride")
            .field("name", &self.name)
            .field("value", &if self.secret { "***" } else { &self.value })
            .field("secret", &self.secret)
            .finish()
    }
}

/// A runnable task and the user's adjustments to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskConfig {
    pub id: TaskId,
    pub label: String,
    pub action: TaskAction,
    /// [`ProjectDescriptor::id`], for provider tasks.
    pub project: Option<String>,
    pub target: Option<String>,
    pub command: TaskCommand,
    /// Added after the provider's arguments (provider tasks only; a custom
    /// command has its own arguments).
    pub extra_args: Vec<String>,
    /// Working directory relative to the workspace root; `None` uses the
    /// provider's (or the root, for custom tasks).
    pub cwd: Option<PathBuf>,
    pub env: Vec<EnvOverride>,
    /// The build configuration (provider tasks only); one the project's
    /// model lists.
    pub configuration: Option<String>,
    /// Run in a terminal, where the program can read input. Its output is
    /// the terminal's: the run keeps none and reads no problems from it.
    pub terminal: bool,
    /// How the command writes problems (not for provider tasks, whose
    /// provider knows).
    pub problems: Option<ProblemFormat>,
}

impl TaskConfig {
    /// A custom command with no arguments, run in the workspace root.
    pub fn custom(
        label: impl Into<String>,
        action: TaskAction,
        program: impl Into<String>,
    ) -> Self {
        Self {
            id: TaskId(String::new()),
            label: label.into(),
            action,
            project: None,
            target: None,
            command: TaskCommand::Custom {
                program: program.into(),
                args: Vec::new(),
            },
            extra_args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            configuration: None,
            terminal: false,
            problems: None,
        }
    }

    pub fn is_custom(&self) -> bool {
        matches!(self.command, TaskCommand::Custom { .. })
    }

    /// It belongs to a folder, not to a project.
    pub(crate) fn is_service(&self) -> bool {
        matches!(self.command, TaskCommand::Service { .. })
    }

    pub(crate) fn is_of_folder(&self) -> bool {
        !matches!(self.command, TaskCommand::Provider { .. })
    }

    /// Whether this is `task` as its provider describes it now, whatever
    /// the user adjusted. Its id follows from its command.
    pub(crate) fn is_of(&self, task: &TaskDescriptor) -> bool {
        matches!(
            &self.command,
            TaskCommand::Provider { provider, project, task: id }
                if *provider == task.provider && *project == task.project && *id == task.id
        ) && self.label == task.label
            && self.action == task.action
            && self.target == task.target
    }

    pub(crate) fn from_descriptor(task: &TaskDescriptor) -> Self {
        Self {
            id: TaskId(format!("{}#{}#{}", task.provider, task.project, task.id)),
            label: task.label.clone(),
            action: task.action,
            project: Some(task.project.clone()),
            target: task.target.clone(),
            command: TaskCommand::Provider {
                provider: task.provider.clone(),
                project: task.project.clone(),
                task: task.id.clone(),
            },
            extra_args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            configuration: None,
            terminal: false,
            problems: None,
        }
    }
}

/// Where a run is in its life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Queued,
    /// Being resolved, checked and started.
    Starting,
    Running,
    /// Asked to stop; killed after the grace period.
    Cancelling,
    Exited {
        code: Option<i32>,
        success: bool,
        /// e.g. "exit code 1" or "signal 9".
        status: String,
    },
    Cancelled,
    /// Never started, or lost: the reason.
    Failed(String),
}

impl RunState {
    /// The run ended (exited, failed to start or was stopped).
    pub fn is_finished(&self) -> bool {
        !self.is_active()
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self,
            RunState::Queued | RunState::Starting | RunState::Running | RunState::Cancelling
        )
    }

    pub fn label(&self) -> String {
        match self {
            RunState::Queued => "queued".into(),
            RunState::Starting => "starting".into(),
            RunState::Running => "running".into(),
            RunState::Cancelling => "cancelling".into(),
            RunState::Exited { status, .. } => status.clone(),
            RunState::Cancelled => "cancelled".into(),
            RunState::Failed(reason) => format!("failed: {reason}"),
        }
    }
}

/// A diagnostic from task output, with its path checked against the
/// workspace. `location` is `None` when the path is outside it (or could
/// not be resolved); the problem is still listed, but not navigable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskProblem {
    pub diagnostic: TaskDiagnostic,
    pub location: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTest {
    pub result: TestResult,
    pub location: Option<PathBuf>,
}

/// What a finished test task left (Phase 3 026).
#[derive(Debug, Clone)]
pub(crate) struct FinishedTests {
    pub(crate) state: RunState,
    pub(crate) results: Vec<TaskTest>,
    pub(crate) discovered: Vec<ide_languages::testing::TestItem>,
    pub(crate) dropped: usize,
    pub(crate) problems: usize,
    pub(crate) malformed: usize,
    pub(crate) duration: Option<Duration>,
}

/// Listing tests or running them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TestRunKind {
    List,
    Run(TestSelection),
    /// The build before debugging, then the debug session.
    Debug(TestSelection),
    /// A run with the ecosystem's coverage tool (Phase 3 027): results
    /// as [`TestRunKind::Run`]; the coverage itself is in
    /// [`crate::coverage`].
    Coverage(TestSelection),
}
