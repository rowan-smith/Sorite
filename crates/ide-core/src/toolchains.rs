//! The user's toolchain choice per project (for example a Python
//! interpreter), saved in the user's configuration folder, never in the
//! workspace. The language's toolchain provider lists candidates and
//! validates a choice; the host stores it, hands it to providers through
//! [`ProjectDescriptor::toolchain`], and restarts only the language
//! service whose settings changed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_languages::LanguageId;
use ide_languages::lsp::{ServerConfig, ServiceKey, ServiceState};
use ide_languages::provider::{
    CancelToken, ProjectDescriptor, ProviderRole, ToolchainCandidate, ToolchainRequest,
    ToolchainStatus,
};
use serde::{Deserialize, Serialize};

use super::{Ide, Notice, ProjectsState};

const FORMAT_VERSION: u32 = 1;
/// Saved choices kept at most (oldest dropped).
pub(crate) const MAX_SELECTIONS: usize = 1_000;

#[derive(Debug, Default, Serialize, Deserialize)]
struct SelectionsFile {
    version: u32,
    #[serde(default)]
    project: Vec<SavedSelection>,
    /// Per-tool choices (013B): one installation per tool and project.
    #[serde(default)]
    tool: Vec<SavedToolSelection>,
    /// Overrides set from the Development Environment view (013D): user
    /// scope like `[[toolchains.override]]` in settings, kept here so the
    /// IDE never rewrites the hand-edited settings file.
    #[serde(default, rename = "override")]
    overrides: Vec<SavedOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedOverride {
    pub tool: String,
    pub path: PathBuf,
}

/// The user-scope overrides: `[[toolchains.override]]` from settings
/// first (hand-written wins), then those set from the view.
pub(crate) fn user_overrides(
    settings: &crate::config::Settings,
    saved: &[SavedOverride],
    managed: &ide_toolchains::install::store::Layout,
) -> Vec<ide_toolchains::Override> {
    settings
        .toolchains
        .overrides
        .iter()
        .map(|o| (o.tool.clone(), o.path.clone()))
        .chain(saved.iter().map(|o| (o.tool.clone(), o.path.clone())))
        .map(|(tool, path)| ide_toolchains::Override {
            tool,
            scope: ide_toolchains::OverrideScope::User,
            // One written by hand may name the folder tools moved from.
            path: ide_toolchains::install::relocate::moved_to(managed, &path).unwrap_or(path),
        })
        .collect()
}

/// Overrides set from the view, kept at most.
pub(crate) const MAX_SAVED_OVERRIDES: usize = 64;

/// The overrides saved in the same file (errors are reported by [`load`]).
pub(crate) fn load_overrides(path: &Path) -> Vec<SavedOverride> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    match toml::from_str::<SelectionsFile>(&text) {
        Ok(file) if file.version == FORMAT_VERSION => file
            .overrides
            .into_iter()
            .filter(|o| o.path.is_absolute() && !o.tool.is_empty())
            .take(MAX_SAVED_OVERRIDES)
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SavedToolSelection {
    workspace: PathBuf,
    project: String,
    tool: String,
    executable: PathBuf,
}

/// (workspace root, project id, tool id) → executable.
pub(crate) type ToolSelections = BTreeMap<(PathBuf, String, String), PathBuf>;

/// The per-tool choices in the same file (errors are reported by [`load`]).
pub(crate) fn load_tools(path: &Path) -> ToolSelections {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ToolSelections::new();
    };
    match toml::from_str::<SelectionsFile>(&text) {
        Ok(file) if file.version == FORMAT_VERSION => file
            .tool
            .into_iter()
            .filter(|s| s.workspace.is_absolute() && s.executable.is_absolute())
            .map(|s| ((s.workspace, s.project, s.tool), s.executable))
            .collect(),
        _ => ToolSelections::new(),
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SavedSelection {
    workspace: PathBuf,
    project: String,
    toolchain: PathBuf,
}

/// (workspace root, project id) → toolchain.
pub(crate) type Selections = BTreeMap<(PathBuf, String), PathBuf>;

/// Read saved choices. A missing file is empty; a bad one is reported and
/// ignored (choices are a convenience, not a security decision).
pub(crate) fn load(path: &Path) -> (Selections, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Selections::new(), None),
        Err(err) => {
            return (
                Selections::new(),
                Some(format!("{}: {err}", path.display())),
            );
        }
    };
    match toml::from_str::<SelectionsFile>(&text) {
        Ok(file) if file.version == FORMAT_VERSION => (
            file.project
                .into_iter()
                .filter(|s| s.workspace.is_absolute() && s.toolchain.is_absolute())
                .map(|s| ((s.workspace, s.project), s.toolchain))
                .collect(),
            None,
        ),
        Ok(file) => (
            Selections::new(),
            Some(format!(
                "{}: unknown format {}",
                path.display(),
                file.version
            )),
        ),
        Err(err) => (
            Selections::new(),
            Some(format!("{}: {err}", path.display())),
        ),
    }
}

pub(crate) fn save(
    path: &Path,
    selections: &Selections,
    tools: &ToolSelections,
    overrides: &[SavedOverride],
) -> Result<(), String> {
    let file = SelectionsFile {
        version: FORMAT_VERSION,
        project: selections
            .iter()
            .map(|((workspace, project), toolchain)| SavedSelection {
                workspace: workspace.clone(),
                project: project.clone(),
                toolchain: toolchain.clone(),
            })
            .collect(),
        tool: tools
            .iter()
            .map(
                |((workspace, project, tool), executable)| SavedToolSelection {
                    workspace: workspace.clone(),
                    project: project.clone(),
                    tool: tool.clone(),
                    executable: executable.clone(),
                },
            )
            .collect(),
        overrides: overrides.to_vec(),
    };
    let text = toml::to_string(&file).map_err(|e| e.to_string())?;
    // Choices that could not be read are not lost with the first new one.
    if load(path).1.is_some() {
        crate::config::keep_damaged(path).map_err(|e| e.to_string())?;
    }
    crate::fsio::replace_owned_file(path, text.as_bytes()).map_err(|e| e.to_string())
}

/// Choices of tools that moved to Sorite's new folder follow them; the
/// file is written again only when one did.
pub(crate) fn follow_moved(
    layout: &ide_toolchains::install::store::Layout,
    file: &Path,
    selections: &mut Selections,
    tools: &mut ToolSelections,
    overrides: &mut [SavedOverride],
) {
    let paths = (selections.values_mut())
        .chain(tools.values_mut())
        .chain(overrides.iter_mut().map(|o| &mut o.path));
    let mut followed = false;
    for path in paths {
        if let Some(to) = ide_toolchains::install::relocate::moved_to(layout, path) {
            *path = to;
            followed = true;
        }
    }
    if followed && let Err(e) = save(file, selections, tools, overrides) {
        // They follow again at the next start.
        log::warn!("could not save moved toolchain choices: {e}");
    }
}

/// How far a project's toolchain reached one part of Sorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolchainReach {
    /// That part does not depend on this toolchain.
    NotUsed,
    /// Nothing ran yet: it is used from the next start.
    NextStart,
    /// It is still running with (or shows) what another toolchain gave.
    Outdated,
    /// It was started with it.
    Applied,
    /// The tool itself reported it.
    Verified,
}

/// A project's toolchain and where it is in use ([`Ide::toolchain_use`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainUse {
    pub path: PathBuf,
    /// The person chose it; otherwise the project's own files give it.
    pub chosen: bool,
    /// Why nothing can start with it, asking for another choice.
    pub problem: Option<String>,
    pub service: ToolchainReach,
    pub model: ToolchainReach,
}

impl ToolchainUse {
    /// One line for people. Runs, tests, debugging and package operations
    /// resolve it at each start, so they need no state.
    pub fn describe(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        let mut parts = Vec::new();
        parts.extend(match self.service {
            ToolchainReach::NotUsed => None,
            ToolchainReach::NextStart => Some("the language service starts with it"),
            ToolchainReach::Outdated => Some("the language service has not restarted with it yet"),
            ToolchainReach::Applied | ToolchainReach::Verified => {
                Some("the language service was started with it")
            }
        });
        parts.extend(match self.model {
            ToolchainReach::NotUsed | ToolchainReach::NextStart => None,
            ToolchainReach::Outdated => Some("the evaluated project model is out of date"),
            ToolchainReach::Applied => Some("the evaluated project model comes from it"),
            ToolchainReach::Verified => {
                Some("the evaluated project model comes from it (confirmed)")
            }
        });
        parts.push("runs, tests, debugging and packages use it each time they start");
        format!("In use: {}.", parts.join("; "))
    }
}

/// The same path, or the same file behind both when neither is a link an
/// environment depends on.
fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    // Two environments' interpreters are links to one file, so the folder
    // must match too.
    let folder = |p: &Path| crate::workspace::canonicalize(p.parent()?).ok();
    let real = |p: &Path| crate::workspace::canonicalize(p).ok();
    folder(a).is_some() && folder(a) == folder(b) && real(a).is_some() && real(a) == real(b)
}

impl Ide {
    pub(crate) fn project_descriptor(&self, project: &str) -> Option<&ProjectDescriptor> {
        match &self.projects {
            ProjectsState::Ready(report) => report.projects.iter().find(|p| p.id == project),
            _ => None,
        }
    }

    pub(crate) fn language_provider(
        &self,
        language: &LanguageId,
        role: ProviderRole,
    ) -> Option<std::sync::Arc<dyn ide_languages::provider::LanguageProvider>> {
        self.languages
            .get(language)
            .and_then(|l| l.providers.get(role))
            .and_then(|id| self.providers.get(id))
            .cloned()
    }

    /// Toolchains the user can pick for a discovered project: conventional
    /// environments and the toolchain service's installations; nothing
    /// runs.
    pub fn toolchain_candidates(&self, project: &str) -> Vec<ToolchainCandidate> {
        let Some(descriptor) = self.project_descriptor(project) else {
            return Vec::new();
        };
        let Some(provider) = self.language_provider(&descriptor.language, ProviderRole::Toolchain)
        else {
            return Vec::new();
        };
        let tools = self.resolved_tools(&descriptor.language, Some(descriptor));
        provider.toolchain_candidates(descriptor, &tools)
    }

    /// The toolchain the user chose for `project`, if any.
    pub fn selected_toolchain(&self, project: &str) -> Option<&Path> {
        self.project_descriptor(project)?.toolchain.as_deref()
    }

    /// Choose (or with `None`, forget) the toolchain for `project`. The
    /// provider validates it; the choice is saved for this folder, tasks
    /// use it from their next run, and only the language service rooted at
    /// this project restarts with the new settings.
    pub fn select_toolchain(&mut self, project: &str, path: Option<&Path>) -> Result<(), String> {
        let descriptor = self
            .project_descriptor(project)
            .cloned()
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        // Saved per (root that owns the project, project id within that
        // root), so a choice survives opening the root alone or with others.
        let workspace = self
            .owner_root(&descriptor.root)
            .ok_or("the project is outside the open folders")?
            .root()
            .to_path_buf();
        let chosen = match path {
            Some(path) => {
                let provider = self
                    .language_provider(&descriptor.language, ProviderRole::Toolchain)
                    .ok_or_else(|| format!("{} has no toolchain provider", descriptor.language))?;
                Some(
                    provider
                        .validate_toolchain(&descriptor, path)
                        .map_err(|e| e.to_string())?,
                )
            }
            None => None,
        };
        let key = (
            workspace,
            super::roots::local_project_id(project).to_owned(),
        );
        match &chosen {
            Some(toolchain) => {
                self.selections.insert(key.clone(), toolchain.clone());
                while self.selections.len() > MAX_SELECTIONS {
                    let first = self.selections.keys().next().cloned().expect("not empty");
                    self.selections.remove(&first);
                }
            }
            None => {
                self.selections.remove(&key);
            }
        }
        // The same choice in the toolchain service's own list, so that the
        // requirement view and everything it resolves name one installation
        // (P4-037). One discovery does not list stays only here.
        if let Some(tool) = self
            .language_provider(&descriptor.language, ProviderRole::Toolchain)
            .and_then(|p| p.selection_tool())
        {
            let listed = chosen.as_ref().filter(|c| {
                self.toolchains()
                    .is_some_and(|s| s.of(tool).iter().any(|i| i.executable == **c))
            });
            let key = (key.0, key.1, tool.to_owned());
            match listed {
                Some(path) => self.tool_selections.insert(key, path.clone()),
                None => self.tool_selections.remove(&key),
            };
        }
        if let Err(err) = save(
            &self.paths.toolchain_selections(),
            &self.selections,
            &self.tool_selections,
            &self.saved_overrides,
        ) {
            self.notices.push(Notice::Warning(format!(
                "The toolchain choice applies now but could not be saved: {err}"
            )));
        }
        if let ProjectsState::Ready(report) = &mut self.projects
            && let Some(p) = report.projects.iter_mut().find(|p| p.id == project)
        {
            p.toolchain = chosen.clone();
        }
        if chosen != descriptor.toolchain {
            // What the other toolchain answered is no longer this one's.
            self.project_model_toolchain_changed(project);
            self.dependencies_toolchain_changed(project);
        }
        self.toolchain_choice_changed(&descriptor);
        Ok(())
    }

    /// A project's toolchain or tool changed: everything that follows it
    /// is read again, and only this project's own language service
    /// restarts, when its launch now differs. Open documents are untouched.
    pub(crate) fn toolchain_choice_changed(&mut self, project: &ProjectDescriptor) {
        self.toolchains_bump();
        self.project_model_rebuild();
        self.sync_provider_tasks();
        self.reconfigure_services_for(project);
    }

    /// The tool id a project's one toolchain choice names, if its language
    /// has such a choice (`python`, `java`, `node`).
    pub(crate) fn selection_tool_of(&self, project: &ProjectDescriptor) -> Option<&'static str> {
        self.language_provider(&project.language, ProviderRole::Toolchain)?
            .selection_tool()
    }

    /// The toolchain everything of `project` uses: the person's choice,
    /// else the one the project's own files give it. `None` leaves it to
    /// the resolved tools. Reads files; runs nothing.
    pub(crate) fn effective_toolchain(&self, project: &ProjectDescriptor) -> Option<PathBuf> {
        project.toolchain.clone().or_else(|| {
            self.language_provider(&project.language, ProviderRole::Toolchain)?
                .default_toolchain(project)
        })
    }

    /// The toolchain `project` uses while none is chosen, if its own files
    /// give it one.
    pub fn default_toolchain(&self, project: &str) -> Option<PathBuf> {
        let descriptor = self.project_descriptor(project)?;
        self.language_provider(&descriptor.language, ProviderRole::Toolchain)?
            .default_toolchain(descriptor)
    }

    /// The toolchain a launch for `project` gets. An explicit choice that
    /// can no longer be used is an error that asks for another one: nothing
    /// quietly runs with a different toolchain.
    pub(crate) fn launch_toolchain(
        &self,
        project: &ProjectDescriptor,
    ) -> Result<Option<PathBuf>, String> {
        if project.toolchain.is_some()
            && let Some(provider) =
                self.language_provider(&project.language, ProviderRole::Toolchain)
            && let Ok(ToolchainStatus::Missing { guidance, .. }) = provider.discover_toolchain(
                &ToolchainRequest {
                    project: Some(project.clone()),
                    tools: self.resolved_tools(&project.language, Some(project)),
                },
                &CancelToken::new(),
            )
        {
            return Err(guidance);
        }
        Ok(self.effective_toolchain(project))
    }

    /// How far `project`'s toolchain reached each part that depends on it.
    /// Reads files and state; runs nothing.
    pub fn toolchain_use(&self, project: &str) -> Option<ToolchainUse> {
        let descriptor = self.project_descriptor(project)?;
        let path = self.effective_toolchain(descriptor)?;
        let problem = self.launch_toolchain(descriptor).err();
        Some(ToolchainUse {
            chosen: descriptor.toolchain.is_some(),
            service: self.toolchain_in_service(descriptor),
            model: self.toolchain_in_model(descriptor, &path),
            problem,
            path,
        })
    }

    /// Whether the project's language service follows its toolchain: asked
    /// of its launch, with the toolchain and without it.
    fn toolchain_in_service(&self, project: &ProjectDescriptor) -> ToolchainReach {
        let Some(server) = self
            .languages
            .get(&project.language)
            .and_then(|l| l.server.clone())
        else {
            return ToolchainReach::NotUsed;
        };
        let Some(provider) = self.language_provider(&project.language, ProviderRole::Semantic)
        else {
            return ToolchainReach::NotUsed;
        };
        let configured = |project: &ProjectDescriptor| {
            let mut config = server.clone();
            provider.open_project(project, &mut config);
            let settings = provider.server_settings(project);
            let of_project = settings.is_some();
            if of_project {
                config.settings = settings;
            }
            self.apply_mode(Some(&*provider), &mut config);
            (config.settings.clone().filter(|_| of_project), config)
        };
        let wanted = configured(project);
        let elsewhere = ProjectDescriptor {
            toolchain: Some(project.root.join("no-such-toolchain")),
            ..project.clone()
        };
        if wanted == configured(&elsewhere) {
            return ToolchainReach::NotUsed;
        }
        let key = ServiceKey {
            root: project.root.clone(),
            server_id: server.id.clone(),
            target: self.target_of(&project.root),
        };
        if !matches!(
            self.services.state(&key),
            Some(ServiceState::Starting | ServiceState::Running)
        ) {
            return ToolchainReach::NextStart;
        }
        match self.services.launched_config(&key) {
            Some(launched) if launched.settings == wanted.0 || wanted.0.is_none() => {
                ToolchainReach::Applied
            }
            _ => ToolchainReach::Outdated,
        }
    }

    /// Whether the project's evaluated model came from `toolchain`.
    fn toolchain_in_model(&self, project: &ProjectDescriptor, toolchain: &Path) -> ToolchainReach {
        use crate::project_model::EvaluationStatus;
        if self.project_evaluation_consent(&project.id).is_none() {
            return ToolchainReach::NotUsed;
        }
        match self.project_evaluation(&project.id) {
            EvaluationStatus::Ready { .. } => {}
            EvaluationStatus::Stale { .. } => return ToolchainReach::Outdated,
            _ => return ToolchainReach::NextStart,
        }
        let reported = self.reported_toolchain(&project.id);
        match reported {
            // The tool names itself by the path it was started with, or by
            // the file behind it.
            Some(r) if same_file(Path::new(&r), toolchain) => ToolchainReach::Verified,
            Some(_) | None => ToolchainReach::Applied,
        }
    }

    /// Fill each discovered project's toolchain from the saved choices.
    pub(crate) fn apply_toolchain_selections(&mut self) {
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|w| w.root().to_path_buf())
            .collect();
        // The tool each project's one choice names, for a choice made in
        // the toolchain service's list only.
        let tools: BTreeMap<String, &'static str> = match &self.projects {
            ProjectsState::Ready(report) => report
                .projects
                .iter()
                .filter_map(|p| Some((p.id.clone(), self.selection_tool_of(p)?)))
                .collect(),
            _ => return,
        };
        if let ProjectsState::Ready(report) = &mut self.projects {
            for project in &mut report.projects {
                let owner = crate::workspace::owner_index(
                    roots.iter().map(PathBuf::as_path),
                    &project.root,
                );
                project.toolchain = owner.and_then(|i| {
                    let (root, local) = (
                        roots[i].clone(),
                        super::roots::local_project_id(&project.id).to_owned(),
                    );
                    let own = self.selections.get(&(root.clone(), local.clone()));
                    own.or_else(|| {
                        let tool = tools.get(&project.id)?;
                        self.tool_selections.get(&(root, local, (*tool).to_owned()))
                    })
                    .cloned()
                });
            }
        }
    }

    /// The user-scope overrides, with where each is kept: `true` for one
    /// set from the view (it can be cleared there), `false` for one in
    /// `settings.toml` (edited there).
    pub fn tool_overrides(&self) -> Vec<(String, PathBuf, bool)> {
        self.settings
            .toolchains
            .overrides
            .iter()
            .map(|o| (o.tool.clone(), o.path.clone(), false))
            .chain(
                self.saved_overrides
                    .iter()
                    .map(|o| (o.tool.clone(), o.path.clone(), true)),
            )
            .collect()
    }

    /// Set (or with `None`, clear) the user's override for `tool`: an
    /// executable or a folder holding it, used before anything discovery
    /// finds. Kept in the user's configuration, never the workspace. A
    /// path inside an open folder needs that folder's permission to run
    /// programs. Discovery runs again.
    pub fn set_tool_override(&mut self, tool: &str, path: Option<&Path>) -> Result<(), String> {
        // A probed tool, or one an installed extension declares for an
        // adapter (PF-014).
        let known = super::tool_discovery::all_probes()
            .iter()
            .any(|p| p.set.tools.iter().any(|t| t.id == tool))
            || self.extensions.records().iter().any(|r| {
                r.manifest
                    .as_ref()
                    .is_some_and(|m| m.contributes.adapters.iter().any(|a| a.tool == tool))
            });
        if !known {
            return Err(format!("`{tool}` is not a tool Sorite knows"));
        }
        self.saved_overrides.retain(|o| o.tool != tool);
        if let Some(path) = path {
            if !path.is_absolute() || path.as_os_str().len() > 4_096 {
                return Err("an override must be an absolute path".into());
            }
            if !path.exists() {
                return Err(format!("{} does not exist", path.display()));
            }
            if self.owner_root(path).is_some()
                && self
                    .authorize_in(crate::trust::Permission::WorkspaceExecution, path)
                    .is_err()
            {
                return Err(format!(
                    "{} is inside a folder that may not run programs; allow it first",
                    path.display()
                ));
            }
            if self.saved_overrides.len() >= MAX_SAVED_OVERRIDES {
                return Err(format!(
                    "at most {MAX_SAVED_OVERRIDES} overrides can be set here"
                ));
            }
            self.saved_overrides.push(SavedOverride {
                tool: tool.to_owned(),
                path: path.to_path_buf(),
            });
        }
        if let Err(err) = save(
            &self.paths.toolchain_selections(),
            &self.selections,
            &self.tool_selections,
            &self.saved_overrides,
        ) {
            self.notices.push(Notice::Warning(format!(
                "The override applies now but could not be saved: {err}"
            )));
        }
        self.toolchains_rediscover();
        self.toolchains_bump();
        Ok(())
    }

    /// Migrate per-project choices saved before the toolchain service
    /// (a Python interpreter in `[[project]]`) into the service's
    /// per-project tool selection, when discovery lists that executable as
    /// a usable installation of the provider's [selection
    /// tool](ide_languages::provider::LanguageProvider::selection_tool). A
    /// choice discovery does not list (a virtual environment outside the
    /// probes) stays the provider-validated choice it was. Returns how many
    /// were migrated; the file is saved when any were.
    pub(crate) fn migrate_toolchain_selections(&mut self) -> usize {
        let Some(snapshot) = self.toolchains() else {
            return 0;
        };
        let ProjectsState::Ready(report) = &self.projects else {
            return 0;
        };
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|w| w.root().to_path_buf())
            .collect();
        let mut migrated = Vec::new();
        for project in &report.projects {
            let Some(chosen) = &project.toolchain else {
                continue;
            };
            let Some(tool) = self
                .language_provider(&project.language, ProviderRole::Toolchain)
                .and_then(|p| p.selection_tool())
            else {
                continue;
            };
            let Some(owner) =
                crate::workspace::owner_index(roots.iter().map(PathBuf::as_path), &project.root)
            else {
                continue;
            };
            let key = (
                roots[owner].clone(),
                super::roots::local_project_id(&project.id).to_owned(),
                tool.to_owned(),
            );
            if self.tool_selections.contains_key(&key) {
                continue;
            }
            let listed = snapshot
                .of(tool)
                .iter()
                .any(|i| i.health.usable() && i.executable == *chosen);
            if listed {
                migrated.push((key, chosen.clone()));
            }
        }
        if migrated.is_empty() {
            return 0;
        }
        let count = migrated.len();
        for (key, path) in migrated {
            if self.tool_selections.len() >= MAX_SELECTIONS {
                break;
            }
            self.tool_selections.insert(key, path);
        }
        if let Err(err) = save(
            &self.paths.toolchain_selections(),
            &self.selections,
            &self.tool_selections,
            &self.saved_overrides,
        ) {
            self.notices.push(Notice::Warning(format!(
                "Toolchain choices were migrated but could not be saved: {err}"
            )));
        }
        self.toolchains_bump();
        count
    }

    /// `server` resolved through the toolchain service, with the settings
    /// its semantic provider gives for the project rooted at `root`, if
    /// one is.
    pub(crate) fn server_config_for(
        &self,
        server: &ServerConfig,
        language: &LanguageId,
        root: &Path,
    ) -> ServerConfig {
        let mut config = server.clone();
        let project = match &self.projects {
            ProjectsState::Ready(report) => report
                .projects
                .iter()
                .find(|p| &p.language == language && p.root == root),
            _ => None,
        };
        // A server named by its program (`rust-analyzer`) is resolved
        // through the toolchain service; a path given by a profile or test
        // stays as it is.
        let bare = config.command.components().count() == 1 && !config.command.is_absolute();
        if bare
            && let Some(name) = config.command.file_stem().and_then(|n| n.to_str())
            && let Some(path) = self.resolved_tools(language, project).get(name)
        {
            config.command = path.to_path_buf();
        }
        config.env = self.server_runtime_environment(&config.runtimes);
        config.runtime_gap = self.server_runtime_gap(&config);
        if let Some(extension) = config.startup.as_mut().and_then(|s| s.extension.as_mut()) {
            extension.path = self.server_extension_file(&extension.file);
        }
        if config.args.iter().any(|a| a.contains("{data}")) {
            let data = server_data_folder(&self.paths.server_data(), &config.id, root);
            let _ = std::fs::create_dir_all(&data);
            let data = data.to_string_lossy().into_owned();
            for arg in &mut config.args {
                *arg = arg.replace("{data}", &data);
            }
        }
        let provider = self.language_provider(language, ProviderRole::Semantic);
        if let Some(provider) = &provider {
            // Lens commands the editor carries out for this server.
            for command in provider.client_lens_commands() {
                if !config.client_commands.iter().any(|c| c == command) {
                    config.client_commands.push((*command).to_owned());
                }
            }
        }
        let Some(project) = project else {
            self.apply_mode(provider.as_deref(), &mut config);
            return config;
        };
        if let Some(provider) = &provider {
            provider.open_project(project, &mut config);
        }
        if let Some(provider) = &provider
            && let Some(settings) = provider.server_settings(project)
        {
            config.settings = Some(settings);
        }
        // The project's explicit selections, where the server can follow
        // them (P4-022); `semantic_context` reports the rest.
        let selected = self.project_selections(&project.id);
        if let Some(provider) = &provider
            && !selected.is_empty()
        {
            provider.apply_selection(project, &selected, &mut config);
        }
        self.apply_mode(provider.as_deref(), &mut config);
        config
    }

    /// What the mode of the language servers changes in a launch, where the
    /// server can; the experiment `experiments.servers_load_less` does the
    /// same as Economy here.
    fn apply_mode(
        &self,
        provider: Option<&dyn ide_languages::provider::LanguageProvider>,
        config: &mut ServerConfig,
    ) {
        use crate::config::IntelligenceMode;
        let Some(provider) = provider else {
            return;
        };
        let mode = self.settings.language_servers.mode;
        if mode == IntelligenceMode::Economy || self.settings.experiments.servers_load_less {
            provider.load_less_ahead(config);
        }
        if mode == IntelligenceMode::Full {
            provider.check_whole_project(config);
        }
    }

    /// Restart every language service whose launch the settings changed;
    /// the others are untouched.
    pub(crate) fn reconfigure_all_services(&mut self) {
        let keys: Vec<ServiceKey> = self
            .services
            .statuses()
            .into_iter()
            .map(|s| s.key)
            .collect();
        for key in keys {
            let Some((language, server)) = self.languages.iter().find_map(|l| {
                let server = l.server.as_ref()?;
                (server.id == key.server_id).then(|| (l.id.clone(), server.clone()))
            }) else {
                continue;
            };
            self.reconfigure_service(&key, &server, &language);
        }
    }

    /// An installed server extension by file name, never one a workspace
    /// could have put there.
    fn server_extension_file(&self, file: &str) -> Option<PathBuf> {
        self.server_extensions
            .iter()
            .filter_map(|folder| crate::workspace::canonicalize(&folder.join(file)).ok())
            .find(|path| path.is_file() && !self.roots().iter().any(|r| path.starts_with(r.root())))
    }

    /// Which of `project`'s explicit selections its language server's
    /// launch follows, asked of its semantic provider (reads files at
    /// most).
    pub(crate) fn requested_selections(&self, project: &str) -> Vec<String> {
        let selected = self.project_selections(project);
        if selected.is_empty() {
            return Vec::new();
        }
        let Some(descriptor) = self.project_descriptor(project) else {
            return Vec::new();
        };
        let Some(provider) = self.language_provider(&descriptor.language, ProviderRole::Semantic)
        else {
            return Vec::new();
        };
        let Some(server) = self
            .languages
            .get(&descriptor.language)
            .and_then(|l| l.server.clone())
        else {
            return Vec::new();
        };
        let mut scratch = server;
        provider.apply_selection(descriptor, &selected, &mut scratch)
    }

    /// Which of `selected` the process now serving `project` was
    /// launched with: the service is starting or running, and applying
    /// the selection to its launch changes nothing (providers' selection
    /// changes are idempotent, [`LanguageProvider::apply_selection`]).
    ///
    /// [`LanguageProvider::apply_selection`]: ide_language_api::LanguageProvider::apply_selection
    pub(crate) fn launched_selections(
        &self,
        project: &str,
        selected: &[(String, String)],
    ) -> Vec<String> {
        let Some(descriptor) = self.project_descriptor(project) else {
            return Vec::new();
        };
        let Some(provider) = self.language_provider(&descriptor.language, ProviderRole::Semantic)
        else {
            return Vec::new();
        };
        let Some(server_id) = self
            .languages
            .get(&descriptor.language)
            .and_then(|l| l.server.as_ref())
            .map(|s| s.id.clone())
        else {
            return Vec::new();
        };
        let key = ServiceKey {
            root: descriptor.root.clone(),
            server_id,
            target: self.target_of(&descriptor.root),
        };
        if !matches!(
            self.services.state(&key),
            Some(ServiceState::Starting | ServiceState::Running)
        ) {
            return Vec::new();
        }
        let Some(launched) = self.services.launched_config(&key) else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        for selection in selected {
            let mut probe = launched.clone();
            let honoured =
                provider.apply_selection(descriptor, std::slice::from_ref(selection), &mut probe);
            if honoured.contains(&selection.0) && &probe == launched {
                keys.push(selection.0.clone());
            }
        }
        keys
    }

    /// The selections of `project` its running server confirmed: it said
    /// that an open file is in the chosen build, and answers for it.
    pub(crate) fn verified_selections(&self, project: &str) -> Vec<String> {
        let Some(descriptor) = self.project_descriptor(project) else {
            return Vec::new();
        };
        let server = self
            .languages
            .get(&descriptor.language)
            .and_then(|l| l.server.as_ref());
        let Some(server_id) = server.map(|s| s.id.clone()) else {
            return Vec::new();
        };
        let key = ServiceKey {
            root: descriptor.root.clone(),
            server_id,
            target: self.target_of(&descriptor.root),
        };
        match self.services.context_counts(&key) {
            (1.., _) => vec!["project.variant".to_owned()],
            _ => Vec::new(),
        }
    }

    /// `project`'s explicit selections as (key, value).
    pub(crate) fn project_selections(&self, project: &str) -> Vec<(String, String)> {
        crate::project_model::PROJECT_SETTING_KEYS
            .iter()
            .filter_map(|key| {
                self.project_setting(project, key)
                    .map(|(value, _)| ((*key).to_owned(), value))
            })
            .collect()
    }

    /// A project's selection changed: restart its own language service
    /// when the launch now differs (other services are untouched).
    pub(crate) fn selection_changed(&mut self, project: &str) {
        if let Some(descriptor) = self.project_descriptor(project).cloned() {
            self.reconfigure_services_for(&descriptor);
        }
    }

    /// After a newer toolchain snapshot: a language service that failed or
    /// crashed (its server or runtime was missing) starts again when its
    /// launch configuration now resolves differently, so a tool installed
    /// or found meanwhile is used without restarting the IDE. Running
    /// services, and services whose configuration is unchanged, are left
    /// alone.
    pub(crate) fn retry_failed_services(&mut self) {
        let failed: Vec<ServiceKey> = self
            .services
            .statuses()
            .into_iter()
            .filter(|s| {
                matches!(
                    s.state,
                    ide_languages::lsp::ServiceState::Failed { .. }
                        | ide_languages::lsp::ServiceState::Crashed { .. }
                )
            })
            .map(|s| s.key)
            .collect();
        for key in failed {
            let Some((language, server)) = self
                .languages
                .iter()
                .find(|l| l.server.as_ref().is_some_and(|s| s.id == key.server_id))
                .map(|l| (l.id.clone(), l.server.clone().expect("checked")))
            else {
                continue;
            };
            let config = match self.launch_config(&server, &language, &key.root) {
                Ok(config) => config,
                Err(reason) => {
                    self.notices.push(Notice::Warning(reason));
                    continue;
                }
            };
            if let Err(err) = self.services.reconfigure(&key, &config) {
                self.notices.push(Notice::Warning(format!(
                    "{} could not start with the newly found tools: {err}",
                    server.id
                )));
            }
        }
    }

    /// Restart the language service rooted at `project` if its settings
    /// changed; services for other roots and languages are untouched.
    fn reconfigure_services_for(&mut self, project: &ProjectDescriptor) {
        let Some(server) = self
            .languages
            .get(&project.language)
            .and_then(|l| l.server.clone())
        else {
            return;
        };
        let key = ServiceKey {
            root: project.root.clone(),
            server_id: server.id.clone(),
            target: self.target_of(&project.root),
        };
        self.reconfigure_service(&key, &server, &project.language);
    }

    fn reconfigure_service(
        &mut self,
        key: &ServiceKey,
        server: &ServerConfig,
        language: &LanguageId,
    ) {
        let config = match self.launch_config(server, language, &key.root) {
            Ok(config) => config,
            Err(reason) => {
                self.notices.push(Notice::Warning(reason));
                return;
            }
        };
        if let Err(err) = self.services.reconfigure(key, &config) {
            self.notices.push(Notice::Warning(format!(
                "{} could not restart with its new settings: {err}",
                server.id
            )));
        }
    }
}

/// `<server-data>/<server id>/<folder name>-<hash of its path>`: a
/// server's private state for one workspace folder. Two folders with
/// the same name never share it.
pub(crate) fn server_data_folder(base: &Path, server: &str, root: &Path) -> PathBuf {
    // FNV-1a over the path: stable across runs and platforms.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .take(48)
            .collect()
    };
    let name = root
        .file_name()
        .map(|n| safe(&n.to_string_lossy()))
        .unwrap_or_default();
    base.join(safe(server)).join(format!("{name}-{hash:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_data_is_per_server_and_folder_even_for_equal_names() {
        let base = Path::new("/cfg/server-data");
        let a = server_data_folder(base, "jdtls", Path::new("/work/a/app"));
        let b = server_data_folder(base, "jdtls", Path::new("/work/b/app"));
        assert_ne!(a, b, "two folders named app never share an index");
        assert!(a.starts_with("/cfg/server-data/jdtls"));
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("app-"));
        assert_eq!(
            a,
            server_data_folder(base, "jdtls", Path::new("/work/a/app"))
        );
        let odd = server_data_folder(base, "../x", Path::new("/w/../.."));
        assert!(odd.starts_with(base), "{odd:?}");
    }
}
