//! What the open folder needs, in one summary (P4-037): for each
//! ecosystem found, its toolchain, the build tools its tasks start, its
//! language service and its debugger, with how each stands.
//!
//! Nothing here belongs to one ecosystem. Toolchains come from the
//! projects' requirement files ([`crate::project_requirements`]) or their
//! toolchain provider, build tools from the programs the projects' own
//! tasks would start, the rest from the providers and probes. The summary
//! is computed when asked for, from what was read on a worker and the
//! latest discovery; it runs, installs and downloads nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use ide_languages::dev_container::DevContainer;
use ide_languages::provider::{
    LanguageProvider, ProjectDescriptor, ProviderRole, TaskAction, TaskDescriptor, ToolchainStatus,
};
use ide_toolchains::probe::ToolProbe;
use ide_toolchains::requirements::{Constraint, Outcome, Resolution};
use ide_toolchains::{Snapshot, ToolKind};

use super::ProjectsState;
use super::project_requirements::{RequirementsView, side_by_side};
use crate::notifications::{
    NotificationAction, NotificationLevel, NotificationSource, NotificationSpec,
};

/// Tasks looked at in one project for the programs they start.
const MAX_TASKS: usize = 64;
/// Projects named with one need; the count is always complete.
pub const MAX_NAMED_PROJECTS: usize = 8;
/// Tools the notice names.
const MAX_NOTICE_TOOLS: usize = 3;

/// What a tool is needed for, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Purpose {
    /// Compiles or runs the code.
    Toolchain,
    /// Builds, tests or restores packages.
    Build,
    /// Would run files that belong to no build.
    LooseFiles,
    /// Completion, errors and navigation.
    LanguageService,
    Debugger,
}

impl Purpose {
    pub fn label(self) -> &'static str {
        match self {
            Self::Toolchain => "toolchain",
            Self::Build => "build",
            Self::LooseFiles => "single files",
            Self::LanguageService => "language service",
            Self::Debugger => "debugger",
        }
    }

    /// Without it the project cannot be built or run.
    pub fn needed(self) -> bool {
        matches!(self, Self::Toolchain | Self::Build)
    }
}

/// How a need stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NeedState {
    Missing,
    /// Found, but it does not fit or lacks a part.
    Problem,
    /// Several fit equally well.
    Ambiguous,
    /// The files compute the version, and nothing of them is run.
    Undecided,
    Ready,
}

/// How a requirement stands, and the sentence shown for it: the same
/// wherever it appears.
pub fn requirement_state(r: &Resolution) -> (NeedState, String) {
    let tool = &r.requirement.tool;
    let wanted = r.requirement.constraint.describe();
    let said = |text: String| text.trim().to_owned();
    if let Constraint::Unresolved(why) = &r.requirement.constraint {
        let text = format!("Which {tool} is needed is not known: {why}.");
        return (NeedState::Undecided, text);
    }
    match &r.outcome {
        Outcome::None => (
            NeedState::Missing,
            said(format!("{tool} {wanted} was not found. {}", r.explanation)),
        ),
        Outcome::Ambiguous(_) => (
            NeedState::Ambiguous,
            said(format!(
                "Several {tool} installations fit {wanted}; choose one. {}",
                r.explanation
            )),
        ),
        Outcome::Chosen(_) if !r.problems.is_empty() => (NeedState::Problem, r.problems.join("\n")),
        Outcome::Chosen(_) => (NeedState::Ready, r.explanation.clone()),
    }
}

/// One tool some of the projects need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupNeed {
    pub purpose: Purpose,
    /// The toolchain service's id of the tool, or the program's name when
    /// the service does not know it.
    pub tool: String,
    /// The versions that fit, in words; empty when the files name none.
    pub wanted: String,
    pub state: NeedState,
    pub text: String,
    /// The projects that need it: the first [`MAX_NAMED_PROJECTS`], and
    /// how many there are.
    pub projects: Vec<PathBuf>,
    pub count: usize,
}

/// One ecosystem of the folder, by its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupLanguage {
    pub language: String,
    pub name: String,
    pub projects: usize,
    pub needs: Vec<SetupNeed>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceSetup {
    /// Files are being read or discovery has not finished: what is listed
    /// can still change.
    pub reading: bool,
    pub languages: Vec<SetupLanguage>,
    /// What the projects' files say that Sorite does not support or could
    /// not read, each with its project.
    pub notes: Vec<(PathBuf, String)>,
    /// Development containers the folder defines, read and not started
    /// (P4-038).
    pub containers: Vec<DevContainer>,
}

impl WorkspaceSetup {
    /// Every need with its language's name.
    pub fn needs(&self) -> impl Iterator<Item = (&str, &SetupNeed)> {
        self.languages
            .iter()
            .flat_map(|l| l.needs.iter().map(move |n| (l.name.as_str(), n)))
    }

    /// The tools without which something cannot be built or run.
    pub fn missing(&self) -> Vec<String> {
        let gone = self
            .needs()
            .filter(|(_, n)| n.purpose.needed() && n.state == NeedState::Missing);
        let mut names: Vec<String> = Vec::new();
        for (_, n) in gone {
            let name = format!("{} {}", n.tool, n.wanted).trim().to_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }
}

/// A program a project's tasks start.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TaskProgram {
    /// Without folder and suffix: `mvn`, `mvnw`.
    name: String,
    /// It comes with the project (a Maven or Gradle wrapper).
    own: bool,
}

/// What the worker learnt from a project's tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProjectTasks {
    programs: Vec<TaskProgram>,
    /// [`LanguageProvider::build_limits`].
    limits: Vec<String>,
    /// The folder has a file that makes it a project; without one these
    /// are loose files (a script beside a page), which ask for nothing.
    declared: bool,
}

impl ProjectTasks {
    pub(crate) fn read(
        provider: &dyn LanguageProvider,
        projects: Option<&dyn LanguageProvider>,
        project: &ProjectDescriptor,
        tasks: &[TaskDescriptor],
    ) -> Self {
        let programs = task_programs(provider, project, tasks);
        let manifests = projects.map_or(&[][..], |p| p.manifest_files());
        let declares = |name: &str| manifests.iter().any(|m| m.matches(name));
        let named = std::fs::read_dir(&project.root)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_str().is_some_and(declares));
        Self {
            declared: named || !programs.is_empty(),
            programs,
            limits: provider.build_limits(project),
        }
    }
}

/// The programs `tasks` would start to build, check, restore or test. On
/// a worker: resolving reads the project's files and runs nothing.
fn task_programs(
    provider: &dyn LanguageProvider,
    project: &ProjectDescriptor,
    tasks: &[TaskDescriptor],
) -> Vec<TaskProgram> {
    let mut out = BTreeSet::new();
    for task in tasks
        .iter()
        .filter(|t| t.action != TaskAction::Run)
        .take(MAX_TASKS)
    {
        let Ok(plan) = provider.resolve_task(project, task) else {
            continue;
        };
        let program = plan.invocation.program;
        let Some(name) = program.file_stem().map(|n| n.to_string_lossy()) else {
            continue;
        };
        out.insert(TaskProgram {
            name: name.into_owned(),
            own: program.is_relative() && program.components().count() > 1
                || program.starts_with(&project.root),
        });
    }
    out.into_iter().collect()
}

/// The probe of the tool a program of this name is.
fn probe_of(program: &str) -> Option<&'static ToolProbe> {
    let tools = super::tool_discovery::all_probes()
        .iter()
        .flat_map(|p| p.set.tools.iter());
    let mut fits = tools.filter(|t| {
        t.executables.iter().any(|e| {
            e == program
                || t.versioned_names
                    && program
                        .strip_prefix(e.as_str())
                        .and_then(|rest| rest.strip_prefix('-'))
                        .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()))
        })
    });
    fits.next()
}

fn runs_code(kind: ToolKind) -> bool {
    matches!(kind, ToolKind::Compiler | ToolKind::Runtime | ToolKind::Sdk)
}

/// The best usable installation of `tool`, as a sentence.
fn found(snapshot: &Snapshot, tool: &str) -> Option<String> {
    let usable = snapshot
        .installations
        .iter()
        .find(|i| i.tool == tool && i.health.usable())?;
    Some(match usable.version.as_deref() {
        Some(version) => format!("{version}, {}.", usable.origin.describe()),
        None => format!("Found: {}.", usable.origin.describe()),
    })
}

/// Needs of one language, equal ones of several projects as one.
#[derive(Default)]
struct Needs(BTreeMap<(Purpose, String, String, NeedState), SetupNeed>);

impl Needs {
    fn add(
        &mut self,
        purpose: Purpose,
        tool: &str,
        wanted: String,
        (state, text): (NeedState, String),
        project: &Path,
    ) {
        let key = (purpose, tool.to_owned(), wanted.clone(), state);
        let need = self.0.entry(key).or_insert_with(|| SetupNeed {
            purpose,
            tool: tool.to_owned(),
            wanted,
            state,
            text,
            projects: Vec::new(),
            count: 0,
        });
        if need.projects.iter().any(|p| p == project) {
            return;
        }
        need.count += 1;
        if need.projects.len() < MAX_NAMED_PROJECTS {
            need.projects.push(project.to_path_buf());
        }
    }
}

impl crate::Ide {
    /// What the open folder needs. The first call starts reading the
    /// projects' files, as [`Self::project_toolchains`] does.
    pub fn workspace_setup(&mut self) -> WorkspaceSetup {
        let view = self.project_toolchains();
        self.setup_of(&view)
    }

    fn setup_of(&self, view: &RequirementsView) -> WorkspaceSetup {
        let unread = || WorkspaceSetup {
            reading: view.reading,
            containers: self.setup_containers().to_vec(),
            ..WorkspaceSetup::default()
        };
        let ProjectsState::Ready(report) = &self.projects else {
            return unread();
        };
        let snapshot = match self.toolchains() {
            Some(snapshot) => snapshot,
            // The tools are still being looked for: asking for each project's
            // now would look for them once a project, on this thread.
            None if view.reading => return unread(),
            None => Arc::default(),
        };
        let mut setup = WorkspaceSetup {
            reading: view.reading,
            containers: self.setup_containers().to_vec(),
            ..WorkspaceSetup::default()
        };
        let mut languages: BTreeMap<String, (usize, Needs)> = BTreeMap::new();
        for read in &view.projects {
            let Some(project) = report.projects.iter().find(|p| p.id == read.project) else {
                continue;
            };
            let (count, needs) = languages.entry(read.language.clone()).or_default();
            *count += 1;
            // The first requirement of a tool decides; the others were
            // checked against it.
            let mut decided = BTreeSet::new();
            for r in &read.resolutions {
                let tool = &r.requirement.tool;
                let wanted = r.requirement.constraint.describe();
                let which = side_by_side(tool).then(|| wanted.clone());
                if decided.insert((tool.clone(), which)) {
                    let purpose = match probe_of(tool) {
                        Some(p) if !runs_code(p.kind) => Purpose::Build,
                        _ => Purpose::Toolchain,
                    };
                    needs.add(purpose, tool, wanted, requirement_state(r), &project.root);
                }
            }
            for (file, problem) in &read.file_problems {
                setup.notes.push((file.clone(), problem.clone()));
            }
            let tasks = self.setup_tasks(&project.id);
            let limits = tasks.into_iter().flat_map(|t| &t.limits);
            for limit in limits {
                setup.notes.push((project.root.clone(), limit.clone()));
            }
            let programs = tasks.map_or(&[][..], |t| t.programs.as_slice());
            if decided.is_empty() {
                let declared = tasks.is_none_or(|t| t.declared);
                let tool = self.setup_toolchain(project, &snapshot, needs, declared);
                // Its tasks start the same tool (Cargo): one line.
                decided.extend(tool.map(|t| (t, None)));
            }
            for program in programs {
                if program.own {
                    let ready = (NeedState::Ready, "Comes with the project.".to_owned());
                    let tool = &program.name;
                    needs.add(Purpose::Build, tool, String::new(), ready, &project.root);
                    continue;
                }
                let probe = probe_of(&program.name);
                // The toolchain itself is listed already.
                if probe.is_some_and(|p| runs_code(p.kind)) {
                    continue;
                }
                let tool = probe.map_or(program.name.as_str(), |p| p.id.as_str());
                if decided.iter().any(|(t, _)| t == tool) {
                    continue;
                }
                let state = match found(&snapshot, tool) {
                    Some(text) => (NeedState::Ready, text),
                    None if probe.is_none() => {
                        let text = "Sorite does not look for this tool; its tasks need it.";
                        (NeedState::Problem, text.to_owned())
                    }
                    None => (
                        NeedState::Missing,
                        format!("{tool} was not found. The project's tasks start it."),
                    ),
                };
                needs.add(Purpose::Build, tool, String::new(), state, &project.root);
            }
        }
        for (language, (count, mut needs)) in languages {
            let roots: Vec<&ProjectDescriptor> = report
                .projects
                .iter()
                .filter(|p| p.language.as_str() == language)
                .collect();
            if let Some(project) = roots.first() {
                self.setup_services(project, &snapshot, &mut needs, &roots);
            }
            let id = ide_languages::LanguageId::new(&language);
            let name = self
                .languages
                .get(&id)
                .map_or_else(|| language.clone(), |l| l.name.clone());
            setup.languages.push(SetupLanguage {
                language,
                name,
                projects: count,
                needs: needs.0.into_values().collect(),
            });
        }
        setup
    }

    /// The toolchain of a project whose files name none; returns its id.
    fn setup_toolchain(
        &self,
        project: &ProjectDescriptor,
        snapshot: &Snapshot,
        needs: &mut Needs,
        needed: bool,
    ) -> Option<String> {
        let (tool, state) = match self.toolchain_status(&project.id) {
            Some(Ok(ToolchainStatus::Found { name, version, .. })) => {
                let text = match version {
                    Some(version) => format!("{}.", version.trim_end_matches('.')),
                    None => found(snapshot, &name).unwrap_or_else(|| "Found.".into()),
                };
                (name, (NeedState::Ready, text))
            }
            Some(Ok(ToolchainStatus::Missing { name, guidance })) => {
                (name, (NeedState::Missing, guidance))
            }
            _ => return None,
        };
        let purpose = match needed {
            true => Purpose::Toolchain,
            false => Purpose::LooseFiles,
        };
        needs.add(purpose, &tool, String::new(), state, &project.root);
        Some(tool)
    }

    /// The language service and debugger of a language: one line each,
    /// whatever the number of projects.
    fn setup_services(
        &self,
        project: &ProjectDescriptor,
        snapshot: &Snapshot,
        needs: &mut Needs,
        all: &[&ProjectDescriptor],
    ) {
        let mut add = |purpose, tool: &str, state: (NeedState, String)| {
            for p in all {
                needs.add(purpose, tool, String::new(), state.clone(), &p.root);
            }
        };
        let language = self.languages.get(&project.language);
        if let Some(server) = language.and_then(|l| l.server.as_ref()) {
            let program = server.command.file_stem().map(|n| n.to_string_lossy());
            let probe = program.as_deref().and_then(probe_of);
            let tool = probe.map_or(server.id.as_str(), |p| p.id.as_str());
            let state = match (found(snapshot, tool), self.server_runtime_gap(server)) {
                (None, _) if probe.is_some() => (
                    NeedState::Missing,
                    format!("{tool} was not found: no completion, errors or navigation."),
                ),
                (_, Some(gap)) => (NeedState::Problem, gap),
                (text, None) => (NeedState::Ready, text.unwrap_or_default()),
            };
            add(Purpose::LanguageService, tool, state);
        }
        // A provider that works with several names them; otherwise the
        // ecosystem's own adapter.
        let provider = self.language_provider(&project.language, ProviderRole::Debug);
        let named = provider.as_ref().map_or(&[][..], |p| p.debug_adapters());
        let probed = ide_toolchains::discover::ecosystems_for(
            super::tool_discovery::all_probes(),
            &[project.language.as_str()],
        )
        .into_iter()
        .flat_map(|p| p.set.tools.iter())
        .find(|t| t.kind == ToolKind::DebugAdapter)
        .map(|t| t.id.as_str());
        let adapters: Vec<&str> = match named {
            [] => probed.into_iter().collect(),
            several => several.to_vec(),
        };
        if provider.is_none() || adapters.is_empty() {
            return;
        }
        let ready = adapters
            .iter()
            .find_map(|a| found(snapshot, a).map(|text| (*a, text)));
        match ready {
            Some((adapter, text)) => add(Purpose::Debugger, adapter, (NeedState::Ready, text)),
            None => {
                let text = format!("{} was not found: no debugging.", adapters.join(" or "));
                add(Purpose::Debugger, adapters[0], (NeedState::Missing, text));
            }
        }
    }

    /// Say once what the folder cannot be built or run without. Called
    /// when the projects' files were read or discovery ended.
    pub(crate) fn setup_announce(&mut self) {
        if self.setup_announced(self.roots_generation) || self.roots.is_empty() {
            return;
        }
        // Only what was read: no tool is asked for its version for this.
        let setup = self.setup_of(&self.requirements_view());
        if setup.reading || setup.languages.is_empty() {
            return;
        }
        self.set_setup_announced(self.roots_generation);
        let missing = setup.missing();
        if missing.is_empty() {
            return;
        }
        let more = match missing.len().saturating_sub(MAX_NOTICE_TOOLS) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let named = missing[..missing.len().min(MAX_NOTICE_TOOLS)].join(", ");
        let mut spec = NotificationSpec::new(
            NotificationLevel::Warning,
            NotificationSource::Subsystem("toolchains"),
            "Tools are missing",
            format!("This folder needs tools that were not found: {named}{more}."),
        );
        spec.key = Some("workspace-setup".into());
        spec.actions = vec![NotificationAction {
            title: "Show What It Needs".into(),
            command: "view.toolchains".into(),
        }];
        self.notify(spec);
    }
}
