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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use ide_languages::provider::requirements::{
    ProjectRequirements, is_requirement_file, read_project,
};
use ide_toolchains::requirements::{Requirement, Resolution, resolve, service_environment};
use ide_toolchains::{Installation, Snapshot};

use super::{Ide, IdeEvent, ProjectsState};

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
        read: Vec<(String, ProjectRequirements)>,
    },
}

pub(crate) struct RequirementState {
    read: HashMap<String, Arc<ProjectRequirements>>,
    wanted: bool,
    running: bool,
    again: bool,
    generation: u64,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl Default for RequirementState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            read: HashMap::new(),
            wanted: false,
            running: false,
            again: false,
            generation: 0,
            tx,
            rx,
        }
    }
}

impl Ide {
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
                projects.push(ProjectToolchains {
                    project: p.id.clone(),
                    language: p.language.as_str().to_owned(),
                    root: p.root.clone(),
                    resolutions: resolve_project(
                        &read.requirements,
                        snapshot.as_deref(),
                        &selection,
                    ),
                    file_problems: read.problems.clone(),
                });
            }
        }
        RequirementsView {
            reading: self.requirements.running
                || matches!(self.projects, ProjectsState::Discovering)
                || self.toolchains_discovering()
                || (snapshot.is_none() && !self.toolchains_active().is_empty()),
            projects,
        }
    }

    /// The requirements read for `project`, if they have been read.
    pub(crate) fn requirements_read(&self, project: &str) -> Option<&ProjectRequirements> {
        self.requirements.read.get(project).map(|r| r.as_ref())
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
        let root = match &self.projects {
            ProjectsState::Ready(report) => report
                .projects
                .iter()
                .find(|p| p.id == project)
                .map(|p| p.root.clone()),
            _ => None,
        }
        .ok_or_else(|| format!("unknown project `{project}`"))?;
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
        self.toolchains_bump();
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
        let jobs: Vec<(String, PathBuf, PathBuf, Vec<String>)> = report
            .projects
            .iter()
            .take(MAX_PROJECTS)
            .filter_map(|p| {
                let boundary = self.owner_root(&p.root)?.root().to_path_buf();
                let ecosystems =
                    ide_toolchains::discover::ecosystems_for(probes, &[p.language.as_str()])
                        .iter()
                        .map(|e| e.ecosystem().to_owned())
                        .collect();
                Some((p.id.clone(), p.root.clone(), boundary, ecosystems))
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
        let spawned = std::thread::Builder::new()
            .name("project-requirements".into())
            .spawn(move || {
                let read = jobs
                    .into_iter()
                    .map(|(id, root, boundary, ecosystems)| {
                        let e: Vec<&str> = ecosystems.iter().map(String::as_str).collect();
                        (id, read_project(&root, &boundary, &e))
                    })
                    .collect();
                let _ = tx.send(Message::Done { generation, read });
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
        while let Ok(Message::Done { generation, read }) = self.requirements.rx.try_recv() {
            self.requirements.running = false;
            if generation != self.requirements.generation {
                continue;
            }
            self.requirements.read = read.into_iter().map(|(id, r)| (id, Arc::new(r))).collect();
            changed = true;
        }
        if changed {
            self.toolchains_bump();
            events.push(IdeEvent::Changed);
        }
        if !self.requirements.running && std::mem::take(&mut self.requirements.again) {
            self.requirements_reread();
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
        };
        if paths.iter().any(relevant) {
            self.requirements_reread();
        }
    }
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
        match deciding
            .iter()
            .find(|d| d.requirement.tool == r.tool && d.requirement.role == r.role)
        {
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
