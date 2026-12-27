//! Run and debug configurations (Phase 3 018): the model, the two files
//! they live in, how those combine, and validation.
//!
//! A configuration says *what* to run or debug (a provider's target, a
//! source program, a custom command, an attach, or a compound of other
//! configurations) and *how* (arguments, working folder, environment,
//! tasks before it, console). It is separate from application profiles
//! and language profiles: neither changes the other.
//!
//! Two files:
//!
//! - **Shared**, `<root>/.sorite/run.toml` in each workspace folder. Meant
//!   to be committed. It never holds a secret value: an environment value
//!   is plain text or a [`EnvEntryValue::Secret`] reference, and a toolchain is
//!   a requirement or an installation id, never a path.
//! - **Private**, `<config>/run-configurations.toml`, per workspace: the
//!   person's own configurations, their overrides of shared ones (same id:
//!   the private one wins, whole), the selected configuration, favourites,
//!   order and default. Secret values live in `<config>/run-secrets.toml`,
//!   written readable by the owner only.
//!
//! Parsing never fails the whole file for one bad entry: each entry is
//! checked on its own and reported with its position, and the rest load.
//! A file with a newer `version` than this build understands is read-only:
//! its entries load, and nothing is written over it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component as PathPart, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file format this build writes.
pub const FORMAT_VERSION: u32 = 1;
/// The shared file, relative to a workspace folder.
pub const SHARED_FILE: &str = ".sorite/run.toml";
/// Configurations per file.
pub const MAX_CONFIGURATIONS: usize = 200;
/// Arguments per configuration (and per platform override).
pub const MAX_ARGS: usize = 256;
/// Environment entries per configuration.
pub const MAX_ENV: usize = 128;
/// Tasks or configurations run before one.
pub const MAX_BEFORE: usize = 16;
/// Components of a compound.
pub const MAX_COMPONENTS: usize = 16;
/// Longest single string value (an argument, a path, a description).
pub const MAX_VALUE_BYTES: usize = 4096;
/// Longest id or name.
pub const MAX_ID_BYTES: usize = 64;
/// The files are never read past this.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// What a configuration does.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RunKind {
    /// Start a program (run, or debug with the debugger).
    Launch,
    /// Attach the debugger to a running process.
    Attach,
    /// Open a page of this computer in a browser under the debugger.
    Page,
    Build,
    Test,
    Benchmark,
    /// Start under a profiler (the provider decides how).
    Profile,
    /// A command of the person's own.
    Custom,
    /// Other configurations together.
    Compound,
    /// Something in a service: start it, or do something with what is there
    /// ([`ServiceRun`], DS-005).
    Service,
    /// A type only its provider understands (`provider:<name>`).
    Provider(String),
}

impl RunKind {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "launch" => Self::Launch,
            "attach" => Self::Attach,
            "page" => Self::Page,
            "build" => Self::Build,
            "test" => Self::Test,
            "benchmark" => Self::Benchmark,
            "profile" => Self::Profile,
            "custom" => Self::Custom,
            "compound" => Self::Compound,
            "service" => Self::Service,
            other => {
                let name = other.strip_prefix("provider:")?;
                if !is_id(name) {
                    return None;
                }
                Self::Provider(name.to_owned())
            }
        })
    }

    pub fn name(&self) -> String {
        match self {
            Self::Launch => "launch".into(),
            Self::Attach => "attach".into(),
            Self::Page => "page".into(),
            Self::Build => "build".into(),
            Self::Test => "test".into(),
            Self::Benchmark => "benchmark".into(),
            Self::Profile => "profile".into(),
            Self::Custom => "custom".into(),
            Self::Compound => "compound".into(),
            Self::Service => "service".into(),
            Self::Provider(name) => format!("provider:{name}"),
        }
    }

    /// Whether Debug applies (Run applies to every kind but attach and page).
    pub fn debuggable(&self) -> bool {
        matches!(
            self,
            Self::Launch | Self::Attach | Self::Page | Self::Test | Self::Compound
        )
    }

    pub fn runnable(&self) -> bool {
        !matches!(self, Self::Attach | Self::Page)
    }
}

impl fmt::Display for RunKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

impl Serialize for RunKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for RunKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        RunKind::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown configuration type `{text}`")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvEntry {
    pub name: String,
    #[serde(flatten)]
    pub value: EnvEntryValue,
}

/// `value = "..."` or `secret = "<name>"`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvEntryValue {
    Value(String),
    Secret(String),
}

impl fmt::Debug for EnvEntryValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(_) => f.write_str("Value(..)"),
            Self::Secret(name) => write!(f, "Secret({name})"),
        }
    }
}

impl EnvEntry {
    pub fn text(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: EnvEntryValue::Value(value.into()),
        }
    }

    pub fn secret(name: impl Into<String>, secret: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: EnvEntryValue::Secret(secret.into()),
        }
    }
}

/// Where the program's terminal input and output go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Console {
    /// The task's output view (input not connected). `none` was once a
    /// value of its own that did nothing; it reads as this one.
    #[default]
    #[serde(alias = "none")]
    Integrated,
    /// A terminal, for programs that read input.
    Terminal,
}

/// Per-platform replacements (`windows`, `macos`, `linux`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PlatformOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvEntry>,
}

/// When a compound's component counts as ready for the ones after it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Readiness {
    /// Once its process started.
    #[default]
    Started,
    /// Once it exited successfully (a build, a migration).
    Exited,
    /// Once its output contains this text.
    Output(String),
    /// This many milliseconds after it started (at most a minute).
    Delay(u64),
    /// Once the service says that everything the run created is well
    /// (configurations of type `service` only).
    Healthy,
}

/// When an action in a service has done what the ones after it need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Until {
    /// Once the service has carried it out.
    #[default]
    Done,
    /// Once every resource it names is well, too.
    Healthy,
}

impl Until {
    fn is_done(&self) -> bool {
        *self == Self::Done
    }
}

/// What a configuration of type `service` does: starts something
/// (`run`), or does something with resources that are there (`action`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceRun {
    /// The full id of the service (`publisher.extension/service`).
    pub service: String,
    /// The connection's name; without one, the only connection of the
    /// service. Connections are the person's own, so a shared file can
    /// name one but never define it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// A run type the service declares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// An action the service declares, one that asks nothing first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The ids of the resources the action is for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<String>,
    #[serde(default, skip_serializing_if = "Until::is_done")]
    pub until: Until,
    /// What the run type's fields hold.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub configuration: String,
    /// Components (by configuration id) that must be ready first; the
    /// others start together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    #[serde(default)]
    pub ready: Readiness,
    /// Seconds it may take to become ready by an `output` or `exited`
    /// rule before it fails and is stopped (default
    /// [`DEFAULT_READY_TIMEOUT_SECS`], at most [`MAX_READY_TIMEOUT_SECS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

/// How long a component may take to become ready by default.
pub const DEFAULT_READY_TIMEOUT_SECS: u64 = 300;
/// The longest readiness timeout a component may set.
pub const MAX_READY_TIMEOUT_SECS: u64 = 3600;

impl Component {
    /// The time it may take to become ready; `None` for rules that cannot
    /// wait (started, delay).
    pub fn ready_within(&self) -> Option<std::time::Duration> {
        match self.ready {
            Readiness::Output(_) | Readiness::Exited | Readiness::Healthy => Some(
                std::time::Duration::from_secs(self.timeout.unwrap_or(DEFAULT_READY_TIMEOUT_SECS)),
            ),
            Readiness::Started | Readiness::Delay(_) => None,
        }
    }
}

/// What a profile configuration measures (P4-025), as written:
/// `profile_kind = "allocations"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileMeasure {
    #[default]
    Cpu,
    Allocations,
}

impl ProfileMeasure {
    fn is_cpu(&self) -> bool {
        *self == ProfileMeasure::Cpu
    }
}

impl From<ProfileMeasure> for ide_languages::profiling::ProfileKind {
    fn from(m: ProfileMeasure) -> Self {
        match m {
            ProfileMeasure::Cpu => Self::Cpu,
            ProfileMeasure::Allocations => Self::Allocations,
        }
    }
}

/// One configuration as written in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunConfiguration {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: RunKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The workspace folder (its label) the configuration belongs to;
    /// `None` is the folder the file is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// A discovered project's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// A target of the project (a binary, a startup project, a main
    /// class, a script, an executable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// A requirement (`dotnet>=8`, `node`) of the shared toolchain
    /// service; never a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
    /// The build configuration (`Debug`, `release`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_configuration: Option<String>,
    /// A source program relative to the folder (launch), or the command
    /// (custom).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Launch: a module of the project run by name (`python -m
    /// <module>`, P4-026) instead of a program or target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Relative to the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvEntry>,
    /// Task ids or configuration ids, run in order before this one; any
    /// failure stops the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
    /// A debug adapter the provider offers, when it offers several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// A launch profile the provider knows (for example a .NET
    /// `launchSettings.json` profile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_profile: Option<String>,
    /// Profile: what to measure (P4-025); CPU when not written.
    #[serde(default, skip_serializing_if = "ProfileMeasure::is_cpu")]
    pub profile_kind: ProfileMeasure,
    #[serde(default)]
    pub console: Console,
    /// Custom and service: how the command writes problems (DS-015); not
    /// looked for when not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problems: Option<crate::problem_format::ProblemFormat>,
    /// A page to open once started (the person's browser; never fetched).
    /// Page: the page to debug, on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    /// Attach: the process id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<u32>,
    /// Attach: where a program listens for a debugger (`127.0.0.1:5678`;
    /// this computer only, P4-026), instead of a process id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub platform: BTreeMap<String, PlatformOverride>,
    /// Service: what it does there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceRun>,
    /// Compound: the configurations it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
}

impl RunConfiguration {
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: RunKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            description: String::new(),
            root: None,
            project: None,
            provider: None,
            target: None,
            toolchain: None,
            build_configuration: None,
            program: None,
            module: None,
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            before: Vec::new(),
            adapter: None,
            launch_profile: None,
            profile_kind: ProfileMeasure::Cpu,
            console: Console::default(),
            problems: None,
            browser: None,
            process: None,
            endpoint: None,
            platform: BTreeMap::new(),
            service: None,
            components: Vec::new(),
        }
    }

    /// What this configuration sets that its type does not use, as a
    /// sentence for the person; `None` when it sets nothing of the kind.
    pub fn unused_settings(&self) -> Option<String> {
        use RunKind as K;
        let builds = matches!(
            self.kind,
            K::Launch | K::Build | K::Test | K::Benchmark | K::Provider(_)
        );
        let starts = matches!(self.kind, K::Launch | K::Custom);
        let set: Vec<&str> = [
            (
                self.build_configuration.is_some() && !builds,
                "the build configuration",
            ),
            (
                self.adapter.is_some() && (self.kind == K::Compound || !self.kind.debuggable()),
                "the debug adapter",
            ),
            (
                self.console != Console::default() && !starts,
                "the terminal",
            ),
            (
                self.problems.is_some() && !matches!(self.kind, K::Custom | K::Service),
                "how problems are written",
            ),
            (
                self.problems.is_some() && starts && self.console == Console::Terminal,
                "how problems are written, in a terminal",
            ),
            (
                self.browser.is_some() && !starts && !matches!(self.kind, K::Service | K::Page),
                "the browser page",
            ),
        ]
        .into_iter()
        .filter_map(|(set, what)| set.then_some(what))
        .collect();
        (!set.is_empty()).then(|| {
            format!(
                "A `{}` configuration does not use {}: it starts as if not set.",
                self.kind,
                set.join(", ")
            )
        })
    }

    /// This configuration with the current platform's overrides applied.
    pub fn for_platform(&self, platform: &str) -> RunConfiguration {
        let mut out = self.clone();
        if let Some(o) = self.platform.get(platform) {
            if let Some(program) = &o.program {
                out.program = Some(program.clone());
            }
            if let Some(args) = &o.args {
                out.args = args.clone();
            }
            if let Some(cwd) = &o.cwd {
                out.cwd = Some(cwd.clone());
            }
            for entry in &o.env {
                out.env.retain(|e| e.name != entry.name);
                out.env.push(entry.clone());
            }
        }
        out.platform.clear();
        out
    }
}

/// The platform name used in `platform.<name>`.
pub fn current_platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Shown; the configuration still runs.
    Warning,
    /// The configuration cannot run until fixed.
    Error,
}

/// A problem with one configuration (or the file, with `id` `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub id: Option<String>,
    pub severity: Severity,
    pub message: String,
}

impl Issue {
    fn error(id: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            id: id.map(str::to_owned),
            severity: Severity::Error,
            message: message.into(),
        }
    }

    fn warning(id: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            id: id.map(str::to_owned),
            severity: Severity::Warning,
            message: message.into(),
        }
    }
}

/// Which file an entry is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Shared,
    Private,
}

// ---- the shared file --------------------------------------------------------

#[derive(Debug, Default, Serialize, Deserialize)]
struct SharedFileRaw {
    #[serde(default)]
    version: Option<u32>,
    #[serde(default, rename = "configuration")]
    configurations: Vec<toml::Value>,
}

#[derive(Debug, Serialize)]
struct SharedFileOut<'a> {
    version: u32,
    #[serde(rename = "configuration")]
    configurations: &'a [RunConfiguration],
}

/// A parsed configuration file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedFile {
    pub configurations: Vec<RunConfiguration>,
    pub issues: Vec<Issue>,
    /// Written by a newer build: never overwritten.
    pub read_only: bool,
}

/// Parse the shared file's text. Entries that do not parse are left out
/// and reported; secret values are refused.
pub fn parse_shared(text: &str) -> ParsedFile {
    let raw: SharedFileRaw = match toml::from_str(text) {
        Ok(raw) => raw,
        Err(e) => {
            return ParsedFile {
                configurations: Vec::new(),
                issues: vec![Issue::error(
                    None,
                    format!("not valid TOML: {}", e.message()),
                )],
                read_only: true,
            };
        }
    };
    let mut out = ParsedFile::default();
    match raw.version {
        Some(v) if v > FORMAT_VERSION => {
            out.read_only = true;
            out.issues.push(Issue::warning(
                None,
                format!("written by a newer Sorite (format {v}); shown read-only"),
            ));
        }
        Some(0) => out
            .issues
            .push(Issue::error(None, "format version 0 is not valid")),
        _ => {}
    }
    parse_entries(raw.configurations, Scope::Shared, &mut out);
    out
}

fn parse_entries(values: Vec<toml::Value>, scope: Scope, out: &mut ParsedFile) {
    if values.len() > MAX_CONFIGURATIONS {
        out.issues.push(Issue::error(
            None,
            format!(
                "{} configurations; only the first {MAX_CONFIGURATIONS} are read",
                values.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, value) in values.into_iter().take(MAX_CONFIGURATIONS).enumerate() {
        let id_hint = value.get("id").and_then(|v| v.as_str()).map(str::to_owned);
        match value.try_into::<RunConfiguration>() {
            Ok(config) => {
                if !seen.insert(config.id.clone()) {
                    out.issues.push(Issue::error(
                        Some(&config.id),
                        format!(
                            "the id `{}` is used twice; the second is ignored",
                            config.id
                        ),
                    ));
                    continue;
                }
                out.issues.extend(check(&config, scope));
                out.configurations.push(config);
            }
            Err(e) => out.issues.push(Issue::error(
                id_hint.as_deref(),
                format!("configuration {} is not valid: {}", index + 1, e.message()),
            )),
        }
    }
}

/// The shared file's text for `configurations` (format [`FORMAT_VERSION`]).
pub fn write_shared(configurations: &[RunConfiguration]) -> Result<String, String> {
    if let Some(issue) = configurations
        .iter()
        .flat_map(|c| check(c, Scope::Shared))
        .find(|i| i.severity == Severity::Error)
    {
        return Err(issue.message);
    }
    toml::to_string_pretty(&SharedFileOut {
        version: FORMAT_VERSION,
        configurations,
    })
    .map_err(|e| e.to_string())
}

// ---- the private file -------------------------------------------------------

/// The person's own state for one workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivateWorkspace {
    /// The workspace's primary folder.
    pub root: PathBuf,
    /// The configuration the toolbar runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    /// Ids marked as favourites (shown first).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub favourites: Vec<String>,
    /// Ids in the order the person arranged them (others follow).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// Selected when nothing else is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The variables the person set for its projects (P4-037).
    #[serde(rename = "project", skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<crate::project_env::ProjectEnv>,
    /// The person's own configurations and overrides of shared ones.
    #[serde(rename = "configuration", skip_serializing_if = "Vec::is_empty")]
    pub configurations: Vec<RunConfiguration>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PrivateFileRaw {
    version: Option<u32>,
    #[serde(rename = "workspace")]
    workspaces: Vec<toml::Value>,
}

/// Workspaces remembered in the private file.
pub const MAX_PRIVATE_WORKSPACES: usize = 32;

/// The private file: one entry per workspace, most recent first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivateFile {
    pub workspaces: Vec<PrivateWorkspace>,
    pub issues: Vec<Issue>,
    pub read_only: bool,
}

impl PrivateFile {
    pub fn parse(text: &str) -> Self {
        let raw: PrivateFileRaw = match toml::from_str(text) {
            Ok(raw) => raw,
            Err(e) => {
                return Self {
                    workspaces: Vec::new(),
                    issues: vec![Issue::error(
                        None,
                        format!("not valid TOML: {}", e.message()),
                    )],
                    read_only: true,
                };
            }
        };
        let mut out = Self {
            read_only: raw.version.is_some_and(|v| v > FORMAT_VERSION),
            ..Self::default()
        };
        for value in raw.workspaces.into_iter().take(MAX_PRIVATE_WORKSPACES) {
            let mut table = match value {
                toml::Value::Table(table) => table,
                _ => continue,
            };
            let configurations = table.remove("configuration");
            let projects = table.remove("project");
            let Ok(mut workspace) = toml::Value::Table(table).try_into::<PrivateWorkspace>() else {
                out.issues
                    .push(Issue::error(None, "a workspace entry is not valid"));
                continue;
            };
            let mut parsed = ParsedFile::default();
            if let Some(toml::Value::Array(values)) = configurations {
                parse_entries(values, Scope::Private, &mut parsed);
            }
            if let Some(toml::Value::Array(values)) = projects {
                for value in values.into_iter().take(crate::project_env::MAX_PROJECTS) {
                    match value.try_into::<crate::project_env::ProjectEnv>() {
                        Ok(project) => workspace.projects.push(project),
                        Err(e) => parsed.issues.push(Issue::error(
                            None,
                            format!(
                                "the variables of a project are not valid and are not used: {}",
                                e.message()
                            ),
                        )),
                    }
                }
            }
            workspace.configurations = parsed.configurations;
            out.issues.extend(parsed.issues);
            out.workspaces.push(workspace);
        }
        out
    }

    pub fn workspace(&self, root: &Path) -> Option<&PrivateWorkspace> {
        self.workspaces.iter().find(|w| w.root == root)
    }

    /// Store `workspace` as the most recent.
    pub fn set_workspace(&mut self, workspace: PrivateWorkspace) {
        self.workspaces.retain(|w| w.root != workspace.root);
        self.workspaces.insert(0, workspace);
        self.workspaces.truncate(MAX_PRIVATE_WORKSPACES);
    }

    pub fn to_text(&self) -> Result<String, String> {
        #[derive(Serialize)]
        struct Out<'a> {
            version: u32,
            #[serde(rename = "workspace")]
            workspaces: &'a [PrivateWorkspace],
        }
        toml::to_string_pretty(&Out {
            version: FORMAT_VERSION,
            workspaces: &self.workspaces,
        })
        .map_err(|e| e.to_string())
    }
}

// ---- secrets ------------------------------------------------------------------

/// A secret's name and value are acceptable.
pub fn check_secret(name: &str, value: Option<&str>) -> Result<(), String> {
    if !is_id(name) {
        return Err(format!("`{name}` is not a valid secret name"));
    }
    if value.is_some_and(|v| v.len() > MAX_VALUE_BYTES) {
        return Err("the value is too long".into());
    }
    Ok(())
}

/// Secret values by name, private to the person. Values are never shown,
/// logged or written anywhere else.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    #[serde(rename = "secret")]
    values: BTreeMap<String, String>,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.values.keys()).finish()
    }
}

/// Secrets kept.
pub const MAX_SECRETS: usize = 256;

impl Secrets {
    pub fn parse(text: &str) -> Self {
        let mut secrets: Secrets = toml::from_str(text).unwrap_or_default();
        secrets
            .values
            .retain(|name, value| is_id(name) && value.len() <= MAX_VALUE_BYTES);
        while secrets.values.len() > MAX_SECRETS {
            let last = secrets
                .values
                .keys()
                .next_back()
                .cloned()
                .unwrap_or_default();
            secrets.values.remove(&last);
        }
        secrets
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// Names and values (moving the legacy file into the credential
    /// store).
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn set(&mut self, name: &str, value: Option<String>) -> Result<(), String> {
        check_secret(name, value.as_deref())?;
        match value {
            Some(value) => {
                if self.values.len() >= MAX_SECRETS && !self.values.contains_key(name) {
                    return Err(format!("at most {MAX_SECRETS} secrets"));
                }
                self.values.insert(name.to_owned(), value);
                Ok(())
            }
            None => {
                self.values.remove(name);
                Ok(())
            }
        }
    }

    pub fn to_text(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Every value, for masking output.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.values.values().map(String::as_str)
    }
}

// ---- combining ----------------------------------------------------------------

/// A configuration as the workspace sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub config: RunConfiguration,
    pub scope: Scope,
    /// A private configuration replacing a shared one with the same id.
    pub overrides_shared: bool,
    /// The folder (primary root for private ones) whose file holds it.
    pub folder: PathBuf,
    pub favourite: bool,
    /// Problems (errors make it unrunnable).
    pub issues: Vec<Issue>,
}

impl Entry {
    pub fn runnable(&self) -> bool {
        !self.issues.iter().any(|i| i.severity == Severity::Error)
    }
}

/// Combine shared files (one per folder, in folder order) with the
/// private workspace: a private entry with a shared id replaces it; order
/// is the person's order, then favourites, then file order.
pub fn combine(
    shared: &[(PathBuf, ParsedFile)],
    private: &PrivateWorkspace,
    primary: &Path,
) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for (folder, file) in shared {
        for config in &file.configurations {
            if entries.iter().any(|e| e.config.id == config.id) {
                continue;
            }
            entries.push(Entry {
                config: config.clone(),
                scope: Scope::Shared,
                overrides_shared: false,
                folder: folder.clone(),
                favourite: false,
                issues: issues_for(&file.issues, &config.id),
            });
        }
    }
    for config in &private.configurations {
        let issues = check(config, Scope::Private);
        match entries.iter_mut().find(|e| e.config.id == config.id) {
            Some(entry) => {
                entry.config = config.clone();
                entry.scope = Scope::Private;
                entry.overrides_shared = true;
                entry.issues = issues;
            }
            None => entries.push(Entry {
                config: config.clone(),
                scope: Scope::Private,
                overrides_shared: false,
                folder: primary.to_path_buf(),
                favourite: false,
                issues,
            }),
        }
    }
    for entry in &mut entries {
        entry.favourite = private.favourites.contains(&entry.config.id);
    }
    // Compound references are checked against the combined set.
    let ids: BTreeSet<String> = entries.iter().map(|e| e.config.id.clone()).collect();
    let kinds: BTreeMap<String, RunKind> = entries
        .iter()
        .map(|e| (e.config.id.clone(), e.config.kind.clone()))
        .collect();
    for entry in &mut entries {
        entry
            .issues
            .extend(check_references(&entry.config, &ids, &kinds));
    }
    let rank = |id: &str| {
        private
            .order
            .iter()
            .position(|o| o == id)
            .unwrap_or(usize::MAX)
    };
    // Stable: file order breaks ties.
    entries.sort_by_key(|e| (rank(&e.config.id), !e.favourite));
    entries
}

fn issues_for(issues: &[Issue], id: &str) -> Vec<Issue> {
    issues
        .iter()
        .filter(|i| i.id.as_deref() == Some(id))
        .cloned()
        .collect()
}

// ---- validation -----------------------------------------------------------------

/// An id: 1 to 64 ASCII letters, digits, `-`, `_` or `.`.
pub fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID_BYTES
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A path that stays inside its folder: relative, no `..`, no root.
pub fn relative_inside(text: &str) -> Option<PathBuf> {
    let path = Path::new(text);
    if text.is_empty() || path.is_absolute() || text.starts_with(['/', '\\']) {
        return None;
    }
    if text.len() > 1 && text.as_bytes()[1] == b':' {
        return None;
    }
    path.components()
        .all(|c| matches!(c, PathPart::Normal(_) | PathPart::CurDir))
        .then(|| path.to_path_buf())
}

/// A toolchain requirement: `<tool>` or `<tool>>=<version>`, resolved by
/// the shared toolchain service (which installation a project uses is
/// chosen in the toolchain view). Never a path.
pub fn is_toolchain_ref(text: &str) -> bool {
    let (tool, version) = match text.split_once(">=") {
        Some((tool, version)) => (tool, Some(version)),
        None => (text, None),
    };
    let tool_ok = !tool.is_empty()
        && tool.len() <= MAX_ID_BYTES
        && tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    let version_ok = version.is_none_or(|v| {
        !v.is_empty()
            && v.len() <= 32
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    });
    tool_ok && version_ok
}

/// Names that usually hold credentials.
fn looks_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "PASSWORD",
        "PASSWD",
        "SECRET",
        "TOKEN",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "CREDENTIAL",
    ]
    .iter()
    .any(|w| upper.contains(w))
}

fn check_string(id: &str, what: &str, value: &str, issues: &mut Vec<Issue>) {
    if value.len() > MAX_VALUE_BYTES {
        issues.push(Issue::error(
            Some(id),
            format!("{what} is longer than {MAX_VALUE_BYTES} bytes"),
        ));
    }
    if value.contains('\0') {
        issues.push(Issue::error(
            Some(id),
            format!("{what} contains a NUL character"),
        ));
    }
}

fn check_env(id: &str, env: &[EnvEntry], scope: Scope, issues: &mut Vec<Issue>) {
    if env.len() > MAX_ENV {
        issues.push(Issue::error(
            Some(id),
            format!("more than {MAX_ENV} environment variables"),
        ));
    }
    for entry in env {
        let valid_name =
            !entry.name.is_empty() && entry.name.len() <= 256 && !entry.name.contains(['=', '\0']);
        if !valid_name {
            issues.push(Issue::error(
                Some(id),
                format!("`{}` is not a valid environment variable name", entry.name),
            ));
        }
        match &entry.value {
            EnvEntryValue::Value(value) => {
                check_string(id, &format!("the value of {}", entry.name), value, issues);
                if scope == Scope::Shared && looks_secret(&entry.name) && !value.is_empty() {
                    issues.push(Issue::warning(
                        Some(id),
                        format!(
                            "{} looks like a secret in a shared file; use `secret = \"<name>\"` instead",
                            entry.name
                        ),
                    ));
                }
            }
            EnvEntryValue::Secret(name) => {
                if !is_id(name) {
                    issues.push(Issue::error(
                        Some(id),
                        format!("`{name}` is not a valid secret name"),
                    ));
                }
            }
        }
    }
}

/// The first reason why `env` is not a valid list of variables.
pub(crate) fn env_error(env: &[EnvEntry]) -> Option<String> {
    let mut issues = Vec::new();
    check_env("", env, Scope::Private, &mut issues);
    issues
        .into_iter()
        .find(|i| i.severity == Severity::Error)
        .map(|i| i.message)
}

/// Check one configuration on its own (references to others are checked
/// by [`combine`]).
pub fn check(config: &RunConfiguration, scope: Scope) -> Vec<Issue> {
    let mut issues = Vec::new();
    let id = config.id.as_str();
    if !is_id(id) {
        issues.push(Issue::error(
            Some(id),
            format!(
                "`{id}` is not a valid id (letters, digits, `-`, `_`, `.`; at most {MAX_ID_BYTES})"
            ),
        ));
    }
    if config.name.trim().is_empty() || config.name.len() > 200 {
        issues.push(Issue::error(Some(id), "the name must be 1 to 200 bytes"));
    }
    check_string(id, "the description", &config.description, &mut issues);
    for (what, value) in [
        ("the project", &config.project),
        ("the provider", &config.provider),
        ("the target", &config.target),
        ("the build configuration", &config.build_configuration),
        ("the adapter", &config.adapter),
        ("the launch profile", &config.launch_profile),
        ("the folder", &config.root),
    ] {
        if let Some(value) = value {
            check_string(id, what, value, &mut issues);
        }
    }
    if config.args.len() > MAX_ARGS {
        issues.push(Issue::error(
            Some(id),
            format!("more than {MAX_ARGS} arguments"),
        ));
    }
    for arg in &config.args {
        check_string(id, "an argument", arg, &mut issues);
    }
    if let Some(cwd) = &config.cwd
        && relative_inside(cwd).is_none()
    {
        issues.push(Issue::error(
            Some(id),
            format!("the working folder `{cwd}` must be relative and stay inside the folder"),
        ));
    }
    if let Some(toolchain) = &config.toolchain
        && !is_toolchain_ref(toolchain)
    {
        issues.push(Issue::error(
            Some(id),
            format!(
                "the toolchain `{toolchain}` must be a requirement such as `dotnet` or `dotnet>=8`, not a path"
            ),
        ));
    }
    if let Some(unused) = config.unused_settings() {
        issues.push(Issue::warning(Some(id), unused));
    }
    if let Some(browser) = &config.browser
        && let Err(why) = crate::run_pages::page_address(browser)
    {
        issues.push(Issue::error(Some(id), why));
    }
    check_env(id, &config.env, scope, &mut issues);
    if config.before.len() > MAX_BEFORE {
        issues.push(Issue::error(
            Some(id),
            format!("more than {MAX_BEFORE} steps before"),
        ));
    }
    for (name, o) in &config.platform {
        if !matches!(name.as_str(), "windows" | "macos" | "linux") {
            issues.push(Issue::error(
                Some(id),
                format!("unknown platform `{name}` (windows, macos or linux)"),
            ));
        }
        if let Some(cwd) = &o.cwd
            && relative_inside(cwd).is_none()
        {
            issues.push(Issue::error(
                Some(id),
                format!("the {name} working folder must be relative and stay inside the folder"),
            ));
        }
        if o.args.as_ref().is_some_and(|a| a.len() > MAX_ARGS) {
            issues.push(Issue::error(
                Some(id),
                format!("more than {MAX_ARGS} {name} arguments"),
            ));
        }
        check_env(id, &o.env, scope, &mut issues);
    }
    match &config.kind {
        RunKind::Launch => {
            let starts = [
                config.target.is_some(),
                config.program.is_some(),
                config.module.is_some(),
            ];
            match starts.iter().filter(|s| **s).count() {
                0 => issues.push(Issue::error(
                    Some(id),
                    "a launch needs a target, a program or a module",
                )),
                1 => {}
                _ if config.module.is_some() => issues.push(Issue::error(
                    Some(id),
                    "a launch of a module names no target or program",
                )),
                _ => {}
            }
            if let Some(module) = &config.module
                && !ide_languages::provider::DebugRequest::valid_module(module)
            {
                issues.push(Issue::error(
                    Some(id),
                    format!("`{module}` is not a module name (dotted names only, as `pkg.cli`)"),
                ));
            }
            if let Some(program) = &config.program
                && relative_inside(program).is_none()
            {
                issues.push(Issue::error(
                    Some(id),
                    "a launch program must be a file inside the folder (relative)",
                ));
            }
        }
        RunKind::Attach if config.endpoint.is_some() => {
            if config.process.is_some() {
                issues.push(Issue::error(
                    Some(id),
                    "an attach names a process id or an endpoint, not both",
                ));
            }
            if let Some(endpoint) = &config.endpoint
                && let Err(e) = crate::attach::parse_endpoint(endpoint)
            {
                issues.push(Issue::error(Some(id), e));
            } else if scope == Scope::Shared {
                // Workspace files are not the person's word.
                issues.push(Issue::warning(
                    Some(id),
                    "an endpoint in a shared file is used only after you confirm it on this computer",
                ));
            }
        }
        RunKind::Attach => {
            if config.process.is_none() {
                issues.push(Issue::error(
                    Some(id),
                    "an attach needs a process id or an endpoint",
                ));
            } else if scope == Scope::Shared {
                // A process number means something on one computer, until
                // that process ends; then it can name another one.
                issues.push(Issue::warning(
                    Some(id),
                    "a process id in a shared file names a process on one computer only, until it ends; keep attach configurations private",
                ));
            }
        }
        RunKind::Page => match &config.browser {
            None => issues.push(Issue::error(
                Some(id),
                "debugging a page needs its address, such as http://localhost:5173",
            )),
            // An address that is no address was reported above.
            Some(url) if crate::run_pages::page_address(url).is_ok() => {
                if let Err(e) = crate::run_pages::local_page(url) {
                    issues.push(Issue::error(Some(id), e));
                }
            }
            Some(_) => {}
        },
        RunKind::Custom => match &config.program {
            None => issues.push(Issue::error(
                Some(id),
                "a custom configuration needs a program",
            )),
            Some(program) => {
                check_string(id, "the program", program, &mut issues);
                if scope == Scope::Shared && Path::new(program).is_absolute() {
                    issues.push(Issue::error(
                        Some(id),
                        "a shared custom program must be a name on PATH or a path inside the folder",
                    ));
                }
            }
        },
        RunKind::Compound => {
            if config.components.is_empty() {
                issues.push(Issue::error(
                    Some(id),
                    "a compound needs at least one component",
                ));
            }
            if config.components.len() > MAX_COMPONENTS {
                issues.push(Issue::error(
                    Some(id),
                    format!("more than {MAX_COMPONENTS} components"),
                ));
            }
            for c in &config.components {
                if c.timeout
                    .is_some_and(|t| t == 0 || t > MAX_READY_TIMEOUT_SECS)
                {
                    issues.push(Issue::error(
                        Some(id),
                        format!("a readiness timeout is 1 to {MAX_READY_TIMEOUT_SECS} seconds"),
                    ));
                }
                if let Readiness::Delay(ms) = c.ready
                    && ms > 60_000
                {
                    issues.push(Issue::error(
                        Some(id),
                        "a readiness delay is at most a minute",
                    ));
                }
                if let Readiness::Output(text) = &c.ready
                    && (text.is_empty() || text.len() > 256)
                {
                    issues.push(Issue::error(
                        Some(id),
                        "a readiness text must be 1 to 256 bytes",
                    ));
                }
            }
        }
        RunKind::Service => match &config.service {
            None => issues.push(Issue::error(
                Some(id),
                "a service configuration names its service",
            )),
            Some(service) => check_service(id, service, &mut issues),
        },
        RunKind::Build
        | RunKind::Test
        | RunKind::Benchmark
        | RunKind::Profile
        | RunKind::Provider(_) => {
            if config.project.is_none() {
                issues.push(Issue::error(
                    Some(id),
                    format!("a {} configuration needs a project", config.kind),
                ));
            }
        }
    }
    issues
}

/// The parts of a service configuration that can be checked without the
/// service: what it declares is checked where it is known
/// ([`crate::Ide::service_run_problems`]).
fn check_service(id: &str, service: &ServiceRun, issues: &mut Vec<Issue>) {
    let mut error = |message: String| issues.push(Issue::error(Some(id), message));
    if ide_contracts::QualifiedId::parse(&service.service).is_err() {
        error(format!("`{}` is not the id of a service", service.service));
    }
    match (&service.run, &service.action) {
        (Some(_), None) => {
            if !service.resources.is_empty() || service.until != Until::Done {
                error("resources and `until` belong to an action".into());
            }
        }
        (None, Some(_)) => {
            if !service.settings.is_empty() {
                error("settings belong to a run type".into());
            }
            let most = ide_contracts::MAX_ACTION_NODES as usize;
            if service.resources.is_empty() || service.resources.len() > most {
                error(format!("an action is for 1 to {most} resources"));
            }
            for resource in &service.resources {
                if ide_contracts::NodeId::parse(resource).is_err() {
                    error("a resource is named by the id its service gives it".into());
                }
            }
        }
        _ => error("a service configuration starts something or carries out an action".into()),
    }
    if service.settings.len() > ide_contracts::MAX_RUN_FIELDS {
        error(format!(
            "more than {} settings",
            ide_contracts::MAX_RUN_FIELDS
        ));
    }
    for value in service.settings.values() {
        if value.len() > ide_contracts::MAX_RUN_VALUE {
            error(format!(
                "a setting is longer than {} bytes",
                ide_contracts::MAX_RUN_VALUE
            ));
        }
    }
}

/// Compound components and `before` steps that name configurations: they
/// must exist, a compound may not contain a compound, and the `after`
/// order may not loop.
fn check_references(
    config: &RunConfiguration,
    ids: &BTreeSet<String>,
    kinds: &BTreeMap<String, RunKind>,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let id = config.id.as_str();
    if config.kind != RunKind::Compound {
        return issues;
    }
    let members: BTreeSet<&str> = config
        .components
        .iter()
        .map(|c| c.configuration.as_str())
        .collect();
    if members.len() != config.components.len() {
        issues.push(Issue::error(Some(id), "a component is listed twice"));
    }
    for c in &config.components {
        if !ids.contains(&c.configuration) {
            issues.push(Issue::error(
                Some(id),
                format!("component `{}` does not exist", c.configuration),
            ));
        } else if kinds.get(&c.configuration) == Some(&RunKind::Compound) {
            issues.push(Issue::error(
                Some(id),
                format!("component `{}` is itself a compound", c.configuration),
            ));
        }
        if c.ready == Readiness::Healthy && kinds.get(&c.configuration) != Some(&RunKind::Service) {
            issues.push(Issue::error(
                Some(id),
                format!(
                    "`{}` is not in a service, so nothing says when it is well",
                    c.configuration
                ),
            ));
        }
        for after in &c.after {
            if !members.contains(after.as_str()) {
                issues.push(Issue::error(
                    Some(id),
                    format!(
                        "`{}` waits for `{after}`, which is not a component",
                        c.configuration
                    ),
                ));
            }
        }
    }
    if component_order(config).is_none() {
        issues.push(Issue::error(
            Some(id),
            "the components wait for each other in a loop",
        ));
    }
    issues
}

/// The components in start order (each after everything it waits for),
/// or `None` when the waits loop.
pub fn component_order(config: &RunConfiguration) -> Option<Vec<&Component>> {
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    while out.len() < config.components.len() {
        let next = config.components.iter().find(|c| {
            !done.contains(c.configuration.as_str())
                && c.after.iter().all(|a| {
                    done.contains(a.as_str())
                        || !config.components.iter().any(|o| &o.configuration == a)
                })
        })?;
        done.insert(next.configuration.as_str());
        out.push(next);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARED: &str = r#"
version = 1

[[configuration]]
id = "api"
name = "API"
type = "launch"
project = "api"
target = "Api"
toolchain = "dotnet>=8"
args = ["--urls", "http://localhost:5000"]
env = [{ name = "ASPNETCORE_ENVIRONMENT", value = "Development" }, { name = "DB_PASSWORD", secret = "db" }]

[configuration.platform.windows]
args = ["--urls", "http://127.0.0.1:5000"]

[[configuration]]
id = "web"
name = "Frontend"
type = "launch"
project = "web"
target = "dev"
browser = "http://localhost:5173"

[[configuration]]
id = "both"
name = "API and frontend"
type = "compound"
components = [
  { configuration = "api", ready = { output = "Now listening" } },
  { configuration = "web", after = ["api"] },
]
"#;

    #[test]
    fn a_setting_its_type_does_not_use_is_reported() {
        let mut c = RunConfiguration::new("api", "API", RunKind::Launch);
        c.program = Some("main.py".into());
        c.build_configuration = Some("Release".into());
        c.console = Console::Terminal;
        c.adapter = Some("other".into());
        c.browser = Some("http://localhost:5000".into());
        assert_eq!(check(&c, Scope::Shared), []);
        c.kind = RunKind::Build;
        c.program = None;
        c.project = Some("api".into());
        assert_eq!(
            check(&c, Scope::Shared),
            [Issue::warning(
                Some("api"),
                "A `build` configuration does not use the debug adapter, the terminal, \
                 the browser page: it starts as if not set."
            )]
        );
    }

    #[test]
    fn a_console_of_none_reads_as_the_one_it_always_was() {
        let text = "version = 1\n[[configuration]]\nid = \"a\"\nname = \"A\"\n\
                    type = \"custom\"\nprogram = \"tool\"\nconsole = \"none\"\n";
        let parsed = parse_shared(text);
        assert_eq!(parsed.configurations[0].console, Console::Integrated);
    }

    #[test]
    fn a_damaged_project_entry_costs_only_itself() {
        let file = PrivateFile::parse(
            "version = 1\n[[workspace]]\nroot = \"/w\"\nselected = \"api\"\n\
             [[workspace.project]]\nfolder = \"/w\"\nid = \"a\"\n\
             env = [{ name = \"MODE\", value = \"x\" }]\n\
             [[workspace.project]]\nfolder = \"/w\"\nenv = 3\n",
        );
        let kept = file.workspace(Path::new("/w")).unwrap();
        assert_eq!(kept.selected.as_deref(), Some("api"));
        assert_eq!(kept.projects.len(), 1);
        assert_eq!(file.issues.len(), 1, "{:?}", file.issues);
        // Written and read again unchanged.
        let again = PrivateFile::parse(&file.to_text().unwrap());
        assert_eq!(again.workspaces, file.workspaces);
        assert!(again.issues.is_empty());
    }

    #[test]
    fn a_shared_file_parses_and_round_trips() {
        let file = parse_shared(SHARED);
        assert_eq!(file.issues, []);
        assert!(!file.read_only);
        assert_eq!(file.configurations.len(), 3);
        let api = &file.configurations[0];
        assert_eq!(api.kind, RunKind::Launch);
        assert_eq!(api.env[1], EnvEntry::secret("DB_PASSWORD", "db"));
        let windows = api.for_platform("windows");
        assert_eq!(windows.args[1], "http://127.0.0.1:5000");
        assert!(windows.platform.is_empty());
        assert_eq!(api.for_platform("linux").args[1], "http://localhost:5000");

        let text = write_shared(&file.configurations).unwrap();
        assert!(text.starts_with("version = 1"), "{text}");
        assert_eq!(parse_shared(&text).configurations, file.configurations);
    }

    #[test]
    fn bad_entries_are_reported_and_the_rest_load() {
        let file = parse_shared(
            r#"
[[configuration]]
id = "ok"
name = "OK"
type = "custom"
program = "make"

[[configuration]]
id = "typo"
name = "Typo"
type = "launch"
progam = "x"

[[configuration]]
id = "ok"
name = "Again"
type = "custom"
program = "make"

[[configuration]]
id = "../evil"
name = "Bad"
type = "launch"
program = "../../etc/passwd"
cwd = "/tmp"
toolchain = "/usr/bin/dotnet"
"#,
        );
        let ids: Vec<_> = file.configurations.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["ok", "../evil"]);
        let messages: Vec<_> = file.issues.iter().map(|i| i.message.as_str()).collect();
        assert!(
            messages
                .iter()
                .any(|m| m.contains("configuration 2 is not valid")),
            "{messages:?}"
        );
        assert!(messages.iter().any(|m| m.contains("used twice")));
        let evil: Vec<_> = file
            .issues
            .iter()
            .filter(|i| i.id.as_deref() == Some("../evil"))
            .collect();
        assert!(evil.len() >= 4, "{evil:?}");
        assert!(evil.iter().any(|i| i.message.contains("not a path")));
    }

    #[test]
    fn a_newer_format_is_read_only_and_bad_toml_loads_nothing() {
        let newer = parse_shared("version = 9\n");
        assert!(newer.read_only);
        let broken = parse_shared("[[configuration]\n");
        assert!(broken.read_only && broken.configurations.is_empty());
        assert_eq!(broken.issues[0].severity, Severity::Error);
    }

    #[test]
    fn secrets_never_reach_the_shared_file_and_are_masked_in_debug_output() {
        let mut config = RunConfiguration::new("x", "X", RunKind::Custom);
        config.program = Some("tool".into());
        config.env.push(EnvEntry::text("API_TOKEN", "hunter2"));
        let issues = check(&config, Scope::Shared);
        assert!(
            issues
                .iter()
                .any(|i| i.severity == Severity::Warning && i.message.contains("API_TOKEN"))
        );
        assert!(check(&config, Scope::Private).is_empty());
        assert!(!format!("{config:?}").contains("hunter2"));

        let mut secrets = Secrets::default();
        secrets.set("db", Some("s3cret".into())).unwrap();
        assert!(!format!("{secrets:?}").contains("s3cret"));
        let again = Secrets::parse(&secrets.to_text());
        assert_eq!(again.get("db"), Some("s3cret"));
        assert!(secrets.set("../x", Some("v".into())).is_err());
    }

    #[test]
    fn private_entries_override_shared_ones_and_order_is_the_persons() {
        let shared = vec![(PathBuf::from("/w"), parse_shared(SHARED))];
        let mut mine = RunConfiguration::new("api", "API (mine)", RunKind::Launch);
        mine.project = Some("api".into());
        mine.target = Some("Api".into());
        let mut own = RunConfiguration::new("scratch", "Scratch", RunKind::Custom);
        own.program = Some("make".into());
        let private = PrivateWorkspace {
            root: PathBuf::from("/w"),
            favourites: vec!["web".into()],
            order: vec!["scratch".into()],
            configurations: vec![mine, own],
            ..PrivateWorkspace::default()
        };
        let entries = combine(&shared, &private, Path::new("/w"));
        let ids: Vec<_> = entries.iter().map(|e| e.config.id.as_str()).collect();
        assert_eq!(ids, ["scratch", "web", "api", "both"]);
        let api = entries.iter().find(|e| e.config.id == "api").unwrap();
        assert_eq!((api.scope, api.overrides_shared), (Scope::Private, true));
        assert_eq!(api.config.name, "API (mine)");
        assert!(entries.iter().all(Entry::runnable), "{entries:?}");

        let mut file = PrivateFile::default();
        file.set_workspace(private.clone());
        let back = PrivateFile::parse(&file.to_text().unwrap());
        assert_eq!(back.workspace(Path::new("/w")), Some(&private));
    }

    #[test]
    fn compounds_need_existing_acyclic_non_compound_components() {
        let mut file = parse_shared(SHARED);
        let both = file
            .configurations
            .iter_mut()
            .find(|c| c.id == "both")
            .unwrap();
        let order: Vec<_> = component_order(both)
            .unwrap()
            .iter()
            .map(|c| c.configuration.clone())
            .collect();
        assert_eq!(order, ["api", "web"]);
        both.components[0].after = vec!["web".into()];
        both.components.push(Component {
            configuration: "missing".into(),
            after: Vec::new(),
            ready: Readiness::Started,
            timeout: None,
        });
        let mut nested = RunConfiguration::new("outer", "Outer", RunKind::Compound);
        nested.components.push(Component {
            configuration: "both".into(),
            after: Vec::new(),
            ready: Readiness::Exited,
            timeout: None,
        });
        file.configurations.push(nested);
        let entries = combine(
            &[(PathBuf::from("/w"), file)],
            &PrivateWorkspace::default(),
            Path::new("/w"),
        );
        let issues = |id: &str| {
            entries
                .iter()
                .find(|e| e.config.id == id)
                .unwrap()
                .issues
                .iter()
                .map(|i| i.message.clone())
                .collect::<Vec<_>>()
        };
        let both = issues("both");
        assert!(both.iter().any(|m| m.contains("loop")), "{both:?}");
        assert!(both.iter().any(|m| m.contains("`missing` does not exist")));
        assert!(
            issues("outer")
                .iter()
                .any(|m| m.contains("itself a compound"))
        );
    }

    #[test]
    fn toolchain_references_and_paths() {
        for ok in ["dotnet", "dotnet>=8", "node>=20.1", "python>=3.12"] {
            assert!(is_toolchain_ref(ok), "{ok}");
        }
        for bad in [
            "/usr/bin/dotnet",
            "C:\\dotnet\\dotnet.exe",
            "../node",
            "",
            "node>=",
            "x>=1 <2",
        ] {
            assert!(!is_toolchain_ref(bad), "{bad}");
        }
        assert!(relative_inside("src/app").is_some());
        for bad in ["/abs", "..", "a/../../b", "C:\\x", "\\\\server\\x", ""] {
            assert!(relative_inside(bad).is_none(), "{bad}");
        }
    }
}
