//! Task contracts: what a provider returns for build, check, restore, run
//! and test, and how it turns the tool's output into structured results.
//!
//! The provider only *describes* a command ([`Invocation`]) and supplies an
//! [`OutputParser`]. The host validates trust, scope, the executable and the
//! environment, runs it under the process supervisor, bounds the output and
//! decides which parsed results to keep. A parser reports only what the tool
//! printed; an exit code alone never becomes a diagnostic or a test result.

use std::fmt;
use std::path::PathBuf;

use crate::provider::Invocation;

/// What a task does. Hosts use it for grouping and for the default
/// "build"/"test" shortcuts; it does not change how the task runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TaskAction {
    Build,
    Check,
    Restore,
    Run,
    Test,
}

impl TaskAction {
    pub const ALL: [TaskAction; 5] = [
        TaskAction::Build,
        TaskAction::Check,
        TaskAction::Restore,
        TaskAction::Run,
        TaskAction::Test,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TaskAction::Build => "Build",
            TaskAction::Check => "Check",
            TaskAction::Restore => "Restore",
            TaskAction::Run => "Run",
            TaskAction::Test => "Test",
        }
    }
}

/// Which output stream a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskSeverity {
    Error,
    Warning,
    Note,
}

/// A problem the tool reported. `path` is as printed: relative paths are
/// resolved by the host against the task's working directory and must stay
/// inside the workspace to be navigable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDiagnostic {
    pub path: PathBuf,
    /// One-based, as tools print them.
    pub line: u32,
    pub column: Option<u32>,
    pub severity: TaskSeverity,
    pub message: String,
    /// The tool that reported it (`rustc`, `clippy`), when the output
    /// says (P4-016, contract 3.17).
    pub source: Option<String>,
    /// The rule code (`E0308`, `CS0103`), when the output says.
    pub code: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestOutcome {
    Passed,
    /// An assertion failed.
    Failed,
    Skipped,
    /// The test could not run to an assertion (an error in setup, an
    /// uncaught exception the tool reports as an error, not a failure).
    Errored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    pub outcome: TestOutcome,
    /// Failure message or reason for skipping, as printed.
    pub message: Option<String>,
    /// Where the failure was reported, if the tool printed it.
    pub location: Option<(PathBuf, u32)>,
    /// How long it took, if the tool printed it.
    pub duration: Option<std::time::Duration>,
    /// The failure's stack trace or captured output, as printed (the host
    /// bounds it).
    pub details: Option<String>,
    /// Which case of a parametrised test it is, as printed (`2-3-5`,
    /// `x: 1, y: 2`). Results of one name with different cases are one
    /// test.
    pub case: Option<String>,
}

impl TestResult {
    /// A result with only a name and an outcome.
    pub fn new(name: impl Into<String>, outcome: TestOutcome) -> Self {
        Self {
            name: name.into(),
            outcome,
            message: None,
            location: None,
            duration: None,
            details: None,
            case: None,
        }
    }
}

/// Results a parser produced for one line (or at the end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedItem {
    Diagnostic(TaskDiagnostic),
    Test(TestResult),
    /// The line looked like a result but could not be read; counted and
    /// shown, never guessed.
    Malformed(String),
    /// A file the tool reported building (for example a test or binary
    /// executable), for debugging and running without guessing paths.
    Artifact(BuildArtifact),
    /// Files the tool says it made in this build, and did not take from an
    /// earlier one (contract 3.51), with the manifest of the package they
    /// are of, if it says so (contract 3.56).
    Made {
        files: Vec<PathBuf>,
        manifest: Option<PathBuf>,
    },
    /// Files, and folders with all in them, that the tool is done with for
    /// this build, whoever made them (contract 3.51).
    Done(Vec<PathBuf>),
    /// A test the tool listed (a test listing task, Phase 3 026).
    Discovered(crate::testing::TestItem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildArtifact {
    /// Target name as the tool reports it.
    pub target: String,
    /// e.g. `bin`, `lib`, `test`.
    pub kind: String,
    pub executable: PathBuf,
    /// Built as a test harness.
    pub test: bool,
    /// Nothing had to be built, where the tool says (contract 3.45).
    pub fresh: bool,
}

/// Turns a tool's output into structured results. Called with each line
/// (without the line ending, possibly truncated by the host) in the order
/// the host read it; stdout and stderr are interleaved as they arrive, so
/// their relative order is not the order the tool wrote them unless the
/// parser asks for [`OutputParser::merged_output`].
pub trait OutputParser: Send + fmt::Debug {
    fn line(&mut self, stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>);

    /// The parser needs stdout and stderr in the order the tool wrote them
    /// (for example a header on stderr that names whose output follows on
    /// stdout). The host then reads both through one pipe and every line
    /// arrives as [`OutputStream::Stdout`]. Since contract 3.11.
    fn merged_output(&self) -> bool {
        false
    }

    /// The process ended; flush anything pending (for example a multi-line
    /// diagnostic).
    fn finish(&mut self, _out: &mut Vec<ParsedItem>) {}
}

/// For tools whose output has no structure Sorite knows: raw output only.
#[derive(Debug, Default, Clone, Copy)]
pub struct RawOutput;

impl OutputParser for RawOutput {
    fn line(&mut self, _stream: OutputStream, _line: &str, _out: &mut Vec<ParsedItem>) {}
}

/// Something a task's program expects to find when it starts, and does not
/// make itself (contract 3.41). It must lie inside the project's workspace
/// folder or the system's temporary folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preparation {
    /// A folder, with the ones above it.
    Folder(PathBuf),
    /// An empty file, with the folders above it.
    EmptyFile(PathBuf),
}

/// A resolved task: the command and the parser for its output. Resolving
/// changes nothing on disk: it also happens in folders nobody trusted, to
/// learn which program a task needs.
#[derive(Debug)]
pub struct TaskPlan {
    pub invocation: Invocation,
    /// Made by the host right before it starts the program.
    pub prepare: Vec<Preparation>,
    pub parser: Box<dyn OutputParser>,
}

/// How a run configuration wants a task resolved (contract 3.37).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskOptions {
    /// Build in this configuration, one the project's model lists.
    pub configuration: Option<String>,
    /// The program runs in a terminal: its output is for the person, not
    /// for the parser, so a tool is not asked for a machine format.
    pub terminal: bool,
}

impl TaskOptions {
    /// The refusal of a task that has no build configurations.
    pub fn refuse_configuration(&self, configuration: &str) -> crate::provider::ProviderError {
        crate::provider::ProviderError::Invalid(format!(
            "this task cannot be built in the configuration `{configuration}`; clear the build configuration"
        ))
    }
}
