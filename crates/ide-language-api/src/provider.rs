//! Language provider contracts.
//!
//! A *provider* is trusted code compiled into the IDE that answers one kind
//! of language question: where projects are, which toolchain is installed,
//! which language server gives semantics, which tasks a project offers and
//! how to launch a debugger. Extension manifests are data: a language
//! contribution names providers by [`ProviderId`], and the host resolves
//! those names against its registry. A manifest can never name an
//! executable or load code.
//!
//! Every method is synchronous and UI-free. Hosts call them from background
//! workers with a [`CancelToken`], over a bounded [`WorkspaceSnapshot`], and
//! treat [`ProviderError::Unsupported`] as an explicit "not available".

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::capability::CapabilitySet;
use crate::language::LanguageId;
use crate::predict::{PredictInput, PredictResult, Value};
use crate::server::ServerConfig;
use crate::snapshot::WorkspaceSnapshot;
use crate::task::{TaskAction, TaskPlan};

/// Version of the provider contract implemented by this build. A language
/// contribution declares the version it was written for and is refused if
/// it is newer.
/// Version 2 added task actions and output parsers ([`TaskPlan`]);
/// version 3 added prediction ([`LanguageProvider::predict`]); 3.1 added the
/// debuggee's environment and working folder to [`DebugConfig`]; 3.2 added
/// adapters that are servers ([`AdapterTransport`]) and their child
/// sessions; 3.3 added the tests role ([`ProviderRole::Tests`],
/// [`crate::testing`]) and module debugging; 3.4 added coverage runs
/// ([`LanguageProvider::coverage`], [`crate::testing::CoverageSetup`]); 3.5
/// added the dependencies role ([`ProviderRole::Dependencies`],
/// [`crate::dependencies`], with package details in
/// [`crate::dependencies::PackageInfo`]); 3.6 added package operations
/// ([`LanguageProvider::plan_package`], [`crate::packages`]); 3.7 added
/// incomplete audits and unavailability markers to package operations; 3.8
/// added profiling ([`ProviderRole::Profiling`],
/// [`LanguageProvider::profile`], [`crate::profiling`]); 3.9 added capture
/// conversion ([`crate::profiling::ProfilePlan::convert`]) and frame
/// locations ([`LanguageProvider::locate_profile_frames`]); 3.10 added
/// `perf script` captures ([`crate::profiling::CaptureFormat::PerfScript`]);
/// 3.11 added [`crate::task::OutputParser::merged_output`]; 3.12 added
/// in-process analysers ([`ProviderRole::Analysis`],
/// [`LanguageProvider::analyser`], [`crate::analysis`], ADR 0095); 3.13
/// made analyser formatting return [`crate::analysis::FormatOutcome`]
/// (complete, partial, unchanged or refused, with bounded skipped
/// regions). Only compiled-in bundled providers implement the analysis
/// role, so the changed signature has no implementer outside this
/// repository. 3.14 added string-literal codecs for embedded languages
/// ([`ProviderRole::Literals`], [`LanguageProvider::literal_codec`],
/// [`crate::embedded`], ADR 0096). 3.15 added the debug adapter's version
/// ([`LaunchPlan::adapter_version`]) for the agent inspection policy (ADR
/// 0077); 3.16 added the probed version of a resolved tool
/// ([`ResolvedTool::version`], [`ResolvedTools::version`]) so providers
/// can report it. 3.17 added the logical project model's facts
/// ([`ProjectDescriptor::model`], [`crate::project_model`], P4-007) and
/// evaluated models ([`LanguageProvider::evaluation_step`], P4-008).
/// 3.18 added inspection families ([`LanguageProvider::inspections`],
/// [`crate::inspections`]) with in-source suppression forms, and the tool
/// and rule code of a task diagnostic ([`crate::task::TaskDiagnostic`]),
/// P4-016. 3.19 added unused-code rules and the constructs that lower
/// their trust ([`LanguageProvider::unused_code`]) and the unused
/// dependency query ([`crate::packages::PackageRequest::Unused`]), P4-017.
/// 3.20 added framework modules ([`LanguageProvider::framework_modules`],
/// [`crate::frameworks`]), P4-020. 3.23 added allocation profiles
/// ([`crate::profiling::ProfileRequest::kind`]), Massif captures and
/// conversions that write a file ([`crate::profiling::ProfileConversion::output`]),
/// P4-025. 3.24 added module launches ([`DebugRequest::Module`], Python's
/// `python -m`), P4-026. 3.25 added experimental alternatives to
/// a language's server ([`LanguageProvider::experimental`]) and servers
/// that are told which project to open ([`LanguageProvider::open_project`],
/// [`crate::ServerStartup`]), ADR 0108 stage 1. 3.26 added endpoint attach
/// ([`DebugRequest::Connect`], [`AdapterTransport::Endpoint`], loopback
/// only), P4-026. 3.27 added query facts ([`LanguageProvider::queries`])
/// and Sorite's own extensions of a server ([`crate::ServerExtension`]),
/// ADR 0108 stage 2. 3.28 added the diagnostics prediction reads as
/// hazards ([`LanguageProvider::prediction_hazards`],
/// [`crate::predict::PredictionHazard`]), P4-027. 3.29 added semantic
/// readiness ([`crate::ServerReadiness`] in [`crate::ServerConfig`]), the
/// P4-027 checkpoint correction. 3.30 added readiness from a message
/// ([`crate::ServerReadiness::Message`]), the P4-034 checkpoint condition.
/// 3.31 added the check a server runs after a save
/// ([`crate::ServerConfig::save_check`]), P4-034B. 3.32 added
/// lexical highlighting for languages without a grammar
/// ([`LanguageProvider::highlighter`]), P4-035. 3.33 added code actions
/// grouped behind a client-side menu
/// ([`LanguageProvider::action_groups`]), P4-035. 3.34 added the language
/// version a file is written in ([`LanguageProvider::language_version`]),
/// P4-035. 3.35 added what framework support contributes: configuration
/// keys and where they are written
/// ([`crate::relations::RelationProvider::key_prompt`]) and run
/// configurations ([`crate::frameworks::FrameworkModule::run`]), P4-035. 3.36 added
/// what a server lacks to run ([`crate::ServerConfig::runtime_gap`]),
/// and 3.37 how a run configuration wants its task and its debugger
/// ([`LanguageProvider::resolve_task_with`],
/// [`LanguageProvider::debug_adapters`]), P4-037. 3.38 added the toolchain
/// a project uses while none is chosen
/// ([`LanguageProvider::default_toolchain`]), the folders a chosen one puts
/// on `PATH` ([`LanguageProvider::toolchain_folders`]) and the fact an
/// evaluation reports about it
/// ([`crate::project_model::REPORTED_TOOLCHAIN`]), and how a server is asked
/// for one build of a file that several compile
/// ([`crate::DocumentContexts`]), P4-037. 3.39 added the tools that belong
/// to a chosen toolchain ([`LanguageProvider::toolchain_tools`]), P4-037.
/// 3.40 added what a project asks of its build that a provider does not do
/// ([`LanguageProvider::build_limits`]), P4-037. 3.41 added what a task's
/// program expects to find ([`crate::TaskPlan::prepare`]), so that resolving
/// a task changes nothing on disk, P4-037. 3.42 added what a debugger can say
/// about blocked threads and tasks ([`LanguageProvider::thread_waits`],
/// [`LanguageProvider::task_query`], [`LanguageProvider::read_tasks`]),
/// P4-037. 3.43 added debugging a page in a browser
/// ([`DebugRequest::Page`]), P4-037. 3.44 added recording a program that
/// runs already ([`LanguageProvider::records_running`],
/// [`LanguageProvider::attach_profile`]), P4-037A. 3.45 added the builds and
/// test runs an agent may start and what decides which code they run
/// ([`LanguageProvider::agent_build`], [`LanguageProvider::agent_tests`],
/// [`LanguageProvider::build_inputs`]), AG-020. 3.46 added the files that
/// would count if they were there and the folders of the packages compiled
/// ([`crate::build_definition::BuildDefinition::absent`]), after the
/// independent review of AG-020. 3.47 added why a debugger is not asked for
/// every thread's call stack ([`LanguageProvider::stacks_on_request`]),
/// P4-042. 3.48 added the names an analyser finds in a text and the quick fix
/// of a diagnostic ([`crate::analysis::AnalysisResult::names`],
/// [`crate::analysis::AnalysisDiagnostic::fix`]), DS-014. 3.49 added the
/// further projects a running server loads ([`crate::ProjectOf`]), P4H-004.
/// 3.50 has an agent's build write to a folder it is given
/// ([`LanguageProvider::agent_build`]), AG-020. 3.51 has the provider say
/// what a build explains in that folder
/// ([`crate::build_definition::BuildResults`]) and the parser name what was
/// made ([`crate::task::ParsedItem::Made`]), after its first review. 3.52
/// has every such build start in an empty folder, so the provider no longer
/// says what of an earlier one can stay. 3.53 has it say when no build can
/// vouch for its program ([`crate::build_definition::BuildResults::doubt`]).
/// 3.54 has it name the settings that the tool reads for every build
/// ([`crate::build_definition::BuildDefinition::settings`]).
/// 3.55 had it name the manifests that a program was built with; since 3.56
/// the parser does, from the tool's own words
/// ([`crate::task::ParsedItem::Made`]). 3.57 added a server's launch that
/// loads less ahead ([`LanguageProvider::load_less_ahead`]), P4H-010. 3.58
/// has a provider say which uses its server leaves out although it has read
/// the whole project ([`LanguageProvider::leaves_out`]), and adds a launch
/// that checks all of it ([`LanguageProvider::check_whole_project`]), P4E-072.
/// 3.59 has a provider say what its package manager calls a package of the
/// graph, and when two names mean one ([`LanguageProvider::managed_name`],
/// [`LanguageProvider::same_package`]), P4E-041. 3.60 has framework facts
/// say what is registered and who asks for it, and a module by which rules
/// its framework matches the two ([`crate::injection`]), P4E-061. 3.61 has a
/// test result say its case of a parametrised test
/// ([`crate::task::TestResult::case`]), P4E-014. 3.62 has a coverage run note
/// which tests ran each line ([`crate::testing::CoverageSetup::line_tests`]),
/// P4E-049. 3.63 has migrations of a data access framework
/// ([`LanguageProvider::migrations`], [`crate::migrations`]), P4E-015.
/// 3.64 has components of user interfaces
/// ([`crate::frameworks::FrameworkModule::components`], [`crate::components`]),
/// P4E-031. 3.65 has the elements that a file writes
/// ([`LanguageProvider::markup`], [`crate::markup`]), P4E-046. 3.66 has step
/// definitions ([`LanguageProvider::steps`], [`crate::steps`]), P4E-060.
pub const PROVIDER_CONTRACT_VERSION: u32 = 3;

/// The contract a language provider registration names in its
/// [`ide_contracts::ProviderHeader`] (PF-011).
pub const PROVIDER_CONTRACT_ID: &str = "sorite.language.provider";

/// [`PROVIDER_CONTRACT_VERSION`] as a contract version.
pub const PROVIDER_CONTRACT: ide_contracts::ContractVersion =
    ide_contracts::ContractVersion::new(PROVIDER_CONTRACT_VERSION as u16, 66);

/// The version a file's language is compiled as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageVersion {
    /// Comparable within one language: `2024` for a Rust edition, `14` for
    /// C# 14, `313` for Python 3.13. `None` when the project names a
    /// version that has no number (`preview`).
    pub number: Option<u32>,
    /// As shown: "the 2024 edition", "C# 14".
    pub text: String,
    /// Where it comes from: "Cargo.toml", "the default of net10.0".
    pub from: String,
}

/// Stable, qualified provider name: `publisher.extension/local-name`, e.g.
/// `sorite.rust/project`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProviderId(Arc<str>);

impl ProviderId {
    /// Parse and validate a qualified provider id.
    pub fn parse(text: &str) -> Result<Self, ProviderError> {
        let valid_part = |part: &str| {
            !part.is_empty()
                && part.split(['-', '_']).all(|p| {
                    !p.is_empty()
                        && p.chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                })
        };
        let ok = text.len() <= 128
            && text.split_once('/').is_some_and(|(owner, local)| {
                owner.contains('.') && owner.split('.').all(valid_part) && valid_part(local)
            });
        if ok {
            Ok(Self(Arc::from(text)))
        } else {
            Err(ProviderError::Invalid(format!(
                "provider id `{text}` must be `publisher.extension/name` in lowercase"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The `publisher.extension` part.
    pub fn owner(&self) -> &str {
        self.0.split_once('/').map_or(&self.0, |(owner, _)| owner)
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The questions a provider can answer. A language contribution names one
/// provider per role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProviderRole {
    Project,
    Toolchain,
    Semantic,
    Tasks,
    Debug,
    /// Predictive debugging from a paused frame.
    Prediction,
    /// AI context and tools (tasks 008 and 019). No methods yet.
    AiContext,
    /// Test discovery and runs (Phase 3 026).
    Tests,
    /// Dependency graphs from manifests, lockfiles and the ecosystem's
    /// resolver (Phase 3 028).
    Dependencies,
    /// Starting a program under the ecosystem's profiler (Phase 3 031).
    Profiling,
    /// In-process diagnostics, outline, folding, completion and
    /// formatting from text alone (ADR 0095). Trusted bundled providers
    /// only.
    Analysis,
    /// Decoding and encoding the language's string literals, so regions
    /// of other languages inside them can be found and edited (ADR 0096).
    Literals,
}

impl ProviderRole {
    pub const ALL: [ProviderRole; 12] = [
        ProviderRole::Project,
        ProviderRole::Toolchain,
        ProviderRole::Semantic,
        ProviderRole::Tasks,
        ProviderRole::Debug,
        ProviderRole::Prediction,
        ProviderRole::AiContext,
        ProviderRole::Tests,
        ProviderRole::Dependencies,
        ProviderRole::Profiling,
        ProviderRole::Analysis,
        ProviderRole::Literals,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ProviderRole::Project => "project",
            ProviderRole::Toolchain => "toolchain",
            ProviderRole::Semantic => "semantic",
            ProviderRole::Tasks => "tasks",
            ProviderRole::Debug => "debug",
            ProviderRole::Prediction => "prediction",
            ProviderRole::AiContext => "ai_context",
            ProviderRole::Tests => "tests",
            ProviderRole::Dependencies => "dependencies",
            ProviderRole::Profiling => "profiling",
            ProviderRole::Analysis => "analysis",
            ProviderRole::Literals => "literals",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("cancelled")]
    Cancelled,
    /// The provider does not offer this capability. Not a failure.
    #[error("{provider} does not provide {role}")]
    Unsupported {
        provider: ProviderId,
        role: &'static str,
    },
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    /// A registration the host's contract version refuses.
    #[error("{0}")]
    Contract(ide_contracts::ContractError),
}

impl ProviderError {
    pub fn unsupported(provider: &ProviderId, role: ProviderRole) -> Self {
        Self::Unsupported {
            provider: provider.clone(),
            role: role.label(),
        }
    }
}

/// Cooperative cancellation shared between the host and a provider call.
/// The platform's shared token ([`ide_contracts::CancelToken`]); converting
/// either way shares the same flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(ide_contracts::CancelToken);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    /// `Err(Cancelled)` once cancelled, for use with `?`.
    pub fn check(&self) -> Result<(), ProviderError> {
        if self.is_cancelled() {
            Err(ProviderError::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl From<ide_contracts::CancelToken> for CancelToken {
    fn from(token: ide_contracts::CancelToken) -> Self {
        Self(token)
    }
}

impl From<CancelToken> for ide_contracts::CancelToken {
    fn from(token: CancelToken) -> Self {
        token.0
    }
}

/// A file name that marks a project root. `Suffix(".csproj")` matches any
/// file ending in that suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootMarker {
    File(&'static str),
    Suffix(&'static str),
}

impl RootMarker {
    pub fn matches(self, file_name: &str) -> bool {
        match self {
            RootMarker::File(name) => file_name == name,
            RootMarker::Suffix(suffix) => {
                file_name.len() > suffix.len() && file_name.ends_with(suffix)
            }
        }
    }
}

/// A project found in a workspace snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDescriptor {
    /// Stable within a workspace: `provider id` + `#` + relative root.
    pub id: String,
    pub provider: ProviderId,
    pub root: PathBuf,
    pub language: LanguageId,
    pub targets: Vec<ProjectTarget>,
    /// The toolchain the user selected for this project (for example a
    /// Python interpreter), set by the host from saved choices; never
    /// set by discovery.
    pub toolchain: Option<PathBuf>,
    /// Structure for the logical project model: group, source sets,
    /// references, and whether the facts are static or evaluated (P4-007).
    pub model: crate::project_model::ProjectFacts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectTarget {
    pub name: String,
    pub kind: TargetKind,
    /// The package that owns the target, when a project has several. For
    /// .NET, the project file relative to the project root.
    pub package: Option<String>,
    /// Target frameworks, as written (for example `net10.0`); empty when
    /// the ecosystem has none or they could not be read statically.
    pub frameworks: Vec<String>,
    /// Names of other targets this one references directly.
    pub references: Vec<String>,
    /// Facts that could not be read without evaluating the build (for
    /// example a conditional property), shown rather than guessed.
    pub unresolved: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TargetKind {
    /// A package or project file as a whole.
    #[default]
    Package,
    Solution,
    Library,
    Binary,
    Test,
    Example,
}

/// A toolchain the user could select, found without running anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainCandidate {
    pub path: PathBuf,
    /// e.g. `.venv (Python 3.13.1)` or `python3 on PATH`.
    pub label: String,
    /// Why it cannot be used (broken environment), if it cannot.
    pub problem: Option<String>,
}

/// What a toolchain query found. Never installs anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolchainStatus {
    Found {
        name: String,
        path: PathBuf,
        /// `None` when finding the version would mean running a program.
        version: Option<String>,
    },
    Missing {
        name: String,
        guidance: String,
    },
}

/// Installations the host resolved through the shared toolchain service,
/// by probe tool id (`cargo`, `dotnet`, `python`, `lldb-dap`): the one to
/// use first, then the other usable ones. Providers never search `PATH`;
/// a tool absent here was not found, and the host's toolchain view says
/// where it looked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedTools {
    tools: BTreeMap<String, Vec<ResolvedTool>>,
}

/// One usable installation of a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTool {
    pub path: PathBuf,
    /// For people: version and where it came from, e.g. `3.12.1, pyenv`.
    pub label: String,
    /// The version the host's probe confirmed from the installation itself
    /// (the tool's or a sibling's output, or a metadata file; never path
    /// text), when it did (contract 3.16): what a provider reports as
    /// [`LaunchPlan::adapter_version`].
    pub version: Option<String>,
}

impl ResolvedTools {
    /// Most installations kept per tool.
    pub const MAX_PER_TOOL: usize = 32;

    pub fn new() -> Self {
        Self::default()
    }

    /// Add an installation of `tool` after those already listed (a path
    /// listed twice is kept once).
    pub fn push(&mut self, tool: &str, path: PathBuf, label: impl Into<String>) {
        let list = self.tools.entry(tool.to_owned()).or_default();
        if list.len() < Self::MAX_PER_TOOL && !list.iter().any(|t| t.path == path) {
            list.push(ResolvedTool {
                path,
                label: label.into(),
                version: None,
            });
        }
    }

    /// Record the version the host's probe read for `tool` at `path`.
    pub fn set_version(&mut self, tool: &str, path: &Path, version: impl Into<String>) {
        if let Some(t) = self
            .tools
            .get_mut(tool)
            .and_then(|list| list.iter_mut().find(|t| t.path == path))
        {
            t.version = Some(version.into());
        }
    }

    /// The version of the installation to use for `tool`, if known.
    pub fn version(&self, tool: &str) -> Option<&str> {
        self.all(tool).first().and_then(|t| t.version.as_deref())
    }

    /// Put `path` first for `tool` (the project's resolved choice).
    pub fn prefer(&mut self, tool: &str, path: PathBuf, label: impl Into<String>) {
        let list = self.tools.entry(tool.to_owned()).or_default();
        let version = list
            .iter()
            .find(|t| t.path == path)
            .and_then(|t| t.version.clone());
        list.retain(|t| t.path != path);
        list.insert(
            0,
            ResolvedTool {
                path,
                label: label.into(),
                version,
            },
        );
        list.truncate(Self::MAX_PER_TOOL);
    }

    /// The installation to use for `tool`.
    pub fn get(&self, tool: &str) -> Option<&Path> {
        self.all(tool).first().map(|t| t.path.as_path())
    }

    /// Every usable installation of `tool`, the one to use first.
    pub fn all(&self, tool: &str) -> &[ResolvedTool] {
        self.tools.get(tool).map_or(&[], Vec::as_slice)
    }

    /// How a toolchain the person chose is described: its version and
    /// where it comes from, when discovery knows it.
    pub fn describe_selected(&self, tool: &str, path: &Path) -> String {
        let known = self.all(tool).iter().find(|t| t.path == path);
        known.map_or_else(|| "selected".into(), |t| t.label.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }
}

/// Inputs to toolchain discovery: the project, and the installations the
/// host resolved for its ecosystem.
#[derive(Debug, Clone)]
pub struct ToolchainRequest {
    pub project: Option<ProjectDescriptor>,
    pub tools: ResolvedTools,
}

/// Semantic service configuration offered by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticConfig {
    pub server: ServerConfig,
    pub capabilities: CapabilitySet,
}

/// An experimental alternative language server
/// ([`LanguageProvider::experimental`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentalServer {
    /// This provider's id, as `experiments.language_servers` names it.
    pub id: &'static str,
    /// The semantic provider it is used instead of.
    pub replaces: &'static str,
    /// As the Experiments page shows it.
    pub title: &'static str,
    pub description: &'static str,
}

/// A task a project offers, before it is resolved to a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDescriptor {
    /// Stable within the project, e.g. `build` or `test:unit`.
    pub id: String,
    pub label: String,
    pub provider: ProviderId,
    /// [`ProjectDescriptor::id`].
    pub project: String,
    /// A target within the project, when the provider knows targets.
    pub target: Option<String>,
    pub action: TaskAction,
}

/// A typed command: program and arguments are never joined into a shell
/// string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

/// The values a launch profile sets
/// ([`LanguageProvider::launch_profile`], contract 3.35).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchProfile {
    /// Given to the project's run task before the program's arguments (a
    /// tool that would apply a profile itself is told not to). Not used
    /// under the debugger, which starts the built program.
    pub run_args: Vec<String>,
    /// The program's arguments, used when the configuration has none.
    pub args: Vec<String>,
    /// Variables, used unless the configuration sets them.
    pub env: Vec<(String, String)>,
}

/// A debug configuration as the user or a provider describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugConfig {
    pub name: String,
    pub project: Option<String>,
    pub request: DebugRequest,
    /// The project's selected toolchain (for example the interpreter that
    /// runs the program and the adapter).
    pub toolchain: Option<PathBuf>,
    /// Installations resolved by the host (the debug adapter, the runtime).
    pub tools: ResolvedTools,
    /// Variables the debuggee gets on top of what it inherits (a run
    /// configuration's, secrets resolved). Contract 3.1: a provider
    /// passes them to the adapter, or refuses the plan with an error that
    /// says so; it never drops them.
    pub env: BTreeMap<String, String>,
    /// The debuggee's working folder (contract 3.1, same rule); `None`
    /// keeps the provider's choice.
    pub cwd: Option<PathBuf>,
    /// The adapter to use, one of [`LanguageProvider::debug_adapters`]
    /// (contract 3.37; the host checks the name). `None` leaves the
    /// choice to the provider, which never falls back from a named one.
    pub adapter: Option<String>,
}

impl DebugConfig {
    /// An attach cannot change a running process's environment or working
    /// folder: refuse them rather than drop them.
    pub fn check_attach_options(&self) -> Result<(), ProviderError> {
        if matches!(
            self.request,
            DebugRequest::Attach { .. } | DebugRequest::Connect { .. }
        ) && (!self.env.is_empty() || self.cwd.is_some())
        {
            return Err(ProviderError::Invalid(
                "attaching to a running process cannot set its environment variables or working folder".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugRequest {
    Launch {
        program: PathBuf,
        args: Vec<String>,
    },
    Attach {
        process_id: u32,
    },
    /// Run a module of the project by name (contract 3.24), as Python's
    /// `python -m <module>` does. A provider whose language has no such
    /// launch refuses it with [`DebugRequest::module_refused`]; it never
    /// treats it as another request.
    Module {
        module: String,
        args: Vec<String>,
    },
    /// Attach to a program that already listens for a debugger at a
    /// network endpoint (contract 3.26), as `python -m debugpy --listen`
    /// does. The host checks the endpoint before a provider sees it: only
    /// loopback (`127.0.0.1`) is ever passed. A provider whose
    /// adapter cannot connect refuses it with
    /// [`DebugRequest::connect_refused`].
    Connect {
        host: String,
        port: u16,
    },
    /// Open a page in a browser under the debugger (contract 3.43). The
    /// host checks that `url` is an `http` or `https` page on this computer
    /// and makes `profile`, an empty folder it deletes afterwards: the
    /// browser never uses the person's own profile. `root` is the folder
    /// the page's files are served from. A provider that debugs no browser
    /// refuses it with [`DebugRequest::page_refused`].
    Page {
        url: String,
        root: PathBuf,
        profile: PathBuf,
    },
}

impl DebugRequest {
    /// The refusal of a module launch by a provider that has none.
    pub fn module_refused(language: &str) -> ProviderError {
        ProviderError::Invalid(format!(
            "{language} programs are not started as modules; choose a program instead"
        ))
    }

    /// The refusal of an endpoint attach by a provider that has none.
    pub fn connect_refused(language: &str) -> ProviderError {
        ProviderError::Invalid(format!(
            "the {language} debugger does not attach to a network endpoint; attach to a process instead"
        ))
    }

    /// The refusal of a page by a provider that debugs no browser.
    pub fn page_refused(language: &str) -> ProviderError {
        ProviderError::Invalid(format!(
            "the {language} debugger does not debug pages in a browser; choose a JavaScript or TypeScript project"
        ))
    }

    /// Whether `name` is a dotted module name (`pkg.sub.mod`): letters,
    /// digits and underscores, not starting with a digit, at most 256
    /// bytes. Nothing else may reach an interpreter's `-m`.
    pub fn valid_module(name: &str) -> bool {
        name.len() <= 256
            && !name.is_empty()
            && name.split('.').all(|part| {
                let mut chars = part.chars();
                chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
                    && chars.all(|c| c == '_' || c.is_alphanumeric())
            })
    }
}

/// What the debugger host will start: an adapter and its typed launch.
/// Everything adapter-specific is decided here, by the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub adapter: Invocation,
    /// `adapterID` sent in the protocol's `initialize`.
    pub adapter_id: String,
    /// The adapter's version, when the provider knows it (contract 3.15).
    /// The agent inspection policy verifies adapters per version: without
    /// one, an agent cannot debug with this adapter.
    pub adapter_version: Option<String>,
    pub request: DebugRequest,
    /// The adapter's own `launch` (or `attach`) arguments.
    pub arguments: serde_json::Value,
    pub cwd: PathBuf,
    /// Listing the paused frame's locals runs no program code with this
    /// adapter (so the host may list them for prediction without being
    /// asked). `false` when the adapter may call user code to show a
    /// value (for example `__repr__` or a property getter).
    pub locals_without_side_effects: bool,
    /// How the host reaches the adapter (contract 3.2).
    pub transport: AdapterTransport,
}

/// A command the host runs on a language server
/// (`workspace/executeCommand`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub command: String,
    pub arguments: Vec<serde_json::Value>,
}

/// A language server command whose answer fills launch arguments before
/// the debug session starts: each `(from, to)` copies the value at JSON
/// pointer `from` in the answer to the member path `to` (such as
/// `/classPaths`) of [`LaunchPlan::arguments`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerResolve {
    pub command: ServerCommand,
    pub copy: Vec<(String, String)>,
}

/// Bytes a language-server-started adapter wants before any protocol
/// message: `prefix`, the string at JSON pointer `token` in the start
/// command's answer, then `suffix` (java-debug's single-use
/// `JavaDebug-Auth` token). Used only when the answer has that token; the
/// token is never shown or logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerHandshake {
    pub token: String,
    pub prefix: String,
    pub suffix: String,
}

/// How the host reaches a debug adapter (contract 3.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AdapterTransport {
    /// The adapter speaks on its standard input and output.
    #[default]
    Stdio,
    /// The adapter is a server: started from [`LaunchPlan::adapter`], it
    /// prints the loopback port it listens on. Each session is one
    /// connection, and the adapter may ask for child sessions
    /// (`startDebugging`), which join the same server.
    Server,
    /// The adapter lives in `language`'s language server for the project
    /// (as Java's does in JDT LS): the host keeps that server running for
    /// the session, runs `resolve` in order, then `start`, whose answer is
    /// the loopback port to connect to: a number, or an object with `port`
    /// and optionally a loopback `host` and the `handshake` token.
    /// [`LaunchPlan::adapter`] is not started.
    LanguageServer {
        language: String,
        resolve: Vec<ServerResolve>,
        start: ServerCommand,
        handshake: Option<ServerHandshake>,
    },
    /// The adapter already listens at the endpoint of a
    /// [`DebugRequest::Connect`] (contract 3.26; debugpy's `--listen` runs
    /// its own adapter there): the host connects to that loopback port and
    /// starts nothing. Only valid with that request and its port.
    Endpoint,
}

/// Trusted, compiled-in provider code. Methods default to
/// [`ProviderError::Unsupported`]; a provider overrides those for the roles
/// it lists in [`LanguageProvider::roles`].
pub trait LanguageProvider: Send + Sync + fmt::Debug {
    fn id(&self) -> &ProviderId;

    /// The provider contract version this provider was written for.
    fn contract(&self) -> ide_contracts::ContractVersion {
        PROVIDER_CONTRACT
    }

    /// Who supplies it: compiled in, or declared by an extension's
    /// manifest (PF-014), which the host treats as untrusted data.
    fn origin(&self) -> ide_contracts::Origin {
        ide_contracts::Origin::BuiltIn
    }

    fn roles(&self) -> &[ProviderRole];

    /// Files that mark a project root, for locating a root without a
    /// snapshot (for example a file given on the command line).
    fn root_markers(&self) -> &[RootMarker] {
        &[]
    }

    /// Files whose change can change the projects or tasks this provider
    /// discovers (manifests, lockfiles, solution files). The host watches
    /// them and runs discovery again when one changes.
    fn manifest_files(&self) -> &[RootMarker] {
        &[]
    }

    /// Commands of this provider's language server that the editor may
    /// run itself from a code lens. Each must only show locations and take
    /// `[uri, position, locations, ...]` (the VS Code convention); every
    /// other server command is shown but never run.
    fn client_lens_commands(&self) -> &[&'static str] {
        &[]
    }

    /// What this provider's language server can do from the refactoring
    /// catalogue, per operation (P4-014). Operations not listed are not
    /// offered; the host explains that the provider has no such
    /// operation.
    fn refactorings(&self) -> &[crate::refactoring::RefactorEntry] {
        &[]
    }

    /// Server commands the host may run for a refactoring code action
    /// because they only compute an edit and send it back for review
    /// (`workspace/applyEdit`). Every other server command is never run.
    fn refactor_commands(&self) -> &[crate::refactoring::RefactorCommand] {
        &[]
    }

    /// The functions a blocked thread of this language's programs is in, as
    /// its debuggers name them (contract 3.42). Empty: what a thread waits
    /// for is not known, and the host says so.
    fn thread_waits(&self) -> &[crate::concurrency::WaitRule] {
        &[]
    }

    /// Why the host must not read the call stacks of all threads by itself,
    /// for the person (contract 3.47): a debugger that can end when asked.
    /// A thread the person selects is still read.
    fn stacks_on_request(&self) -> Option<&'static str> {
        None
    }

    /// How a paused program lists its own tasks (contract 3.42). Evaluating
    /// it runs code in the program, so the host asks the person first and
    /// never does it for an agent.
    fn task_query(&self) -> Option<crate::concurrency::TaskQuery> {
        None
    }

    /// The tasks in the debugger's answer to [`Self::task_query`].
    fn read_tasks(&self, _answer: &str) -> Result<crate::concurrency::Tasks, String> {
        Err("This language's tasks cannot be read.".into())
    }

    /// The language version (or edition) `file` is compiled as, from the
    /// project's static facts: `None` when it is not known. Never from the
    /// installed toolchain alone, and never by running anything.
    fn language_version(
        &self,
        _project: &ProjectDescriptor,
        _file: &Path,
    ) -> Option<LanguageVersion> {
        None
    }

    /// How this provider's language server groups code actions behind a
    /// menu only its own client opens. Such an entry's command is never
    /// run or sent; the host lists the actions inside it.
    fn action_groups(&self) -> Option<&'static crate::refactoring::ActionGroups> {
        None
    }

    /// The version of this provider's language server when the server
    /// reports none in `initialize`, read from its installation (no
    /// process is run). Lets [`Self::refactor_commands`] stay per version.
    fn server_version(&self) -> Option<String> {
        None
    }

    /// Cross-language relation providers this language contributes (its
    /// build files' project references, for example). Each reads one file
    /// at a time and runs nothing (P4-015).
    fn relations(&self) -> Vec<std::sync::Arc<dyn crate::relations::RelationProvider>> {
        Vec::new()
    }

    /// Framework modules this language contributes (P4-020): each detects
    /// its framework in a project and reads one file at a time for
    /// endpoints, registrations, entities and the like. Run only for
    /// projects where they were detected, when asked.
    fn framework_modules(&self) -> Vec<std::sync::Arc<dyn crate::frameworks::FrameworkModule>> {
        Vec::new()
    }

    /// Schema migrations of the data access frameworks of this language.
    /// Provisional ([`crate::migrations`]). Contract 3.63.
    fn migrations(&self) -> Vec<std::sync::Arc<dyn crate::migrations::MigrationProvider>> {
        Vec::new()
    }

    /// Reads the elements that files of this language write. Provisional
    /// ([`crate::markup`]). Contract 3.65.
    fn markup(&self) -> Option<&'static dyn crate::markup::MarkupReader> {
        None
    }

    /// Reads the step definitions that files of this language write.
    /// Provisional ([`crate::steps`]). Contract 3.66.
    fn steps(&self) -> Option<&'static dyn crate::steps::StepReader> {
        None
    }

    /// The families of findings this language's tools report: source,
    /// kind of tool, certainty, category and documentation (P4-016).
    fn inspections(&self) -> &[crate::inspections::InspectionFamily] {
        &[]
    }

    /// The rules of this language's tools that report unused code, and the
    /// constructs that make those reports unsafe to trust (P4-017).
    /// Contract 3.19.
    fn unused_code(&self) -> Option<&'static crate::inspections::UnusedCode> {
        None
    }

    /// The debug provider can launch one source file of a project as a
    /// program (an interpreted language), so the host offers the active
    /// file as a debug target.
    fn debugs_single_files(&self) -> bool {
        false
    }

    /// The toolchain service's tool id (from the probes) that this
    /// toolchain provider's per-project choice names, such as `python`
    /// for an interpreter. Lets the host migrate a choice saved before the
    /// toolchain service (013D) into the service's per-project selection.
    fn selection_tool(&self) -> Option<&'static str> {
        None
    }

    /// The toolchain `project` uses while the person chose none: one the
    /// project's own files give it, such as an environment in its folder.
    /// `None` leaves it to the resolved tools. Reads files; runs nothing.
    /// Every consumer (tasks, tests, debugging, packages, the evaluated
    /// model, the language service) uses the same answer. Contract 3.38.
    fn default_toolchain(&self, _project: &ProjectDescriptor) -> Option<PathBuf> {
        None
    }

    /// The folders `toolchain` (chosen, or the default above) needs on
    /// `PATH`, first one first: what activating it would add, without
    /// running an activation script. Its own folder is always added.
    /// Reads files; runs nothing. Contract 3.38.
    fn toolchain_folders(&self, _toolchain: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Tools that belong to a chosen toolchain and lie in its folder, by
    /// the toolchain service's ids: `cargo` with a Rust compiler. The
    /// chosen toolchain's own are used for the project instead of the ones
    /// found first. Contract 3.39.
    fn toolchain_tools(&self) -> &[&'static str] {
        &[]
    }

    /// Variables a task of this tasks provider gets that name the home
    /// folder of a resolved tool, as `(variable, tool id)`: Java declares
    /// `("JAVA_HOME", "java")` so Maven and Gradle use the JDK the
    /// project resolved, not one a global `JAVA_HOME` names. The home is
    /// the folder above the folder of the tool's executable, with links
    /// resolved. A variable the task sets itself wins.
    fn task_home_variables(&self) -> &[(&'static str, &'static str)] {
        &[]
    }

    fn discover_projects(
        &self,
        _snapshot: &WorkspaceSnapshot,
        _cancel: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Project))
    }

    fn discover_toolchain(
        &self,
        _request: &ToolchainRequest,
        _cancel: &CancelToken,
    ) -> Result<ToolchainStatus, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Toolchain,
        ))
    }

    /// Toolchains the user can select for `project`: conventional
    /// environments and the installations in `tools`. Lists files; runs
    /// nothing.
    fn toolchain_candidates(
        &self,
        _project: &ProjectDescriptor,
        _tools: &ResolvedTools,
    ) -> Vec<ToolchainCandidate> {
        Vec::new()
    }

    /// Check a toolchain the user picked and return the path to store.
    fn validate_toolchain(
        &self,
        _project: &ProjectDescriptor,
        _path: &Path,
    ) -> Result<PathBuf, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Toolchain,
        ))
    }

    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Semantic,
        ))
    }

    /// Apply `project`'s explicit selections (`(setting key, value)`, such
    /// as `project.configuration = Release` or `project.variant = shop:
    /// feature fast`) to its language server's launch, so its answers
    /// follow them (P4-022, contract 3.21). Returns the keys the server
    /// now honours; a key left out is reported as not applied beside
    /// semantic results, and operations that depend on it refuse. Reads
    /// files at most (a compile database's presence); runs nothing.
    /// Idempotent: applied to a launch that already carries a selection
    /// it changes nothing, which is how the host tells that the running
    /// server was launched with it (applied, not only requested).
    fn apply_selection(
        &self,
        _project: &ProjectDescriptor,
        _selected: &[(String, String)],
        _server: &mut crate::server::ServerConfig,
    ) -> Vec<String> {
        Vec::new()
    }

    /// Change the language server's launch so that it loads less before it
    /// is asked, for the person's experiment "load less ahead": less memory
    /// and processor time after a start, a slower first answer about the
    /// whole project. Answers must stay the same. Returns whether the
    /// server has such a mode; without one the launch is left as it is.
    /// Contract 3.57.
    fn load_less_ahead(&self, _server: &mut crate::server::ServerConfig) -> bool {
        false
    }

    /// Change the language server's launch so that it reports problems in
    /// every file of the project, not only in open ones, for the mode
    /// `full`. Returns whether the server has such a mode; without one the
    /// launch is left as it is. Contract 3.58.
    fn check_whole_project(&self, _server: &mut crate::server::ServerConfig) -> bool {
        false
    }

    /// Which uses of a name the language server leaves out in `project`,
    /// although it has read all of it: a sentence without a full stop, shown
    /// with lists of uses and before a rename is applied. `None` when its
    /// answers are whole. Contract 3.58.
    fn leaves_out(&self, _project: &ProjectDescriptor) -> Option<String> {
        None
    }

    /// Tell the language server which project to open, for servers that do
    /// not find it themselves: fills [`crate::ServerConfig::startup`] from
    /// `project`'s discovered targets. Runs nothing. Contract 3.25.
    fn open_project(
        &self,
        _project: &ProjectDescriptor,
        _server: &mut crate::server::ServerConfig,
    ) {
    }

    /// This semantic provider is an experimental alternative to another:
    /// never used unless the person turns it on, and then instead of the
    /// other, never beside it. Contract 3.25.
    fn experimental(&self) -> Option<ExperimentalServer> {
        None
    }

    /// How this language's query pipelines are read (LINQ), if it has
    /// any. Contract 3.27.
    fn queries(&self) -> Option<&dyn crate::queries::QuerySupport> {
        None
    }

    /// Answers to the language server's `workspace/configuration`
    /// requests for `project` (for example its selected interpreter).
    fn server_settings(&self, _project: &ProjectDescriptor) -> Option<serde_json::Value> {
        None
    }

    fn tasks(&self, _project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Tasks))
    }

    /// The task action whose first project-wide task (no target) runs the
    /// ecosystem's analysers over a whole project, for an explicit
    /// workspace-wide analysis (P4-016): `Check` where a check command
    /// exists, `Build` where the compiler runs the analysers (Roslyn
    /// analysers in an MSBuild build, javac and Error Prone), `None`
    /// where no task reports analyser findings. Contract 3.18.
    fn workspace_analysis_action(&self) -> Option<crate::task::TaskAction> {
        Some(crate::task::TaskAction::Check)
    }

    /// Whether task `task` (of [`LanguageProvider::tasks`]) only reads and
    /// reports, so a workspace analysis may run it: by default any task of
    /// [`LanguageProvider::workspace_analysis_action`]. A provider whose
    /// tasks of that action can also change files (a `format` script)
    /// narrows it. Contract 3.18.
    fn is_analysis_task(&self, _task: &str, action: crate::task::TaskAction) -> bool {
        self.workspace_analysis_action() == Some(action)
    }

    /// What the launch profile `profile` of `target` sets, read from the
    /// project's own files now (a `launchSettings.json`). Run and Debug
    /// both start with these values, so they behave alike. The default
    /// refuses: a language without launch profiles never ignores one.
    /// Contract 3.35.
    fn launch_profile(
        &self,
        _project: &ProjectDescriptor,
        _target: Option<&str>,
        profile: &str,
    ) -> Result<LaunchProfile, ProviderError> {
        Err(ProviderError::Invalid(format!(
            "the launch profile `{profile}` cannot be used: this language has no launch profiles"
        )))
    }

    /// What the project's files ask of its build that this provider does
    /// not do, each as a sentence: a package manager it cannot run, and
    /// what it runs instead. Shown with what the folder needs. Reads
    /// files; runs nothing. Contract 3.40.
    fn build_limits(&self, _project: &ProjectDescriptor) -> Vec<String> {
        Vec::new()
    }

    /// The command for `task` and the parser for its output. The host still
    /// validates the command before running it.
    fn resolve_task(
        &self,
        _project: &ProjectDescriptor,
        _task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Tasks))
    }

    /// Whether [`LanguageProvider::resolve_task_with`] can build `project`
    /// in the configurations its model lists. Contract 3.37.
    fn builds_configurations(&self, _project: &ProjectDescriptor) -> bool {
        false
    }

    /// [`LanguageProvider::resolve_task`] the way a run configuration
    /// wants it. A provider that cannot follow an option refuses it, as
    /// this default does for a build configuration; it never drops one.
    /// Contract 3.37.
    fn resolve_task_with(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
        options: &crate::task::TaskOptions,
    ) -> Result<TaskPlan, ProviderError> {
        match &options.configuration {
            Some(configuration) => Err(options.refuse_configuration(configuration)),
            None => self.resolve_task(project, task),
        }
    }

    /// The names of the debug adapters a person can choose between, when
    /// this provider works with several. Contract 3.37.
    fn debug_adapters(&self) -> &'static [&'static str] {
        &[]
    }

    fn debug_plan(&self, _config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Debug))
    }

    /// Debug a module of the selected interpreter as the program (`-m
    /// pytest …`), for [`crate::testing::TestDebug::Module`]. The config's
    /// request names the project root as its program.
    fn debug_module_plan(
        &self,
        _config: &DebugConfig,
        _module: &str,
        _args: &[String],
    ) -> Result<LaunchPlan, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Debug))
    }

    // ---- tests (Phase 3 026) ------------------------------------------------

    /// Files of `project` (the snapshot is of the project root) that may
    /// hold tests, for static discovery. Lists; reads nothing.
    fn test_files(
        &self,
        _project: &ProjectDescriptor,
        _snapshot: &WorkspaceSnapshot,
    ) -> Vec<crate::testing::TestFile> {
        Vec::new()
    }

    /// The tests one file declares, from its text alone. Pure: no files,
    /// no processes. `source.path` is relative to the project root.
    fn discover_tests(
        &self,
        _project: &ProjectDescriptor,
        _source: &crate::testing::TestSource,
    ) -> Vec<crate::testing::TestItem> {
        Vec::new()
    }

    /// The command for a test listing or run, and the parser for its
    /// output. The host runs it as a task, with the task's trust checks.
    fn resolve_tests(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::testing::TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Tests))
    }

    /// The build of `program`, one of this project's, that an agent may
    /// start (contract 3.45). It writes to `output`, a folder of the host's
    /// own that nothing else uses (contract 3.50). Refuse unless the tool has a form that
    /// downloads nothing and keeps the lock file, and what it runs can be
    /// named. Reads files; never runs a tool.
    fn agent_build(
        &self,
        project: &ProjectDescriptor,
        _program: &Path,
        _output: &Path,
        _variables: &crate::build_definition::BuildVariables<'_>,
    ) -> Result<crate::build_definition::AgentBuild, ProviderError> {
        Err(ProviderError::Invalid(format!(
            "agents cannot build {} projects yet",
            project.language
        )))
    }

    /// [`LanguageProvider::resolve_tests`] for an agent, under the terms of
    /// [`LanguageProvider::agent_build`] (contract 3.45). Without a
    /// request the host only wants to know what decides how the project's
    /// tests are built, whichever of them run: the plan then names the
    /// program and its variables, and is never started.
    fn agent_tests(
        &self,
        project: &ProjectDescriptor,
        _request: Option<&crate::testing::TestRequest>,
        _variables: &crate::build_definition::BuildVariables<'_>,
    ) -> Result<crate::build_definition::AgentTests, ProviderError> {
        Err(ProviderError::Invalid(format!(
            "agents cannot run the tests of {} projects: Sorite knows no form of them that installs nothing",
            project.language
        )))
    }

    /// What `program` was built from, as its build tool wrote it down
    /// (contract 3.45). `None` when it wrote nothing: the host then
    /// cannot say whether the program is up to date.
    fn build_inputs(&self, _program: &Path) -> Option<crate::build_definition::BuildInputs> {
        None
    }

    /// Why a build of [`LanguageProvider::agent_build`] ended, from its
    /// error output (contract 3.45).
    fn build_blocked(&self, _errors: &str) -> Option<crate::build_definition::BuildBlocked> {
        None
    }

    /// How a coverage run of `project` uses `folder`, the host's empty
    /// run folder (contract 3.4). The run itself is
    /// [`crate::testing::TestRequest::Coverage`] through
    /// [`LanguageProvider::resolve_tests`]. Refuse with a reason the user
    /// can act on when the ecosystem's coverage tool cannot be used here.
    fn coverage(
        &self,
        _project: &ProjectDescriptor,
        _folder: &Path,
    ) -> Result<crate::testing::CoverageSetup, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Tests))
    }

    // ---- analysis (ADR 0095) --------------------------------------------------

    /// The in-process analyser of a provider with the
    /// [`ProviderRole::Analysis`] role, built when the host first needs it
    /// (lazy activation). The host owns the work: its worker, budgets,
    /// precedence and stale-result removal.
    fn analyser(&self) -> Option<std::sync::Arc<dyn crate::analysis::Analyser>> {
        None
    }

    /// The lexical highlighter of a provider with the
    /// [`ProviderRole::Analysis`] role, for a language without a grammar
    /// (contract 3.32): a line scanner the host runs like any computed
    /// decoration (ADR 0073), over files and over regions of other
    /// languages. It reads the extension's settings by id.
    fn highlighter(&self) -> Option<std::sync::Arc<dyn ide_contracts::decorations::ScanProvider>> {
        None
    }

    // ---- embedded languages (ADR 0096) --------------------------------------

    /// The string-literal codec of a provider with the
    /// [`ProviderRole::Literals`] role.
    fn literal_codec(&self) -> Option<std::sync::Arc<dyn crate::embedded::LiteralCodec>> {
        None
    }

    // ---- profiling (Phase 3 031) -------------------------------------------

    /// How to start what `request` names under the ecosystem's profiler,
    /// writing a capture into `request.folder` (contract 3.8). Refuse with
    /// a reason the person can act on when the target is not this
    /// ecosystem's or its profiler is not available.
    fn profile(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::profiling::ProfileRequest,
    ) -> Result<crate::profiling::ProfilePlan, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Profiling,
        ))
    }

    /// Whether a process with the program name `program` (such as `java` or
    /// `java.exe`) is a runtime [`LanguageProvider::attach_profile`] can
    /// record (contract 3.44). The host has checked whose process it is;
    /// this says only which kind of program the tool understands.
    fn records_running(&self, _program: &str) -> bool {
        false
    }

    /// How to record a program that runs already, and how to end the
    /// recording while the program goes on (contract 3.44). The commands
    /// name the process of `request`, which the host has checked, and no
    /// other.
    fn attach_profile(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::profiling::AttachRequest,
    ) -> Result<crate::profiling::AttachPlan, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Profiling,
        ))
    }

    /// Where the code of `frames` is, for frames of a capture made with
    /// this provider's plan that name no file (contract 3.9): one entry
    /// per frame, `None` when unknown. Only paths inside `project` are
    /// useful; the host drops any other. Called off the owner thread,
    /// with at most [`crate::profiling::MAX_LOCATED_FRAMES`] frames.
    fn locate_profile_frames(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::profiling::ProfileRequest,
        frames: &[crate::profiling::FrameQuery],
    ) -> Vec<Option<crate::profiling::FrameSource>> {
        vec![None; frames.len()]
    }

    /// How to debug `selection`.
    fn debug_tests(
        &self,
        _project: &ProjectDescriptor,
        _selection: &crate::testing::TestSelection,
    ) -> Result<crate::testing::TestDebug, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Tests))
    }

    // ---- dependencies (Phase 3 028) -------------------------------------------

    /// Manifests and lockfiles of `project` (the snapshot is of the project
    /// root). Lists; reads nothing.
    fn dependency_files(
        &self,
        _project: &ProjectDescriptor,
        _snapshot: &WorkspaceSnapshot,
    ) -> Vec<crate::dependencies::DependencyFile> {
        Vec::new()
    }

    /// The graph the files say, with [`crate::dependencies::Facts::Declared`]
    /// or [`crate::dependencies::Facts::Locked`]. Pure: no files, no
    /// processes, no network.
    fn read_dependencies(
        &self,
        _project: &ProjectDescriptor,
        _files: &[crate::dependencies::DependencySource<'_>],
    ) -> Result<crate::dependencies::DependencyGraph, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Dependencies,
        ))
    }

    /// The ecosystem tool that prints the graph it resolves. The host runs
    /// it only on request, in a trusted folder; `folder` is the host's
    /// private folder for an output file.
    fn resolve_dependencies(
        &self,
        _project: &ProjectDescriptor,
        _folder: &Path,
    ) -> Result<crate::dependencies::ResolveCommand, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Dependencies,
        ))
    }

    /// Whether this project provider can evaluate a project's model by
    /// running its build tool, and what the person is told before it runs
    /// (P4-008, ADR 0104). `None`: static facts only.
    fn evaluation_consent(&self, _project: &ProjectDescriptor) -> Option<String> {
        None
    }

    /// The next command of an evaluation of `project`, given what the
    /// steps so far printed; `None` when done. The host runs each step
    /// supervised, in a trusted folder, at most
    /// [`crate::project_model::MAX_EVALUATION_STEPS`] times. Never builds,
    /// restores or runs targets beyond evaluation.
    fn evaluation_step(
        &self,
        _project: &ProjectDescriptor,
        _done: &[crate::project_model::EvaluationOutput],
    ) -> Result<Option<crate::project_model::EvaluationStep>, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Project))
    }

    /// Read the evaluated model from every step's output. Pure.
    fn read_evaluation(
        &self,
        _project: &ProjectDescriptor,
        _outputs: &[crate::project_model::EvaluationOutput],
    ) -> Result<crate::project_model::EvaluatedModel, ProviderError> {
        Err(ProviderError::unsupported(self.id(), ProviderRole::Project))
    }

    /// Read what the resolving tool printed, with
    /// [`crate::dependencies::Facts::Resolved`]. Pure.
    fn read_resolved(
        &self,
        _project: &ProjectDescriptor,
        _output: &crate::dependencies::ResolvedOutput<'_>,
    ) -> Result<crate::dependencies::DependencyGraph, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Dependencies,
        ))
    }

    /// What `request` would run and change in `project` (Phase 3 029).
    /// Plans only: nothing runs, nothing is fetched; `files` are the
    /// project's dependency files with their text (for edits the provider
    /// makes itself). `folder` is the host's private folder for an output
    /// file. A request the ecosystem has no tool for is refused with
    /// [`ProviderError::Invalid`] and the reason.
    fn plan_package(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::packages::PackageRequest,
        _files: &[crate::dependencies::DependencySource<'_>],
        _folder: &Path,
    ) -> Result<crate::packages::PackagePlan, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Dependencies,
        ))
    }

    /// Read what the plan's last command printed for a query (search,
    /// versions, outdated, audit). Pure. An audit that did not run is an
    /// error, never an empty report.
    fn read_package_output(
        &self,
        _project: &ProjectDescriptor,
        _request: &crate::packages::PackageRequest,
        _output: &crate::packages::PackageOutput<'_>,
    ) -> Result<crate::packages::PackageAnswer, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Dependencies,
        ))
    }

    /// What the package manager calls `package` of a graph this provider
    /// read: the name its answers use and its changes ask for. Pure.
    /// Contract 3.59.
    fn managed_name(&self, package: &crate::dependencies::Package) -> String {
        package.name.clone()
    }

    /// Whether two names mean one package in this ecosystem. Pure.
    /// Contract 3.59.
    fn same_package(&self, a: &str, b: &str) -> bool {
        a == b
    }

    /// Read a local the debug adapter `adapter_id` reported (its type name
    /// and display text) as an exact primitive value, or say why it cannot
    /// be. Display text alone is never enough: the type must be one whose
    /// text this adapter is known to render exactly.
    fn prediction_value(
        &self,
        _adapter_id: &str,
        _type_name: Option<&str>,
        _value: &str,
    ) -> Result<Value, String> {
        Err("this language has no prediction".into())
    }

    /// Predict what the paused function does next, from its source and
    /// observed locals only. Runs nothing and asks the debugger nothing;
    /// bounded by [`PredictInput::limits`] and `cancel`.
    fn predict(
        &self,
        _input: &PredictInput,
        _cancel: &CancelToken,
    ) -> Result<PredictResult, ProviderError> {
        Err(ProviderError::unsupported(
            self.id(),
            ProviderRole::Prediction,
        ))
    }

    /// The compiler and analyser diagnostics that prediction shows as
    /// hazards on the predicted path (P4-027). Contract 3.28.
    fn prediction_hazards(&self) -> &'static [crate::predict::PredictionHazard] {
        &[]
    }
}

/// The providers a language uses, by role, after resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageProviders {
    pub by_role: BTreeMap<ProviderRole, ProviderId>,
}

impl LanguageProviders {
    pub fn get(&self, role: ProviderRole) -> Option<&ProviderId> {
        self.by_role.get(&role)
    }
}

/// Find the nearest ancestor of `file` (at most `max_depth` levels) that
/// contains a root marker, or the file's folder. Reads at most
/// `max_entries` names per directory when suffix markers need a listing.
pub fn project_root_for(
    file: &Path,
    markers: &[RootMarker],
    max_depth: usize,
    max_entries: usize,
) -> PathBuf {
    // A bare relative name such as `README.md` has the empty path as its
    // parent, which no folder can be opened at: resolve against the
    // current directory first.
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let has_suffix = markers.iter().any(|m| matches!(m, RootMarker::Suffix(_)));
    parent
        .ancestors()
        .take(max_depth)
        .find(|dir| {
            markers.iter().any(|m| match m {
                RootMarker::File(name) => dir.join(name).exists(),
                RootMarker::Suffix(_) => false,
            }) || (has_suffix
                && std::fs::read_dir(dir).is_ok_and(|entries| {
                    entries.take(max_entries).flatten().any(|e| {
                        let name = e.file_name();
                        let name = name.to_string_lossy();
                        markers.iter().any(|m| m.matches(&name))
                    })
                }))
        })
        .map_or(parent.clone(), Path::to_path_buf)
}
