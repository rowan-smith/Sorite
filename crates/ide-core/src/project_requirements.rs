//! What each project needs from the toolchain service, and what it gets
//! (Phase 3 task 013B).
//!
//! Requirement files are read on a worker the first time someone asks
//! (the toolchain view, a provider in 013D) and again when the watcher
//! reports a change to one of them; nothing is read while the feature is
//! unused. Resolution is the pure [`ide_toolchains::requirements::resolve`]
//! over the latest discovery snapshot and the user's saved choice, done
//! when asked: it runs nothing. The first requirement of a tool decides
//! (dedicated version files before shared ones, before manifest ranges);
//! the others are checked against that choice and disagreements become
//! problems.
//!
//! Where a tool's probe names how its host reports the version it would
//! use in a folder (`dotnet --version` follows nested `global.json`,
//! `DOTNET_ROOT` and roll-forward), that answer is the authority: it is
//! read on a worker for each distinct folder context, in folders that may
//! run programs, cached until the host or a watched file changes, and
//! replaces or confirms the static choice.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use ide_languages::provider::ProviderRole;
use ide_languages::provider::requirements::{
    ProjectRequirements, is_requirement_file, read_project_with,
};
use ide_toolchains::requirements::{Requirement, Resolution, resolve, service_environment};
use ide_toolchains::{Installation, Snapshot};

use super::project_setup::ProjectTasks;
use super::{Ide, IdeEvent, ProjectsState};
use ide_languages::dev_container::{self, DevContainer};

/// Projects whose files are read in one run.
pub const MAX_PROJECTS: usize = 256;

/// One project's requirements, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectToolchains {
    pub project: String,
    pub language: String,
    pub root: PathBuf,
    /// The deciding requirement of each tool first, then the others that
    /// were checked against it.
    pub resolutions: Vec<Resolution>,
    /// Files that could not be read or were refused.
    pub file_problems: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequirementsView {
    /// Files are being read, or discovery has not finished.
    pub reading: bool,
    pub projects: Vec<ProjectToolchains>,
}

enum Message {
    Done {
        generation: u64,
        read: Vec<(String, ProjectRequirements, ProjectTasks)>,
        containers: Vec<DevContainer>,
    },
    Effective(Vec<(EffectiveKey, Effective)>),
}

/// What decides a host's answer in a folder: the host (path and file
/// stamp), the tool, and the watched files from the folder up to the
/// file-system root (path and stamp).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct EffectiveKey {
    host: PathBuf,
    host_stamp: Option<(u64, std::time::SystemTime)>,
    tool: String,
    files: Vec<(PathBuf, Option<(u64, std::time::SystemTime)>)>,
}

/// The host's answer in one folder context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    pub host: PathBuf,
    /// Where it was asked (the first project folder with this context).
    pub folder: PathBuf,
    /// The version printed, or why the host failed (redacted, bounded).
    pub result: Result<String, String>,
}

/// Distinct folder contexts checked in one run; the rest wait.
const MAX_EFFECTIVE_CHECKS: usize = 32;
/// A host's version answer takes at most this long.
const EFFECTIVE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);
/// Answers kept.
const MAX_EFFECTIVE: usize = 256;

pub(crate) struct RequirementState {
    read: HashMap<String, Arc<ProjectRequirements>>,
    /// What each project's tasks need (P4-037).
    tasks: HashMap<String, ProjectTasks>,
    /// The development containers the folders define (P4-038).
    containers: Vec<DevContainer>,
    /// The set of open folders whose missing tools were said.
    announced: Option<u64>,
    wanted: bool,
    running: bool,
    again: bool,
    generation: u64,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    effective: HashMap<EffectiveKey, Effective>,
    effective_running: bool,
    supervisor: ide_process::Supervisor,
}

impl Default for RequirementState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            read: HashMap::new(),
            tasks: HashMap::new(),
            containers: Vec::new(),
            announced: None,
            wanted: false,
            running: false,
            again: false,
            generation: 0,
            tx,
            rx,
            effective: HashMap::new(),
            effective_running: false,
            supervisor: ide_process::Supervisor::new(),
        }
    }
}

/// The folders of a project's members, where its `packages` name one below
/// `boundary`: a folder, or a file in it.
fn member_folders(root: &Path, boundary: &Path, packages: &[String]) -> Vec<PathBuf> {
    let mut members: Vec<PathBuf> = Vec::new();
    for package in packages {
        let at = root.join(package);
        let folder = match at.is_file() {
            true => at.parent().map(Path::to_path_buf),
            false => at.is_dir().then_some(at),
        };
        // `..` resolved in the text: `/ws/../other` is not below `/ws`.
        if let Some(folder) = folder.map(|f| ide_toolchains::discover::normalize(&f))
            && folder.starts_with(boundary)
            && folder != root
            && !members.contains(&folder)
        {
            members.push(folder);
        }
    }
    members
}

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn requirement_supervisor(&self) -> ide_process::Supervisor {
        self.requirements.supervisor.clone()
    }

    /// Every project's requirements and what they resolve to. The first
    /// call starts reading the files (and discovery for the projects'
    /// ecosystems); `IdeEvent::Changed` follows when they arrive.
    pub fn project_toolchains(&mut self) -> RequirementsView {
        if !self.requirements.wanted {
            self.requirements.wanted = true;
            self.requirements_reread();
        }
        // Projects are found again after a manifest changes; this view is
        // one of the consumers that asks (a busy worker pool asks later).
        if matches!(self.projects, ProjectsState::NotRequested) {
            let _ = self.request_projects();
        }
        self.effective_start();
        self.requirements_view()
    }

    /// The requirements as they were read last; starts nothing.
    pub(crate) fn requirements_view(&self) -> RequirementsView {
        let snapshot = self.toolchains();
        let mut projects = Vec::new();
        if let ProjectsState::Ready(report) = &self.projects {
            for p in report.projects.iter().take(MAX_PROJECTS) {
                let Some(read) = self.requirements.read.get(&p.id) else {
                    continue;
                };
                let workspace = self.owner_root(&p.root).map(|w| w.root().to_path_buf());
                let local = super::roots::local_project_id(&p.id).to_owned();
                let selection = |tool: &str| {
                    workspace.as_ref().and_then(|w| {
                        self.tool_selections
                            .get(&(w.clone(), local.clone(), tool.to_owned()))
                            .cloned()
                    })
                };
                let mut resolutions =
                    resolve_project(&read.requirements, snapshot.as_deref(), &selection);
                let may_run = self
                    .authorize_in(crate::trust::Permission::WorkspaceExecution, &p.root)
                    .is_ok();
                for r in resolutions.iter_mut() {
                    self.apply_effective(r, &p.root, may_run, snapshot.as_deref());
                    judge_components(r);
                }
                self.explain_toolchain(p, &mut resolutions);
                projects.push(ProjectToolchains {
                    project: p.id.clone(),
                    language: p.language.as_str().to_owned(),
                    root: p.root.clone(),
                    resolutions,
                    file_problems: read.problems.clone(),
                });
            }
        }
        RequirementsView {
            reading: self.requirements.running
                || self.requirements.effective_running
                || matches!(self.projects, ProjectsState::Discovering)
                || self.toolchains_discovering()
                || (snapshot.is_none() && !self.toolchains_active().is_empty()),
            projects,
        }
    }

    /// Say what the project really runs with where that is not the
    /// installation a requirement resolved to: an environment is no
    /// installation discovery lists.
    fn explain_toolchain(
        &self,
        project: &ide_languages::provider::ProjectDescriptor,
        resolutions: &mut [Resolution],
    ) {
        let Some(tool) = self.selection_tool_of(project) else {
            return;
        };
        let Some(used) = self.effective_toolchain(project) else {
            return;
        };
        for r in resolutions
            .iter_mut()
            .filter(|r| r.requirement.tool == tool)
        {
            if r.chosen().is_some_and(|c| c.executable == used) {
                continue;
            }
            let why = match project.toolchain {
                Some(_) => "which you chose",
                None => "its own environment",
            };
            r.explanation.push_str(&format!(
                " The project runs with {}, {why}.",
                used.display()
            ));
        }
    }

    /// The development containers of the open folders, as read last.
    pub(crate) fn setup_containers(&self) -> &[DevContainer] {
        &self.requirements.containers
    }

    /// The folders of those definitions, for the watcher (one stat a
    /// root; none before the requirements are wanted).
    pub(crate) fn setup_container_folders(&self) -> Vec<PathBuf> {
        if !self.requirements.wanted {
            return Vec::new();
        }
        (self.roots.iter())
            .flat_map(|r| dev_container::watched(r.root(), &self.requirements.containers))
            .collect()
    }

    /// What `project`'s tasks need, once it was read.
    pub(crate) fn setup_tasks(&self, project: &str) -> Option<&ProjectTasks> {
        self.requirements.tasks.get(project)
    }

    pub(crate) fn setup_announced(&self, folders: u64) -> bool {
        self.requirements.announced == Some(folders)
    }

    pub(crate) fn set_setup_announced(&mut self, folders: u64) {
        self.requirements.announced = Some(folders);
    }

    /// Projects were found: their files are read now, so what the folder
    /// lacks can be said without anyone opening a page.
    pub(crate) fn requirements_projects_found(&mut self) {
        self.requirements.wanted = true;
        self.requirements_reread();
    }

    /// The requirements read for `project`, if they have been read.
    pub(crate) fn requirements_read(&self, project: &str) -> Option<&ProjectRequirements> {
        self.requirements.read.get(project).map(|r| r.as_ref())
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn project_requirements_read_for_test(&self, project: &str) -> bool {
        self.requirements_read(project).is_some()
    }

    /// The executable the user chose for `tool` in `project`, if any.
    pub(crate) fn tool_selection(
        &self,
        project: &ide_languages::provider::ProjectDescriptor,
        tool: &str,
    ) -> Option<PathBuf> {
        let workspace = self.owner_root(&project.root)?.root().to_path_buf();
        let local = super::roots::local_project_id(&project.id).to_owned();
        self.tool_selections
            .get(&(workspace, local, tool.to_owned()))
            .cloned()
    }

    /// Resolve an IDE-side service's own requirement (a language server
    /// that needs a runtime). Independent of every project's choice.
    pub fn resolve_service(&self, requirement: &Requirement) -> Resolution {
        let empty = Snapshot::default();
        let snapshot = self.toolchains();
        resolve(requirement, snapshot.as_deref().unwrap_or(&empty), None)
    }

    /// The environment for the service process that `resolution` serves:
    /// only that process gets it, never a project task.
    pub fn service_environment(&self, resolution: &Resolution) -> Option<Vec<(String, String)>> {
        let chosen = resolution.chosen()?;
        let variables = super::tool_discovery::all_probes()
            .iter()
            .find(|p| p.ecosystem() == chosen.ecosystem)
            .and_then(|p| p.service_variables(&chosen.tool))
            .unwrap_or_default();
        Some(service_environment(chosen, &variables))
    }

    /// Choose (or with `None`, forget) the installation of `tool` for
    /// `project`. Only an installation discovery listed can be chosen; the
    /// choice is saved in the user's configuration, never the workspace.
    pub fn select_project_tool(
        &mut self,
        project: &str,
        tool: &str,
        executable: Option<&Path>,
    ) -> Result<(), String> {
        let descriptor = match &self.projects {
            ProjectsState::Ready(report) => {
                report.projects.iter().find(|p| p.id == project).cloned()
            }
            _ => None,
        }
        .ok_or_else(|| format!("unknown project `{project}`"))?;
        let root = descriptor.root.clone();
        let workspace = self
            .owner_root(&root)
            .ok_or("the project is outside the open folders")?
            .root()
            .to_path_buf();
        let key = (
            workspace,
            super::roots::local_project_id(project).to_owned(),
            tool.to_owned(),
        );
        match executable {
            Some(exe) => {
                let snapshot = self
                    .toolchains()
                    .ok_or("toolchains have not been discovered yet")?;
                let listed: Option<&Installation> =
                    snapshot.of(tool).iter().find(|i| i.executable == exe);
                if listed.is_none() {
                    return Err(format!("{} is not a discovered {tool}", exe.display()));
                }
                // The language's own choice (its interpreter, JDK or Node):
                // one choice, validated by its provider and used everywhere.
                if self.selection_tool_of(&descriptor) == Some(tool) {
                    return self.select_toolchain(project, Some(exe));
                }
                self.tool_selections.insert(key, exe.to_path_buf());
                while self.tool_selections.len() > super::toolchains::MAX_SELECTIONS {
                    let first = self
                        .tool_selections
                        .keys()
                        .next()
                        .cloned()
                        .expect("not empty");
                    self.tool_selections.remove(&first);
                }
            }
            None if self.selection_tool_of(&descriptor) == Some(tool) => {
                return self.select_toolchain(project, None);
            }
            None => {
                self.tool_selections.remove(&key);
            }
        }
        if let Err(err) = super::toolchains::save(
            &self.paths.toolchain_selections(),
            &self.selections,
            &self.tool_selections,
            &self.saved_overrides,
        ) {
            self.notices.push(super::Notice::Warning(format!(
                "The toolchain choice applies now but could not be saved: {err}"
            )));
        }
        self.toolchain_choice_changed(&descriptor);
        Ok(())
    }

    /// Read every project's files again on a worker (a run in flight
    /// finishes first, then one more run).
    pub(crate) fn requirements_reread(&mut self) {
        if !self.requirements.wanted {
            return;
        }
        if self.requirements.running {
            self.requirements.again = true;
            return;
        }
        let ProjectsState::Ready(report) = &self.projects else {
            return;
        };
        let probes = super::tool_discovery::all_probes();
        let mut tasks_of: HashMap<&str, Vec<_>> = HashMap::new();
        for t in &report.tasks {
            tasks_of.entry(t.project.as_str()).or_default().push(t);
        }
        let jobs: Vec<_> = report
            .projects
            .iter()
            .take(MAX_PROJECTS)
            .filter_map(|p| {
                let boundary = self.owner_root(&p.root)?.root().to_path_buf();
                let ecosystems: Vec<String> =
                    ide_toolchains::discover::ecosystems_for(probes, &[p.language.as_str()])
                        .iter()
                        .map(|e| e.ecosystem().to_owned())
                        .collect();
                // A choice of toolchain changes no program's name.
                let provider = self.language_provider(&p.language, ProviderRole::Tasks);
                let projects = self.language_provider(&p.language, ProviderRole::Project);
                let tasks = provider.map(|provider| {
                    let own = tasks_of.get(p.id.as_str()).into_iter().flatten();
                    (
                        provider,
                        projects,
                        p.clone(),
                        own.map(|t| (*t).clone()).collect::<Vec<_>>(),
                    )
                });
                // What its targets call their packages, each once: the
                // worker looks which of them are folders.
                let mut seen = HashSet::new();
                let packages: Vec<String> = (p.targets.iter())
                    .filter_map(|t| t.package.as_deref())
                    .filter(|package| seen.insert(*package))
                    .map(str::to_owned)
                    .collect();
                Some((
                    p.id.clone(),
                    p.root.clone(),
                    boundary,
                    ecosystems,
                    packages,
                    tasks,
                ))
            })
            .collect();
        let languages: Vec<String> = report
            .projects
            .iter()
            .map(|p| p.language.as_str().to_owned())
            .collect();
        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
        // Resolution needs the installed side too.
        self.toolchains_activate_languages(&languages);
        self.requirements.generation += 1;
        self.requirements.running = true;
        let generation = self.requirements.generation;
        let tx = self.requirements.tx.clone();
        let waker = Arc::clone(&self.waker);
        let folders: Vec<PathBuf> = (self.roots.iter())
            .map(|r| r.root().to_path_buf())
            .collect();
        let spawned = std::thread::Builder::new()
            .name("project-requirements".into())
            .spawn(move || {
                let read = jobs
                    .into_iter()
                    .map(|(id, root, boundary, ecosystems, packages, tasks)| {
                        let members = member_folders(&root, &boundary, &packages);
                        let e: Vec<&str> = ecosystems.iter().map(String::as_str).collect();
                        let tasks = tasks.map(|(provider, projects, project, tasks)| {
                            ProjectTasks::read(
                                provider.as_ref(),
                                projects.as_deref(),
                                &project,
                                &tasks,
                            )
                        });
                        (
                            id,
                            read_project_with(&root, &boundary, &e, &members),
                            tasks.unwrap_or_default(),
                        )
                    })
                    .collect();
                let containers = folders
                    .iter()
                    .flat_map(|f| dev_container::find(f))
                    .collect();
                let _ = tx.send(Message::Done {
                    generation,
                    read,
                    containers,
                });
                waker();
            });
        if let Err(e) = spawned {
            log::warn!("could not read project requirements: {e}");
            self.requirements.running = false;
        }
    }

    /// Take finished reads (owner thread, bounded bookkeeping).
    pub(crate) fn requirements_tick(&mut self, events: &mut Vec<IdeEvent>) {
        let mut changed = false;
        while let Ok(message) = self.requirements.rx.try_recv() {
            match message {
                Message::Done {
                    generation,
                    read,
                    containers,
                } => {
                    self.requirements.running = false;
                    if generation != self.requirements.generation {
                        continue;
                    }
                    self.requirements.containers = containers;
                    self.requirements.read.clear();
                    self.requirements.tasks.clear();
                    for (id, r, tasks) in read {
                        self.requirements.tasks.insert(id.clone(), tasks);
                        self.requirements.read.insert(id, Arc::new(r));
                    }
                    changed = true;
                }
                Message::Effective(answers) => {
                    self.requirements.effective_running = false;
                    if self.requirements.effective.len() + answers.len() > MAX_EFFECTIVE {
                        self.requirements.effective.clear();
                    }
                    self.requirements.effective.extend(answers);
                    changed = true;
                }
            }
        }
        if changed {
            self.toolchains_bump();
            events.push(IdeEvent::Changed);
        }
        if !self.requirements.running && std::mem::take(&mut self.requirements.again) {
            self.requirements_reread();
        } else if changed {
            self.setup_announce();
        }
    }

    /// From the watcher: read again when a requirement file changed.
    pub(crate) fn requirements_paths_changed(&mut self, paths: &[PathBuf]) {
        if !self.requirements.wanted {
            return;
        }
        let relevant = |p: &PathBuf| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_requirement_file)
                || dev_container::concerns(p)
        };
        if paths.iter().any(relevant) {
            self.requirements_reread();
        }
    }
}

/// The probe's version arguments for `tool`, if its host can say which
/// version it would use in a folder.
fn effective_args(tool: &str) -> Option<(&'static [String], &'static [String])> {
    super::tool_discovery::all_probes().iter().find_map(|p| {
        p.set
            .tools
            .iter()
            .find(|t| t.id == tool && !t.effective_version.is_empty())
            .map(|t| (t.effective_version.as_slice(), p.set.watch.as_slice()))
    })
}

fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The context of `folder` for `host` and `tool`: the watched files
/// (`global.json`) from the folder up to the root, as the host searches.
fn effective_key(host: &Path, tool: &str, watch: &[String], folder: &Path) -> EffectiveKey {
    let mut files = Vec::new();
    for dir in folder.ancestors().take(64) {
        for name in watch {
            let file = dir.join(name);
            if let Some(s) = stamp(&file) {
                files.push((file, Some(s)));
            }
        }
    }
    let host = std::fs::canonicalize(host).unwrap_or_else(|_| host.to_path_buf());
    EffectiveKey {
        host_stamp: stamp(&host),
        host,
        tool: tool.to_owned(),
        files,
    }
}

/// The host's answer: stdout's version, or the host's own reason.
fn ask_host(
    supervisor: &ide_process::Supervisor,
    host: &Path,
    args: &[String],
    folder: &Path,
    path: Option<std::ffi::OsString>,
) -> Result<String, String> {
    let mut spec = ide_process::ProcessSpec::new(
        host,
        folder,
        ide_process::Owner {
            workspace: folder.to_path_buf(),
            provider: "toolchains.effective".into(),
            operation: 0,
        },
    )
    .args(args);
    // As a task runs it: the inherited environment without secrets, so
    // `DOTNET_ROOT` and friends apply as they do in a terminal.
    spec.env_policy = ide_process::EnvPolicy::InheritWithoutSecrets;
    if let Some(path) = path {
        spec.env.push(("PATH".into(), path));
    }
    for (k, v) in [
        ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
        ("DOTNET_NOLOGO", "1"),
        ("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1"),
        ("DOTNET_CLI_UI_LANGUAGE", "en"),
    ] {
        spec.env.push((k.into(), v.into()));
    }
    spec.stdout = ide_process::OutputMode::Capture { limit: 64 * 1024 };
    spec.stderr_lines = 24;
    spec.deadline = Some(EFFECTIVE_DEADLINE);
    let handle = supervisor
        .spawn(spec, None)
        .map_err(|e| format!("could not run {}: {e}", host.display()))?;
    let report = handle
        .wait_timeout(EFFECTIVE_DEADLINE + std::time::Duration::from_secs(2))
        .ok_or_else(|| format!("{} did not answer in time", host.display()))?;
    let stdout = String::from_utf8_lossy(&report.stdout);
    let first = stdout.lines().map(str::trim).find(|l| !l.is_empty());
    if report.success
        && let Some(version) = first
        && version.chars().next().is_some_and(|c| c.is_ascii_digit())
        && version.len() <= 64
    {
        return Ok(version.to_owned());
    }
    // The host explains a missing SDK on stdout and stderr ("A compatible
    // .NET SDK was not found", the requested version, the global.json).
    // stderr first: it carries the reason; stdout lists what is there.
    let mut lines: Vec<String> = report
        .stderr_tail
        .iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    lines.extend(
        ide_process::redaction::redact(&stdout, ide_process::redaction::Profile::Log)
            .0
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty()),
    );
    lines.truncate(24);
    let detail = if lines.is_empty() {
        report.status.clone()
    } else {
        lines.join("\n")
    };
    Err(format!(
        "`{} {}` in {} failed ({}): {detail}",
        host.display(),
        args.join(" "),
        folder.display(),
        report.status
    ))
}

impl Ide {
    /// Ask hosts for the folders whose context has no answer yet (one
    /// worker run at a time, bounded, only where programs may run).
    fn effective_start(&mut self) {
        if self.requirements.effective_running {
            return;
        }
        let ProjectsState::Ready(report) = &self.projects else {
            return;
        };
        let Some(snapshot) = self.toolchains() else {
            return;
        };
        let mut jobs: Vec<(EffectiveKey, PathBuf, PathBuf, &'static [String])> = Vec::new();
        for p in report.projects.iter().take(MAX_PROJECTS) {
            if jobs.len() >= MAX_EFFECTIVE_CHECKS {
                break;
            }
            let Some(read) = self.requirements.read.get(&p.id) else {
                continue;
            };
            if self
                .authorize_in(crate::trust::Permission::WorkspaceExecution, &p.root)
                .is_err()
            {
                continue;
            }
            for r in &read.requirements {
                let Some((args, watch)) = effective_args(&r.tool) else {
                    continue;
                };
                let Some(host) = running_host(&r.tool, &snapshot) else {
                    continue;
                };
                let key = effective_key(&host, &r.tool, watch, &p.root);
                if self.requirements.effective.contains_key(&key)
                    || jobs.iter().any(|(k, ..)| *k == key)
                {
                    continue;
                }
                jobs.push((key, host, p.root.clone(), args));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let path = self.task_environment(None).path_value();
        let supervisor = self.requirements.supervisor.clone();
        let tx = self.requirements.tx.clone();
        let waker = Arc::clone(&self.waker);
        self.requirements.effective_running = true;
        let spawned = std::thread::Builder::new()
            .name("effective-versions".into())
            .spawn(move || {
                let answers = jobs
                    .into_iter()
                    .map(|(key, host, folder, args)| {
                        let result = ask_host(&supervisor, &host, args, &folder, path.clone());
                        if let Err(e) = &result {
                            log::warn!("toolchains: {e}");
                        }
                        (
                            key,
                            Effective {
                                host,
                                folder,
                                result,
                            },
                        )
                    })
                    .collect();
                let _ = tx.send(Message::Effective(answers));
                waker();
            });
        if let Err(e) = spawned {
            log::warn!("could not ask for effective versions: {e}");
            self.requirements.effective_running = false;
        }
    }

    /// Confirm or replace a deciding resolution with the host's answer.
    fn apply_effective(
        &self,
        r: &mut Resolution,
        folder: &Path,
        may_run: bool,
        snapshot: Option<&Snapshot>,
    ) {
        let tool = r.requirement.tool.clone();
        let Some((_, watch)) = effective_args(&tool) else {
            return;
        };
        // Only the deciding requirement of the tool.
        if r.explanation.starts_with("Also stated here") {
            return;
        }
        let Some(snapshot) = snapshot else {
            return;
        };
        let Some(host) = running_host(&tool, snapshot) else {
            return;
        };
        if !may_run {
            r.explanation.push_str(&format!(
                " Not confirmed with {}: this folder may not run programs.",
                host.display()
            ));
            return;
        }
        let key = effective_key(&host, &tool, watch, folder);
        let Some(answer) = self.requirements.effective.get(&key) else {
            return;
        };
        match &answer.result {
            Ok(version) => {
                let static_version = r.chosen().and_then(|c| c.version.clone());
                if static_version.as_deref() == Some(version.as_str()) {
                    r.explanation.push_str(&format!(
                        " Confirmed: {} in {} uses {version}.",
                        answer.host.display(),
                        folder.display()
                    ));
                    return;
                }
                let listed = snapshot.of(&tool).iter().find(|i| {
                    i.version.as_deref() == Some(version.as_str())
                        && std::fs::canonicalize(&i.executable).ok().as_deref()
                            == Some(answer.host.as_path())
                });
                r.problems.push(format!(
                    "Sorite's own reading chose {tool} {}, but {} in {} uses {version}: the host decides",
                    static_version.as_deref().unwrap_or("(none)"),
                    answer.host.display(),
                    folder.display()
                ));
                if let Some(i) = listed {
                    r.outcome = ide_toolchains::requirements::Outcome::Chosen(Box::new(i.clone()));
                }
                r.explanation = format!(
                    "{tool} {version}: what {} uses in {} ({} asks for {}).",
                    answer.host.display(),
                    folder.display(),
                    r.requirement
                        .source
                        .file
                        .as_ref()
                        .map_or_else(|| "nothing".to_owned(), |f| f.display().to_string()),
                    r.requirement.constraint.describe()
                );
            }
            Err(reason) => {
                r.outcome = ide_toolchains::requirements::Outcome::None;
                r.explanation = format!(
                    "{} cannot use a {tool} in {}: see the problem below.",
                    answer.host.display(),
                    folder.display()
                );
                r.problems.push(reason.clone());
            }
        }
    }

    /// The hosts' answers so far (diagnostics and tests).
    pub fn effective_versions(&self) -> Vec<Effective> {
        self.requirements.effective.values().cloned().collect()
    }
}

/// Add what the chosen installation lacks for a project (P4-037).
fn judge_components(r: &mut Resolution) {
    // Only the deciding requirement carries a tool's problems, except for
    // what another file asks for on its own.
    let repeated = r.explanation.starts_with("Also stated here");
    if repeated && r.requirement.components.is_empty() {
        return;
    }
    let tool = super::tool_discovery::all_probes()
        .iter()
        .flat_map(|p| &p.set.tools)
        .find(|t| t.id == r.requirement.tool);
    if let Some(tool) = tool {
        let os = ide_toolchains::Os::current();
        ide_toolchains::components::judge(r, &tool.components, os);
    }
}

/// The executable of the host that would run installations of `tool`.
fn running_host(tool: &str, snapshot: &Snapshot) -> Option<PathBuf> {
    let host_tool = snapshot.of(tool).iter().find_map(|i| i.host.clone())?;
    let requirement = Requirement {
        tool: host_tool,
        role: ide_toolchains::requirements::Role::Project,
        constraint: ide_toolchains::requirements::Constraint::Any,
        source: ide_toolchains::requirements::RequirementSource::service("the host"),
        architecture: None,
        components: Vec::new(),
    };
    resolve(&requirement, snapshot, None)
        .chosen()
        .map(|i| i.executable.clone())
}

/// Several versions of `tool` serve one project at once: the runtimes one
/// .NET host starts. Each version asked for is a need of its own.
pub(crate) fn side_by_side(tool: &str) -> bool {
    let probes = super::tool_discovery::all_probes().iter();
    let mut tools = probes.flat_map(|p| p.set.tools.iter());
    tools.any(|t| t.id == tool && t.kind == ide_toolchains::ToolKind::Runtime && t.host.is_some())
}

/// The deciding requirement of each tool and role resolved; the others
/// checked against its choice.
fn resolve_project(
    requirements: &[Requirement],
    snapshot: Option<&Snapshot>,
    selection: &dyn Fn(&str) -> Option<PathBuf>,
) -> Vec<Resolution> {
    let empty = Snapshot::default();
    let snapshot = snapshot.unwrap_or(&empty);
    let mut deciding: Vec<Resolution> = Vec::new();
    let mut others: Vec<Resolution> = Vec::new();
    for r in requirements {
        match deciding.iter().find(|d| {
            d.requirement.tool == r.tool
                && d.requirement.role == r.role
                && (d.requirement.constraint == r.constraint || !side_by_side(&r.tool))
        }) {
            None => deciding.push(resolve(r, snapshot, selection(&r.tool).as_deref())),
            Some(d) => {
                let by = d
                    .requirement
                    .source
                    .file
                    .as_ref()
                    .map_or_else(|| "the service".into(), |f| f.display().to_string());
                let mut problems = Vec::new();
                if let Some(chosen) = d.chosen()
                    && !r.constraint.admits(chosen.version.as_deref())
                {
                    problems.push(format!(
                        "{} asks for {} {}, but {} {} was chosen from {by}",
                        r.source
                            .file
                            .as_ref()
                            .map_or_else(String::new, |f| f.display().to_string()),
                        r.tool,
                        r.constraint.describe(),
                        r.tool,
                        chosen.version.as_deref().unwrap_or("(version unknown)")
                    ));
                }
                others.push(Resolution {
                    requirement: r.clone(),
                    outcome: d.outcome.clone(),
                    explanation: format!("Also stated here; {by} decides for {}.", r.tool),
                    nearest: Vec::new(),
                    problems,
                });
            }
        }
    }
    deciding.extend(others);
    deciding
}

#[cfg(test)]
mod tests {
    use super::member_folders;

    #[test]
    fn member_folders_are_the_named_folders_below_the_boundary_once_each() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work/project");
        std::fs::create_dir_all(root.join("web/src")).unwrap();
        std::fs::create_dir_all(dir.path().join("outside")).unwrap();
        std::fs::write(root.join("web/web.csproj"), "").unwrap();
        let packages = [
            ".",
            "web",
            "web/web.csproj",
            "not a folder",
            "../../outside",
        ]
        .map(str::to_owned);
        assert_eq!(member_folders(&root, &root, &packages), [root.join("web")]);
        // Below a wider boundary, a member beside the project counts.
        let beside = ["../../outside".to_owned()];
        assert_eq!(
            member_folders(&root, dir.path(), &beside),
            [dir.path().join("outside")]
        );
    }
}
