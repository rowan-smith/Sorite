//! Run and debug configurations in the native workbench (U15, after
//! NF-018): the toolbar's configuration selector, the configuration
//! editor's list and form, and the status item.
//!
//! The core owns the configurations (Phase 3 018, ADR 0063): their
//! files, the selection, favourites, secrets, validation at the
//! execution boundary, previews and sessions. This model only shapes
//! them for a view and turns the person's form back into a
//! [`RunConfiguration`]; it never reads or writes a file. Which fields a
//! form shows depends only on the configuration's type, never on a
//! language: types come from the core and the language modules.
//!
//! A secret's value never reaches the form: a secret variable names an
//! entry of the person's secrets file, and typing a value replaces that
//! entry when the form is applied (an empty value keeps it).

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::problem_format::ProblemFormat;
use ide_core::run_sessions::{RunMode, RunPreview};
use ide_core::runconfig::{
    self, Component, Console, Entry, EnvEntry, EnvEntryValue, Issue, PlatformOverride,
    ProfileMeasure, Readiness, RunConfiguration, RunKind, Scope, ServiceRun, Severity,
};
use ide_core::services::ServiceKindView;

/// A form field; which appear depends on the type ([`fields`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Project,
    Target,
    Program,
    /// Launch: a module run by name (`python -m`, P4-026).
    Module,
    Arguments,
    Folder,
    Environment,
    Toolchain,
    BuildConfiguration,
    LaunchProfile,
    /// Profile configurations: CPU or allocations (P4-025).
    Measure,
    Adapter,
    Console,
    /// How a command writes problems (DS-015).
    Problems,
    Browser,
    Process,
    /// Attach: a loopback endpoint instead of a process (P4-026).
    Endpoint,
    Before,
    Components,
    /// What it does in a service (DS-005), drawn as one group.
    Service,
}

impl Field {
    /// The label beside the control.
    pub fn label(self, kind: &RunKind) -> &'static str {
        match self {
            Field::Project => "Project",
            Field::Target => "Target",
            Field::Program if *kind == RunKind::Custom => "Command",
            Field::Program => "Program",
            Field::Module => "Module",
            Field::Arguments => "Arguments",
            Field::Folder if *kind == RunKind::Page => "Served folder",
            Field::Folder => "Working folder",
            Field::Environment => "Environment",
            Field::Toolchain => "Runtime or SDK",
            Field::BuildConfiguration => "Build configuration",
            Field::LaunchProfile => "Launch profile",
            Field::Measure => "Measure",
            Field::Adapter => "Debug adapter",
            Field::Console => "Console",
            Field::Problems => "Problems in its output",
            Field::Browser if *kind == RunKind::Page => "Page",
            Field::Browser => "Open in browser",
            Field::Process => "Process id",
            Field::Endpoint => "Or endpoint",
            Field::Before => "Before launch",
            Field::Components => "Configurations",
            Field::Service => "Service",
        }
    }

    /// The hint inside an empty text field.
    pub fn hint(self, kind: &RunKind) -> &'static str {
        match self {
            Field::Project => "a discovered project",
            Field::Target => "a binary, startup project, main class or script",
            Field::Program if *kind == RunKind::Custom => "a name on PATH, or a path",
            Field::Program => "a file inside the folder (relative)",
            Field::Module => "a module run by name, as python -m pkg.cli",
            Field::Arguments => "one per line, passed exactly as written",
            Field::Folder if *kind == RunKind::Page => {
                "relative to the folder (empty: the project)"
            }
            Field::Folder => "relative to the folder (empty: the folder)",
            Field::Toolchain => "a requirement such as dotnet>=8 or node",
            Field::BuildConfiguration => "Debug, release…",
            Field::LaunchProfile => "a profile the project defines",
            Field::Adapter => "one the language module offers",
            Field::Browser if *kind == RunKind::Page => {
                "http://localhost:5173 (this computer only)"
            }
            Field::Browser => "https://localhost:5001",
            Field::Process => "the running process's number",
            Field::Endpoint => "127.0.0.1:5678 (this computer only)",
            _ => "",
        }
    }
}

/// The fields a type's form shows, in order (U15: project or target,
/// runtime, program, arguments, folder, environment, console, steps
/// before).
pub fn fields(kind: &RunKind) -> &'static [Field] {
    use Field::*;
    match kind {
        RunKind::Launch => &[
            Project,
            Target,
            Program,
            Module,
            Arguments,
            Folder,
            Environment,
            Toolchain,
            BuildConfiguration,
            LaunchProfile,
            Adapter,
            Console,
            Browser,
            Before,
        ],
        RunKind::Attach => &[Project, Process, Endpoint, Adapter],
        RunKind::Page => &[Project, Browser, Folder, Before],
        RunKind::Custom => &[
            Program,
            Arguments,
            Folder,
            Environment,
            Toolchain,
            Console,
            Problems,
            Browser,
            Before,
        ],
        RunKind::Compound => &[Components],
        RunKind::Service => &[Service, Environment, Problems, Browser, Before],
        RunKind::Profile => &[
            Project,
            Target,
            Measure,
            Arguments,
            Folder,
            Environment,
            Toolchain,
            Before,
        ],
        RunKind::Build | RunKind::Test | RunKind::Benchmark | RunKind::Provider(_) => &[
            Project,
            Target,
            Arguments,
            Folder,
            Environment,
            Toolchain,
            BuildConfiguration,
            Before,
        ],
    }
}

/// A type's name for people.
pub fn kind_label(kind: &RunKind) -> String {
    match kind {
        RunKind::Launch => "Launch".into(),
        RunKind::Attach => "Attach to Process".into(),
        RunKind::Page => "Web Page".into(),
        RunKind::Build => "Build".into(),
        RunKind::Test => "Test".into(),
        RunKind::Benchmark => "Benchmark".into(),
        RunKind::Profile => "Profile".into(),
        RunKind::Custom => "Command".into(),
        RunKind::Compound => "Compound".into(),
        RunKind::Service => "Service".into(),
        RunKind::Provider(name) => format!("Provider: {name}"),
    }
}

/// The types a new configuration can have (provider types arrive with
/// suggestions and files: only their provider knows their fields).
pub const NEW_KINDS: [RunKind; 10] = [
    RunKind::Launch,
    RunKind::Test,
    RunKind::Build,
    RunKind::Benchmark,
    RunKind::Profile,
    RunKind::Custom,
    RunKind::Attach,
    RunKind::Page,
    RunKind::Compound,
    RunKind::Service,
];

/// The types offered now: one in a service only when a service can start
/// something.
pub fn new_kinds(ide: &Ide) -> Vec<RunKind> {
    NEW_KINDS
        .into_iter()
        .filter(|k| {
            let starts =
                |s: &ServiceKindView| s.off.is_none() && !s.descriptor.run_types.is_empty();
            *k != RunKind::Service || ide.service_kinds().iter().any(starts)
        })
        .collect()
}

/// Where a configuration is kept, for people.
pub fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::Shared => "Project (shared, .sorite/run.toml)",
        Scope::Private => "This computer only",
    }
}

// ---- the list and the selector ---------------------------------------------

/// One configuration in the selector or the editor's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub kind: RunKind,
    pub scope: Scope,
    pub favourite: bool,
    /// The toolbar runs it.
    pub selected: bool,
    /// A private configuration that replaces a shared one of its id.
    pub overrides_shared: bool,
    /// The first problem that stops it from running.
    pub problem: Option<String>,
}

impl Row {
    fn of(e: &Entry, selected: Option<&str>) -> Row {
        Row {
            id: e.config.id.clone(),
            name: e.config.name.clone(),
            kind: e.config.kind.clone(),
            scope: e.scope,
            favourite: e.favourite,
            selected: selected == Some(e.config.id.as_str()),
            overrides_shared: e.overrides_shared,
            problem: e
                .issues
                .iter()
                .find(|i| i.severity == Severity::Error)
                .map(|i| i.message.clone()),
        }
    }

    /// The detail after the name: type, and where it is kept.
    pub fn detail(&self) -> String {
        let place = match (self.scope, self.overrides_shared) {
            (Scope::Private, true) => " · this computer (replaces the shared one)",
            (Scope::Private, false) => " · this computer",
            (Scope::Shared, _) => "",
        };
        format!("{}{place}", kind_label(&self.kind))
    }
}

/// Every configuration in the person's order.
pub fn rows(ide: &Ide) -> Vec<Row> {
    let selected = ide
        .selected_run_configuration()
        .map(|e| e.config.id.clone());
    ide.run_configurations()
        .iter()
        .map(|e| Row::of(e, selected.as_deref()))
        .collect()
}

/// The toolbar selector: favourites first, then the rest, each in the
/// person's order.
pub fn selector(ide: &Ide) -> Vec<Row> {
    let mut all = rows(ide);
    all.sort_by_key(|r| !r.favourite);
    all
}

/// The status item (`sorite.status.run`): the selected configuration and
/// how many sessions run, why Run is off, and whether that is a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusItem {
    pub text: String,
    pub tooltip: String,
    pub problem: bool,
}

pub fn status_item(ide: &Ide) -> Option<StatusItem> {
    let text = ide.run_status()?;
    let selection = ide.run_selection()?;
    let (tooltip, problem) = match (&selection.run_disabled, &selection.debug_disabled) {
        (Some(run), Some(_)) => (format!("Cannot run: {run}"), true),
        (Some(run), None) => (format!("Debug only: {run}"), false),
        (None, _) => (
            format!(
                "Run configuration: {} ({}). Click to choose another.",
                selection.name,
                kind_label(&selection.kind)
            ),
            false,
        ),
    };
    Some(StatusItem {
        text,
        tooltip,
        problem,
    })
}

// ---- the form -----------------------------------------------------------------

/// One environment variable in the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvRow {
    pub name: String,
    /// The value of a plain variable; for a secret, a new value to store
    /// (empty keeps the stored one).
    pub value: String,
    pub secret: bool,
    /// The entry of the secrets file a secret variable reads.
    pub secret_name: String,
}

impl EnvRow {
    /// A stored variable; a secret's value never reaches the form.
    pub fn of(entry: &EnvEntry) -> Self {
        match &entry.value {
            EnvEntryValue::Value(v) => EnvRow {
                name: entry.name.clone(),
                value: v.clone(),
                secret: false,
                secret_name: String::new(),
            },
            EnvEntryValue::Secret(s) => EnvRow {
                name: entry.name.clone(),
                value: String::new(),
                secret: true,
                secret_name: s.clone(),
            },
        }
    }

    /// The variable to store; `None` for a row without a name.
    pub fn entry(&self) -> Option<EnvEntry> {
        let name = optional(&self.name)?;
        Some(if self.secret {
            let secret = optional(&self.secret_name).unwrap_or_else(|| name.clone());
            EnvEntry::secret(name, secret)
        } else {
            EnvEntry::text(name, self.value.clone())
        })
    }
}

/// When a compound's component counts as ready, as the form edits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadyChoice {
    #[default]
    Started,
    Exited,
    Output,
    Delay,
    /// Something in a service only.
    Healthy,
}

impl ReadyChoice {
    pub const ALL: [ReadyChoice; 5] = [
        Self::Started,
        Self::Exited,
        Self::Output,
        Self::Delay,
        Self::Healthy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Started => "once started",
            Self::Exited => "once it exits successfully",
            Self::Output => "once its output contains",
            Self::Delay => "after a delay (ms)",
            Self::Healthy => "once its service says it is well",
        }
    }
}

/// One component of a compound in the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentRow {
    pub configuration: String,
    /// Components it waits for (configuration ids).
    pub after: Vec<String>,
    pub ready: ReadyChoice,
    /// The output text or the delay, by [`ReadyChoice`].
    pub ready_value: String,
    /// Seconds (empty: the default).
    pub timeout: String,
}

/// A configuration being edited. Text fields hold what the person typed;
/// [`Draft::to_config`] turns them into a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The id it had when the form opened (`None`: a new one).
    pub original: Option<String>,
    pub scope: Scope,
    pub id: String,
    /// The id follows the name until the person edits it.
    pub id_edited: bool,
    pub name: String,
    pub kind: RunKind,
    pub description: String,
    pub project: String,
    pub target: String,
    pub program: String,
    pub module: String,
    pub args: String,
    pub cwd: String,
    pub env: Vec<EnvRow>,
    pub toolchain: String,
    pub build_configuration: String,
    pub launch_profile: String,
    pub profile_kind: ProfileMeasure,
    pub adapter: String,
    pub console: Console,
    pub problems: Option<ProblemFormat>,
    pub browser: String,
    pub process: String,
    pub endpoint: String,
    pub before: Vec<String>,
    pub components: Vec<ComponentRow>,
    pub service: ServiceRun,
    /// Kept as they were: the folder label, the provider and the
    /// per-platform values (edited in the file).
    pub root: Option<String>,
    pub provider: Option<String>,
    pub platform: BTreeMap<String, PlatformOverride>,
}

/// An id from a name: lower-case letters, digits and `-`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let out = &out[..out.len().min(runconfig::MAX_ID_BYTES - 4)];
    if out.is_empty() {
        "configuration".into()
    } else {
        out.to_owned()
    }
}

/// `base`, or `base-2`, `base-3`… when taken.
pub fn free_id(base: &str, taken: &[String]) -> String {
    let free = |id: &str| !taken.iter().any(|t| t == id);
    if free(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| free(id))
        .unwrap_or_else(|| base.to_owned())
}

fn text(value: &Option<String>) -> String {
    value.clone().unwrap_or_default()
}

fn optional(value: &str) -> Option<String> {
    let v = value.trim();
    (!v.is_empty()).then(|| v.to_owned())
}

impl Draft {
    /// A new configuration of `kind`, private until the person shares it.
    pub fn new(kind: RunKind, taken: &[String]) -> Draft {
        let name = format!("New {}", kind_label(&kind));
        let mut d = Draft::from_config(&RunConfiguration::new("", name, kind), Scope::Private);
        d.original = None;
        d.id_edited = false;
        d.id = free_id(&slug(&d.name), taken);
        d
    }

    /// A form for `config` as kept in `scope` (a suggestion is new: its
    /// `original` is `None`).
    pub fn from_config(config: &RunConfiguration, scope: Scope) -> Draft {
        Draft {
            original: None,
            scope,
            id: config.id.clone(),
            id_edited: true,
            name: config.name.clone(),
            kind: config.kind.clone(),
            description: config.description.clone(),
            project: text(&config.project),
            target: text(&config.target),
            program: text(&config.program),
            module: text(&config.module),
            args: config.args.join("\n"),
            cwd: text(&config.cwd),
            env: config.env.iter().map(EnvRow::of).collect(),
            toolchain: text(&config.toolchain),
            build_configuration: text(&config.build_configuration),
            launch_profile: text(&config.launch_profile),
            profile_kind: config.profile_kind,
            adapter: text(&config.adapter),
            console: config.console,
            problems: config.problems,
            browser: text(&config.browser),
            process: config.process.map(|p| p.to_string()).unwrap_or_default(),
            endpoint: text(&config.endpoint),
            before: config.before.clone(),
            components: config
                .components
                .iter()
                .map(|c| {
                    let (ready, ready_value) = match &c.ready {
                        Readiness::Started => (ReadyChoice::Started, String::new()),
                        Readiness::Exited => (ReadyChoice::Exited, String::new()),
                        Readiness::Output(t) => (ReadyChoice::Output, t.clone()),
                        Readiness::Delay(ms) => (ReadyChoice::Delay, ms.to_string()),
                        Readiness::Healthy => (ReadyChoice::Healthy, String::new()),
                    };
                    ComponentRow {
                        configuration: c.configuration.clone(),
                        after: c.after.clone(),
                        ready,
                        ready_value,
                        timeout: c.timeout.map(|t| t.to_string()).unwrap_or_default(),
                    }
                })
                .collect(),
            service: config.service.clone().unwrap_or_default(),
            root: config.root.clone(),
            provider: config.provider.clone(),
            platform: config.platform.clone(),
        }
    }

    /// Whether the form shows `field`.
    pub fn shows(&self, field: Field) -> bool {
        match field {
            // An action has no program that could read a variable or
            // write anything.
            Field::Environment | Field::Problems if self.kind == RunKind::Service => {
                self.service.action.is_none()
            }
            // A terminal keeps its output for itself.
            Field::Problems => self.console != Console::Terminal,
            _ => true,
        }
    }

    /// A form for a configuration in the list.
    pub fn from_entry(entry: &Entry) -> Draft {
        let mut d = Draft::from_config(&entry.config, entry.scope);
        d.original = Some(entry.config.id.clone());
        d
    }

    /// Change the name; a new configuration's id follows it.
    pub fn set_name(&mut self, name: String, taken: &[String]) {
        self.name = name;
        if !self.id_edited && self.original.is_none() {
            self.id = free_id(&slug(&self.name), taken);
        }
    }

    /// The configuration the form describes, or what the person must fix
    /// first in the form itself (numbers that are not numbers). The
    /// core's own checks follow in [`Draft::issues`].
    pub fn to_config(&self) -> Result<RunConfiguration, Vec<String>> {
        let mut errors = Vec::new();
        let mut c = RunConfiguration::new(self.id.trim(), self.name.trim(), self.kind.clone());
        c.description = self.description.trim().to_owned();
        c.root = self.root.clone();
        c.provider = self.provider.clone();
        c.platform = self.platform.clone();
        let shown = fields(&self.kind);
        let has = |f: Field| shown.contains(&f);
        if has(Field::Service) {
            c.service = Some(self.service.clone());
        }
        if has(Field::Project) {
            c.project = optional(&self.project);
        }
        if has(Field::Target) {
            c.target = optional(&self.target);
        }
        if has(Field::Program) {
            c.program = optional(&self.program);
        }
        if has(Field::Module) {
            c.module = optional(&self.module);
        }
        if has(Field::Arguments) {
            c.args = crate::model::tasks::args_from_text(&self.args);
        }
        if has(Field::Folder) {
            c.cwd = optional(&self.cwd);
        }
        if has(Field::Environment) && self.shows(Field::Environment) {
            c.env = self.env.iter().filter_map(EnvRow::entry).collect();
        }
        if has(Field::Toolchain) {
            c.toolchain = optional(&self.toolchain);
        }
        if has(Field::BuildConfiguration) {
            c.build_configuration = optional(&self.build_configuration);
        }
        if has(Field::LaunchProfile) {
            c.launch_profile = optional(&self.launch_profile);
        }
        if has(Field::Measure) {
            c.profile_kind = self.profile_kind;
        }
        if has(Field::Adapter) {
            c.adapter = optional(&self.adapter);
        }
        if has(Field::Console) {
            c.console = self.console;
        }
        if has(Field::Problems) && self.shows(Field::Problems) {
            c.problems = self.problems;
        }
        if has(Field::Browser) {
            c.browser = optional(&self.browser);
        }
        if has(Field::Process) {
            c.process = match self.process.trim() {
                "" => None,
                p => match p.parse::<u32>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        errors.push(format!("the process id `{p}` is not a number"));
                        None
                    }
                },
            };
        }
        if has(Field::Endpoint) {
            c.endpoint = optional(&self.endpoint);
        }
        if has(Field::Before) {
            c.before = self
                .before
                .iter()
                .map(|b| b.trim().to_owned())
                .filter(|b| !b.is_empty())
                .collect();
        }
        if has(Field::Components) {
            for row in self
                .components
                .iter()
                .filter(|r| !r.configuration.is_empty())
            {
                let ready = match row.ready {
                    ReadyChoice::Started => Readiness::Started,
                    ReadyChoice::Exited => Readiness::Exited,
                    ReadyChoice::Healthy => Readiness::Healthy,
                    ReadyChoice::Output => Readiness::Output(row.ready_value.clone()),
                    ReadyChoice::Delay => match row.ready_value.trim().parse::<u64>() {
                        Ok(ms) => Readiness::Delay(ms),
                        Err(_) => {
                            errors.push(format!(
                                "the delay of `{}` is not a number of milliseconds",
                                row.configuration
                            ));
                            Readiness::Delay(0)
                        }
                    },
                };
                let timeout = match row.timeout.trim() {
                    "" => None,
                    t => match t.parse::<u64>() {
                        Ok(n) => Some(n),
                        Err(_) => {
                            errors.push(format!(
                                "the timeout of `{}` is not a number of seconds",
                                row.configuration
                            ));
                            None
                        }
                    },
                };
                c.components.push(Component {
                    configuration: row.configuration.clone(),
                    after: row.after.clone(),
                    ready,
                    timeout,
                });
            }
        }
        if errors.is_empty() {
            Ok(c)
        } else {
            Err(errors)
        }
    }

    /// [`Self::issues`], and what the service of the configuration says.
    pub fn all_issues(&self, ide: &Ide) -> Vec<Issue> {
        let mut out = self.issues();
        if let Ok(config) = self.to_config() {
            out.extend(super::service_runs::issues(ide, &config));
        }
        out
    }

    /// Everything wrong with the form now: its own errors, then the
    /// core's checks of the configuration (the same as when it is
    /// saved; references to other configurations are checked on save).
    pub fn issues(&self) -> Vec<Issue> {
        match self.to_config() {
            Err(errors) => errors
                .into_iter()
                .map(|message| Issue {
                    id: Some(self.id.clone()),
                    severity: Severity::Error,
                    message,
                })
                .collect(),
            Ok(config) => runconfig::check(&config, self.scope),
        }
    }

    /// Secret values the person typed, to store on apply.
    pub fn new_secrets(&self) -> Vec<(String, String)> {
        if !fields(&self.kind).contains(&Field::Environment) {
            return Vec::new();
        }
        self.env
            .iter()
            .filter(|e| e.secret && !e.value.is_empty() && !e.name.trim().is_empty())
            .map(|e| {
                let name = optional(&e.secret_name).unwrap_or_else(|| e.name.trim().to_owned());
                (name, e.value.clone())
            })
            .collect()
    }
}

// ---- the editor -----------------------------------------------------------------

/// What the editor asks the person before it acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Delete the configuration in the form.
    Delete,
    /// Leave the form's changes to show another configuration (`None`:
    /// close the editor).
    Discard(Option<String>),
}

/// The configuration editor (U15): the list on the left, the form of
/// one configuration on the right. Changes stay in the form until
/// applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Editor {
    pub draft: Option<Draft>,
    /// The form as it was when shown or last applied (for "changed").
    saved: Option<Draft>,
    /// Problems the core reported for the last apply or delete.
    pub errors: Vec<String>,
    pub confirm: Option<Confirm>,
}

impl Editor {
    /// The editor showing the selected configuration.
    pub fn open(ide: &Ide) -> Editor {
        let mut e = Editor::default();
        if let Some(entry) = ide.selected_run_configuration() {
            e.show(Draft::from_entry(entry));
        }
        e
    }

    fn show(&mut self, draft: Draft) {
        self.saved = draft.original.is_some().then(|| draft.clone());
        self.draft = Some(draft);
        self.errors.clear();
        self.confirm = None;
    }

    /// The id the list marks as shown.
    pub fn shown(&self) -> Option<&str> {
        self.draft.as_ref().and_then(|d| d.original.as_deref())
    }

    /// The form differs from what is kept (a new one always does).
    pub fn changed(&self) -> bool {
        match (&self.draft, &self.saved) {
            (Some(d), Some(s)) => d != s,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// Show another configuration; with changes, asks first.
    pub fn select(&mut self, ide: &Ide, id: &str) {
        if self.shown() == Some(id) {
            return;
        }
        if self.changed() {
            self.confirm = Some(Confirm::Discard(Some(id.to_owned())));
            return;
        }
        self.show_saved(ide, id);
    }

    fn show_saved(&mut self, ide: &Ide, id: &str) {
        match ide.run_configuration(id) {
            Some(entry) => self.show(Draft::from_entry(entry)),
            None => {
                self.draft = None;
                self.saved = None;
            }
        }
    }

    /// Leave the changes, and go where the person was going. Returns
    /// true when the editor should close.
    pub fn discard(&mut self, ide: &Ide) -> bool {
        match self.confirm.take() {
            Some(Confirm::Discard(Some(id))) => {
                self.show_saved(ide, &id);
                false
            }
            Some(Confirm::Discard(None)) => true,
            other => {
                self.confirm = other;
                false
            }
        }
    }

    /// Close, asking first when the form has changes. Returns true when
    /// it can close now.
    pub fn close(&mut self) -> bool {
        if self.changed() {
            self.confirm = Some(Confirm::Discard(None));
            false
        } else {
            true
        }
    }

    fn taken(ide: &Ide) -> Vec<String> {
        ide.run_configurations()
            .iter()
            .map(|e| e.config.id.clone())
            .collect()
    }

    /// Start a new configuration of `kind` (shown until applied).
    pub fn create(&mut self, ide: &Ide, kind: RunKind) {
        self.show(Draft::new(kind, &Self::taken(ide)));
    }

    /// Start from a suggestion of the language modules.
    pub fn create_from(&mut self, suggestion: &RunConfiguration) {
        self.show(Draft::from_config(suggestion, Scope::Private));
    }

    /// The taken ids, for the form's name field.
    pub fn taken_ids(ide: &Ide) -> Vec<String> {
        Self::taken(ide)
    }

    /// Keep the form: store typed secrets, then save the configuration
    /// through the core (validated again there). Returns its id.
    pub fn apply(&mut self, ide: &mut Ide) -> Option<String> {
        let draft = self.draft.clone()?;
        self.errors.clear();
        let config = match draft.to_config() {
            Ok(c) => c,
            Err(errors) => {
                self.errors = errors;
                return None;
            }
        };
        for (name, value) in draft.new_secrets() {
            if let Err(e) = ide.set_run_secret(&name, Some(value)) {
                self.errors.push(e);
                return None;
            }
        }
        let id = config.id.clone();
        match ide.save_run_configuration(config, draft.scope, draft.original.as_deref()) {
            Ok(_warnings) => {
                // A secret's typed value is not kept in the form.
                self.show_saved(ide, &id);
                Some(id)
            }
            Err(issues) => {
                self.errors = issues.into_iter().map(|i| i.message).collect();
                None
            }
        }
    }

    /// Copy the shown configuration (saved first if it changed).
    pub fn duplicate(&mut self, ide: &mut Ide) -> Option<String> {
        let id = self.shown()?.to_owned();
        if self.changed() {
            self.apply(ide)?;
        }
        match ide.duplicate_run_configuration(&id) {
            Ok(copy) => {
                self.show_saved(ide, &copy);
                Some(copy)
            }
            Err(issues) => {
                self.errors = issues.into_iter().map(|i| i.message).collect();
                None
            }
        }
    }

    /// Delete the shown configuration from its file (after
    /// [`Confirm::Delete`]); a new one is just dropped.
    pub fn delete(&mut self, ide: &mut Ide) {
        self.confirm = None;
        let Some(draft) = self.draft.clone() else {
            return;
        };
        let Some(id) = draft.original.clone() else {
            self.draft = None;
            self.saved = None;
            return;
        };
        match ide.delete_run_configuration(&id, draft.scope) {
            Ok(()) => {
                // A deleted private override shows the shared one again.
                self.draft = None;
                self.saved = None;
                if ide.run_configuration(&id).is_some() {
                    self.show_saved(ide, &id);
                } else if let Some(first) = ide.run_configurations().first() {
                    let first = first.config.id.clone();
                    self.show_saved(ide, &first);
                }
            }
            Err(e) => self.errors = vec![e],
        }
    }

    /// Ask the services of the shown configuration how it would start, for
    /// [`Self::preview`]. Asking again costs nothing.
    pub fn prepare(&self, ide: &mut Ide) {
        let Some(entry) = self.shown().and_then(|id| ide.run_configuration(id)) else {
            return;
        };
        if self.changed() {
            return;
        }
        let ids: Vec<String> = std::iter::once(&entry.config.id)
            .chain(entry.config.components.iter().map(|c| &c.configuration))
            .cloned()
            .collect();
        for id in ids {
            ide.prepare_run_preview(&id);
        }
    }

    /// What Run or Debug of the shown configuration would start, when it
    /// is saved as shown (a changed form is previewed after Apply).
    pub fn preview(&self, ide: &Ide, mode: RunMode) -> Option<Result<RunPreview, String>> {
        if self.changed() {
            return None;
        }
        Some(ide.run_configuration_preview(self.shown()?, mode))
    }
}

/// Configurations a compound or a step before can name: every other
/// configuration (compounds cannot hold compounds).
pub fn other_configurations(ide: &Ide, except: &str) -> Vec<(String, String)> {
    ide.run_configurations()
        .iter()
        .filter(|e| e.config.id != except)
        .map(|e| (e.config.id.clone(), e.config.name.clone()))
        .collect()
}

/// The configurations that are in a service.
pub fn in_services(ide: &Ide) -> Vec<String> {
    ide.run_configurations()
        .iter()
        .filter(|e| e.config.kind == RunKind::Service)
        .map(|e| e.config.id.clone())
        .collect()
}

/// What a step before can be: configurations (not compounds) and tasks.
pub fn before_choices(ide: &Ide, except: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = ide
        .run_configurations()
        .iter()
        .filter(|e| e.config.id != except && e.config.kind != RunKind::Compound)
        .map(|e| {
            (
                e.config.id.clone(),
                format!("{} (configuration)", e.config.name),
            )
        })
        .collect();
    out.extend(
        ide.task_configs()
            .iter()
            .map(|t| (t.id.0.clone(), format!("{} (task)", t.label))),
    );
    out
}

/// Where secret values are kept, in one line, and whether the person
/// should notice it (a private file instead of the system's store, or no
/// store at all). The last problem the store reported follows.
pub fn credential_text(status: &ide_core::credentials::CredentialStatus) -> (String, bool) {
    use ide_core::credentials::CredentialBackend as B;
    let (mut text, warn) = match &status.backend {
        B::NotStarted | B::Opening => ("Opening the secret store…".to_owned(), false),
        B::Store { name } => (format!("Secret values are kept in {name}."), false),
        B::PrivateFile { path, reason } => (
            format!(
                "No secret store is available ({reason}): secret values are kept in a file only you can read, {}.",
                path.display()
            ),
            true,
        ),
        B::Unavailable { reason } => (format!("Secret values cannot be saved: {reason}."), true),
        B::Inaccessible { reason } => (
            format!(
                "The secret store is not answering ({reason}): secret values cannot be saved until it opens again. Try again later."
            ),
            true,
        ),
    };
    if status.saving > 0 {
        text.push_str(&format!(" Saving {} change(s)…", status.saving));
    }
    if let Some(p) = &status.problem {
        text.push_str(&format!(" Last problem: {p}"));
    }
    let warn = warn || status.problem.is_some();
    (text, warn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_secret_store_is_named_and_a_fallback_or_problem_stands_out() {
        use ide_core::credentials::{CredentialBackend, CredentialStatus};
        let mut s = CredentialStatus {
            backend: CredentialBackend::Store {
                name: "Secret Service".into(),
            },
            loaded: true,
            saving: 0,
            problem: None,
        };
        assert_eq!(
            credential_text(&s),
            ("Secret values are kept in Secret Service.".into(), false)
        );
        s.problem = Some("the store refused the change".into());
        assert!(credential_text(&s).1);
        s.problem = None;
        s.backend = CredentialBackend::PrivateFile {
            path: "/home/a/.config/sorite/secrets".into(),
            reason: "no Secret Service".into(),
        };
        let (text, warn) = credential_text(&s);
        assert!(warn && text.contains("no Secret Service") && text.contains("only you can read"));
        // A store that is locked or not answering refuses saving and
        // never falls back to the file.
        s.backend = CredentialBackend::Inaccessible {
            reason: "the keyring is locked".into(),
        };
        let (text, warn) = credential_text(&s);
        assert!(warn && text.contains("the keyring is locked") && text.contains("Try again"));
        assert!(!text.contains("only you can read"));
    }

    #[test]
    fn a_form_round_trips_every_field_its_type_shows() {
        let mut c = RunConfiguration::new("api", "API", RunKind::Launch);
        c.project = Some("src/Api/Api.csproj".into());
        c.target = Some("Api".into());
        c.args = vec!["--urls".into(), "http://localhost:5000".into()];
        c.cwd = Some("src/Api".into());
        c.env = vec![
            EnvEntry::text("ASPNETCORE_ENVIRONMENT", "Development"),
            EnvEntry::secret("DB_PASSWORD", "db-password"),
        ];
        c.toolchain = Some("dotnet>=8".into());
        c.console = Console::Terminal;
        c.browser = Some("http://localhost:5000".into());
        c.before = vec!["build".into()];
        c.platform.insert(
            "windows".into(),
            PlatformOverride {
                cwd: Some("src\\Api".into()),
                ..PlatformOverride::default()
            },
        );
        let draft = Draft::from_config(&c, Scope::Shared);
        // The secret's value never reaches the form.
        assert!(draft.env[1].secret && draft.env[1].value.is_empty());
        assert_eq!(draft.to_config().unwrap(), c);
        assert!(draft.new_secrets().is_empty());
        for field in [
            Field::BuildConfiguration,
            Field::Adapter,
            Field::Console,
            Field::Browser,
        ] {
            assert!(fields(&RunKind::Launch).contains(&field), "{field:?}");
        }
        // Only what a type uses is offered.
        assert!(!fields(&RunKind::Profile).contains(&Field::BuildConfiguration));
        assert!(!fields(&RunKind::Build).contains(&Field::Console));
    }

    #[test]
    fn fields_a_type_does_not_show_are_not_saved() {
        let mut d = Draft::new(RunKind::Launch, &[]);
        d.program = "main.py".into();
        d.process = "42".into();
        let c = d.to_config().unwrap();
        assert_eq!(c.program.as_deref(), Some("main.py"));
        assert_eq!(c.process, None);
        d.kind = RunKind::Attach;
        let c = d.to_config().unwrap();
        assert_eq!((c.program, c.process), (None, Some(42)));
    }

    #[test]
    fn problems_are_looked_for_only_in_output_that_sorite_reads() {
        let mut d = Draft::new(RunKind::Custom, &[]);
        d.program = "make".into();
        d.problems = Some(ProblemFormat::Colons);
        assert!(d.shows(Field::Problems));
        assert_eq!(d.to_config().unwrap().problems, d.problems);
        d.console = Console::Terminal;
        assert!(!d.shows(Field::Problems));
        assert_eq!(d.to_config().unwrap().problems, None);
        assert!(!fields(&RunKind::Launch).contains(&Field::Problems));
    }

    #[test]
    fn a_new_configurations_id_follows_its_name_until_edited() {
        let taken = vec!["web-api".to_owned()];
        let mut d = Draft::new(RunKind::Launch, &taken);
        assert_eq!(d.id, "new-launch");
        d.set_name("Web API".into(), &taken);
        assert_eq!(d.id, "web-api-2");
        d.id = "mine".into();
        d.id_edited = true;
        d.set_name("Other".into(), &taken);
        assert_eq!(d.id, "mine");
    }

    #[test]
    fn the_form_reports_its_own_and_the_cores_problems() {
        let mut d = Draft::new(RunKind::Attach, &[]);
        d.process = "abc".into();
        let issues = d.issues();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].message.contains("not a number"));
        d.process.clear();
        assert!(
            d.issues()
                .iter()
                .any(|i| i.message.contains("needs a process id"))
        );
        let mut d = Draft::new(RunKind::Launch, &[]);
        d.cwd = "../outside".into();
        let messages: Vec<String> = d.issues().into_iter().map(|i| i.message).collect();
        assert!(messages.iter().any(|m| m.contains("needs a target")));
        assert!(messages.iter().any(|m| m.contains("stay inside")));
    }

    #[test]
    fn typed_secret_values_are_stored_under_their_secret_name() {
        let mut d = Draft::new(RunKind::Custom, &[]);
        d.env = vec![
            EnvRow {
                name: "TOKEN".into(),
                value: "s3cret".into(),
                secret: true,
                secret_name: String::new(),
            },
            EnvRow {
                name: "KEY".into(),
                value: String::new(),
                secret: true,
                secret_name: "api-key".into(),
            },
        ];
        assert_eq!(d.new_secrets(), [("TOKEN".to_owned(), "s3cret".to_owned())]);
        let c = d.to_config().unwrap();
        assert_eq!(c.env[0], EnvEntry::secret("TOKEN", "TOKEN"));
        assert_eq!(c.env[1], EnvEntry::secret("KEY", "api-key"));
    }

    #[test]
    fn compound_components_parse_their_readiness() {
        let mut d = Draft::new(RunKind::Compound, &[]);
        d.components = vec![
            ComponentRow {
                configuration: "db".into(),
                ready: ReadyChoice::Output,
                ready_value: "ready to accept".into(),
                timeout: "60".into(),
                ..ComponentRow::default()
            },
            ComponentRow {
                configuration: "api".into(),
                after: vec!["db".into()],
                ready: ReadyChoice::Delay,
                ready_value: "soon".into(),
                ..ComponentRow::default()
            },
        ];
        assert!(d.to_config().unwrap_err()[0].contains("not a number"));
        d.components[1].ready_value = "500".into();
        let c = d.to_config().unwrap();
        assert_eq!(
            c.components[0].ready,
            Readiness::Output("ready to accept".into())
        );
        assert_eq!(c.components[0].timeout, Some(60));
        assert_eq!(c.components[1].ready, Readiness::Delay(500));
        assert_eq!(c.components[1].after, ["db"]);
    }

    #[test]
    fn every_type_shows_its_essentials() {
        for kind in NEW_KINDS {
            let f = fields(&kind);
            assert!(!f.is_empty(), "{kind}");
            match kind {
                RunKind::Compound => assert_eq!(f, [Field::Components]),
                RunKind::Attach => assert!(f.contains(&Field::Process)),
                RunKind::Page => assert!(f.contains(&Field::Browser)),
                RunKind::Custom => assert!(f.contains(&Field::Program)),
                RunKind::Service => assert!(f.contains(&Field::Service)),
                _ => assert!(f.contains(&Field::Project)),
            }
        }
    }
}
