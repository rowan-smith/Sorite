//! Tools for providers, tasks and launches, resolved only through the
//! shared toolchain service (Phase 3 task 013D).
//!
//! Providers never search `PATH`. The host gives each call the
//! installations of the language's ecosystems ([`ResolvedTools`]): the
//! latest discovery snapshot when it covers them, otherwise a quick
//! discovery of just those ecosystems that reads folders and files and
//! runs nothing. A project's resolved choice (013B: version files,
//! selections, overrides) comes first. Tasks get an explicit environment
//! built from the same installations ([`TaskEnvironment`]), which the
//! page can show before anything runs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_languages::LanguageId;
use ide_languages::provider::{ProjectDescriptor, ProviderRole, ResolvedTools};
use ide_toolchains::discover::ecosystems_for;
use ide_toolchains::requirements::{
    Comparator, Constraint, Op, Requirement, RequirementSource, Role, resolve,
};
use ide_toolchains::{Host, Options, Origin, Override, OverrideScope, Snapshot};

use super::Ide;

/// Most `PATH` entries a task environment adds in front of the launch
/// environment's.
pub const MAX_TOOL_DIRS: usize = 32;

/// The environment a task or launch gets, built from resolved
/// installations: shown before it runs, applied as is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskEnvironment {
    /// Folders of the resolved tools, in order, then the launch
    /// environment's `PATH`.
    pub path: Vec<PathBuf>,
    /// The folders that came from resolved tools, with the tool id.
    pub tool_dirs: Vec<(String, PathBuf)>,
    /// The discovery snapshot was not ready, so a quick discovery that
    /// runs nothing was used.
    pub quick: bool,
    /// Home variables the project's tasks provider declares
    /// (`JAVA_HOME`), set to the home of the tool the project resolved.
    pub homes: Vec<(String, PathBuf)>,
}

/// A server runtime as [`ServerConfig::runtimes`] lists it: a tool id,
/// optionally with a minimum version (`java>=21`).
///
/// [`ServerConfig::runtimes`]: ide_languages::lsp::ServerConfig
fn runtime_requirement(runtime: &str) -> (&str, Constraint) {
    match runtime.split_once(">=") {
        Some((tool, version)) if !version.trim().is_empty() => (
            tool.trim(),
            Constraint::Range(vec![vec![Comparator::new(Op::Ge, version.trim())]]),
        ),
        _ => (runtime, Constraint::Any),
    }
}

/// The folder above the folder of `executable`, links resolved
/// (`/usr/bin/java` -> `/usr/lib/jvm/java-21-openjdk-amd64`). Without the
/// Windows verbatim prefix: `mvn.cmd` and `gradle.bat` cannot use a
/// `JAVA_HOME` of `\\?\C:\…` ("The system cannot find the path
/// specified", MV-3 Windows run).
fn tool_home(executable: &Path) -> Option<PathBuf> {
    let real = crate::workspace::canonicalize(executable).ok()?;
    Some(real.parent()?.parent()?.to_path_buf())
}

impl TaskEnvironment {
    /// The `PATH` value.
    pub fn path_value(&self) -> Option<std::ffi::OsString> {
        std::env::join_paths(&self.path).ok()
    }
}

/// "1.97.0, rustup".
fn label_of(installation: &ide_toolchains::Installation) -> String {
    match &installation.version {
        Some(v) => format!("{v}, {}", installation.origin.describe()),
        None => installation.origin.describe(),
    }
}

impl Ide {
    /// The ecosystems (probe sets) that serve `language`.
    fn ecosystems_of(&self, language: &str) -> Vec<String> {
        ecosystems_for(super::tool_discovery::all_probes(), &[language])
            .iter()
            .map(|p| p.ecosystem().to_owned())
            .collect()
    }

    /// A snapshot covering `ecosystems`: the discovery service's when it
    /// covers them all, else a quick one (files only, nothing runs). An
    /// ecosystem that was just activated is not covered until the run it
    /// started arrives: the snapshot in hand is from before it.
    pub(crate) fn snapshot_for(&self, ecosystems: &[String]) -> (Arc<Snapshot>, bool) {
        if let Some(snapshot) = self.toolchains()
            && ecosystems.iter().all(|e| snapshot.ecosystems.contains(e))
        {
            return (snapshot, false);
        }
        (Arc::new(self.quick_discovery(ecosystems, &[])), true)
    }

    /// Discovery of `ecosystems` that only lists folders and reads files:
    /// no version command, no login shell, no registry. Bounded like any
    /// discovery; used while the full snapshot is not ready. Folders of
    /// the launch path inside one of `without` are not searched, and no
    /// folder's override file is read.
    fn quick_discovery(&self, ecosystems: &[String], without: &[PathBuf]) -> Snapshot {
        let probes: Vec<&ide_toolchains::Probes> = super::tool_discovery::all_probes()
            .iter()
            .filter(|p| ecosystems.iter().any(|e| e == p.ecosystem()))
            .collect();
        if probes.is_empty() {
            return Snapshot::default();
        }
        let mut host = self.tools_host().unwrap_or_else(Host::current);
        host.path.retain(|dir| !lies_in(dir, without));
        ide_toolchains::install::set_probe_vars(&mut host, self.managed_layout());
        let overrides: Vec<Override> = super::toolchains::user_overrides(
            &self.settings,
            &self.saved_overrides,
            self.managed_layout(),
        );
        let options = Options {
            overrides: &overrides,
            may_run: &|_| false,
            runner: None,
            ..Options::default()
        };
        ide_toolchains::discover(&probes, &host, &options)
    }

    /// The installations a provider call for `language` (and `project`)
    /// may use: every usable installation of the language's ecosystems,
    /// best first, with the project's resolved choice in front.
    pub fn resolved_tools(
        &self,
        language: &LanguageId,
        project: Option<&ProjectDescriptor>,
    ) -> ResolvedTools {
        let ecosystems = self.ecosystems_of(language.as_str());
        let (snapshot, _) = self.snapshot_for(&ecosystems);
        self.tools_from(&snapshot, project)
    }

    /// Why no installed `tool` is the one `project`'s own files ask for.
    pub(crate) fn unresolved_requirement(
        &self,
        project: &ProjectDescriptor,
        tool: &str,
    ) -> Option<String> {
        let read = self.requirements_read(&project.id)?;
        let wanted = read.requirements.iter().find(|r| r.tool == tool)?;
        let ecosystems = self.ecosystems_of(project.language.as_str());
        let (snapshot, _) = self.snapshot_for(&ecosystems);
        let selection = self.tool_selection(project, tool);
        let found = resolve(wanted, &snapshot, selection.as_deref());
        found.chosen().is_none().then_some(found.explanation)
    }

    fn tools_from(
        &self,
        snapshot: &Snapshot,
        project: Option<&ProjectDescriptor>,
    ) -> ResolvedTools {
        let mut tools = ResolvedTools::new();
        for installation in snapshot.installations.iter().filter(|i| i.health.usable()) {
            let label = label_of(installation);
            tools.push(&installation.tool, installation.executable.clone(), label);
            // Only a version the binary or its metadata confirmed: a version
            // read from path text can be anything a folder is named
            // (AG-011 review F1), so it never reaches the agent policy.
            let confirmed = matches!(
                installation.version_source,
                Some(
                    ide_toolchains::VersionSource::Command | ide_toolchains::VersionSource::File(_)
                )
            );
            if let (Some(v), true) = (&installation.version, confirmed) {
                tools.set_version(&installation.tool, &installation.executable, v.to_string());
            }
        }
        let Some(project) = project else {
            return tools;
        };
        let provider = self.language_provider(&project.language, ProviderRole::Toolchain);
        let companions = provider
            .as_ref()
            .map(|p| p.toolchain_tools())
            .unwrap_or_default();
        let selected = self.selection_tool_of(project);
        // The programs that come with `path`, the toolchain in use: they are
        // of one version only if they are taken from one place.
        let with_companions = |tools: &mut ResolvedTools, path: &Path, why: &str| {
            for other in companions {
                let own = path.with_file_name(format!("{other}{}", std::env::consts::EXE_SUFFIX));
                if self.tool_selection(project, other).is_none() && own.is_file() {
                    tools.prefer(other, own, why.to_owned());
                }
            }
        };
        // The project's own requirements (013B), when they have been read.
        if let Some(read) = self.requirements_read(&project.id) {
            for requirement in &read.requirements {
                let selection = self.tool_selection(project, &requirement.tool);
                let resolution = resolve(requirement, snapshot, selection.as_deref());
                if let Some(chosen) = resolution.chosen() {
                    if selected == Some(chosen.tool.as_str()) {
                        let why = format!("comes with the {} of this project", chosen.tool);
                        with_companions(&mut tools, &chosen.executable, &why);
                    }
                    tools.prefer(
                        &chosen.tool,
                        chosen.executable.clone(),
                        format!("chosen for this project: {}", resolution.explanation),
                    );
                }
            }
        }
        // The project's toolchain, chosen or its own, comes before what a
        // requirement alone resolves to: providers, tasks and home
        // variables all follow one choice (P4-037).
        if let Some(tool) = selected
            && let Some(path) = self.effective_toolchain(project)
        {
            let why = match project.toolchain {
                Some(_) => "chosen for this project",
                None => "the project's own environment",
            };
            with_companions(&mut tools, &path, &format!("comes with the {tool} {why}"));
            // Which one it is, where discovery knows it.
            let known = snapshot
                .installations
                .iter()
                .find(|i| i.tool == tool && i.executable == path);
            let label = known.map_or(why.to_owned(), |i| format!("{}, {why}", label_of(i)));
            tools.prefer(tool, path, label);
        }
        tools
    }

    /// The environment a task of `project` (or a custom task, with
    /// `None`) gets: the folders of the resolved tools of its ecosystems
    /// in front of the launch environment's `PATH`. Nothing runs.
    pub fn task_environment(&self, project: Option<&ProjectDescriptor>) -> TaskEnvironment {
        let mut env = TaskEnvironment::default();
        let mut seen = BTreeSet::new();
        if let Some(project) = project {
            let ecosystems = self.ecosystems_of(project.language.as_str());
            let (snapshot, quick) = self.snapshot_for(&ecosystems);
            env.quick = quick;
            let tools = self.tools_from(&snapshot, Some(project));
            let mut ids: Vec<&str> = snapshot
                .installations
                .iter()
                .filter(|i| ecosystems.contains(&i.ecosystem))
                .map(|i| i.tool.as_str())
                .collect();
            ids.dedup();
            // The project's toolchain first, with the folders activating it
            // would add; its activation scripts are not run.
            if let Some(tool) = self.selection_tool_of(project)
                && let Some(chosen) = self.effective_toolchain(project)
            {
                let own = chosen.parent().map(Path::to_path_buf);
                let more = self
                    .language_provider(&project.language, ProviderRole::Toolchain)
                    .map(|p| p.toolchain_folders(&chosen))
                    .unwrap_or_default();
                for dir in own.into_iter().chain(more).take(MAX_TOOL_DIRS) {
                    if seen.insert(dir.clone()) {
                        env.tool_dirs.push((tool.to_owned(), dir));
                    }
                }
            }
            if let Some(provider) = self.language_provider(&project.language, ProviderRole::Tasks) {
                for (variable, tool) in provider.task_home_variables().iter().take(MAX_TOOL_DIRS) {
                    if let Some(home) = tools.get(tool).and_then(tool_home) {
                        env.homes.push(((*variable).to_owned(), home));
                    }
                }
            }
            for id in ids {
                if env.tool_dirs.len() >= MAX_TOOL_DIRS {
                    break;
                }
                let Some(dir) = tools.get(id).and_then(Path::parent) else {
                    continue;
                };
                if seen.insert(dir.to_path_buf()) {
                    env.tool_dirs.push((id.to_owned(), dir.to_path_buf()));
                }
            }
        }
        env.path = env.tool_dirs.iter().map(|(_, d)| d.clone()).collect();
        for dir in &self.launch_environment().path {
            if seen.insert(dir.clone()) {
                env.path.push(dir.clone());
            }
        }
        env
    }

    /// One of a server's own runtimes, resolved as an IDE-side service
    /// requirement; `None` when no probe knows the tool.
    fn resolve_runtime(&self, runtime: &str) -> Option<ide_toolchains::requirements::Resolution> {
        let (tool, constraint) = runtime_requirement(runtime);
        let ecosystems: Vec<String> = super::tool_discovery::all_probes()
            .iter()
            .filter(|p| p.set.tools.iter().any(|t| t.id == tool))
            .map(|p| p.ecosystem().to_owned())
            .collect();
        if ecosystems.is_empty() {
            return None;
        }
        let (snapshot, _) = self.snapshot_for(&ecosystems);
        let requirement = Requirement {
            tool: tool.to_owned(),
            role: Role::Service,
            constraint,
            source: RequirementSource::service("language server runtime"),
            architecture: None,
            components: Vec::new(),
        };
        Some(resolve(&requirement, &snapshot, None))
    }

    /// What `server` needs to run and this machine lacks, as a sentence.
    pub(crate) fn server_runtime_gap(
        &self,
        server: &ide_languages::lsp::ServerConfig,
    ) -> Option<String> {
        let mut gaps = Vec::new();
        for runtime in server.runtimes.iter().take(MAX_TOOL_DIRS) {
            let Some(resolution) = self.resolve_runtime(runtime) else {
                continue;
            };
            if resolution.chosen().is_some() {
                continue;
            }
            let (tool, constraint) = runtime_requirement(runtime);
            let found: Vec<String> = resolution
                .nearest
                .iter()
                .filter_map(|i| i.version.clone())
                .collect();
            let found = if found.is_empty() {
                "none was found".to_owned()
            } else {
                format!("only {} was found", found.join(" and "))
            };
            gaps.push(format!(
                "{} needs {tool} {} to run, whatever the project uses, and {found}.",
                server.id,
                constraint.describe()
            ));
        }
        (!gaps.is_empty()).then(|| gaps.join(" "))
    }

    /// The environment a language server gets for the runtimes it needs
    /// ([`ServerConfig::runtimes`](ide_languages::lsp::ServerConfig)):
    /// each resolved through the toolchain service as an IDE-side service
    /// requirement, independent of every project's choice. `PATH` has the
    /// runtimes' folders in front of the launch environment's (also when
    /// none is found: the server then reports the runtime missing rather
    /// than finding one the service did not choose). No runtimes: empty.
    pub fn server_runtime_environment(&self, runtimes: &[String]) -> Vec<(String, String)> {
        let mut path: Vec<PathBuf> = Vec::new();
        let mut env: Vec<(String, String)> = Vec::new();
        for runtime in runtimes.iter().take(MAX_TOOL_DIRS) {
            let Some(resolution) = self.resolve_runtime(runtime) else {
                continue;
            };
            let Some(variables) = self.service_environment(&resolution) else {
                continue;
            };
            for (name, value) in variables {
                if name == "PATH" {
                    let dir = PathBuf::from(value);
                    if !path.contains(&dir) {
                        path.push(dir);
                    }
                } else if !env.iter().any(|(n, _)| *n == name) {
                    env.push((name, value));
                }
            }
        }
        if runtimes.is_empty() {
            return env;
        }
        for dir in &self.launch_environment().path {
            if !path.contains(dir) {
                path.push(dir.clone());
            }
        }
        if let Ok(value) = std::env::join_paths(&path) {
            env.insert(0, ("PATH".to_owned(), value.to_string_lossy().into_owned()));
        }
        env
    }
}

impl Ide {
    /// Resolve a run configuration's toolchain requirement (`tool` or
    /// `tool>=version`, Phase 3 018) through the shared toolchain service:
    /// the installation chosen (described) and the variables that put it
    /// first (`PATH` holds only its folder; the caller prepends it).
    /// Nothing runs: the discovery snapshot or a quick one is used.
    pub fn run_toolchain(
        &self,
        requirement: &str,
    ) -> Result<(String, Vec<(String, String)>), String> {
        let (tool, constraint) = runtime_requirement(requirement);
        let (chosen, variables) =
            self.resolve_service_tool(tool, constraint, "run configuration")?;
        let described = format!(
            "{} {} ({})",
            chosen.tool,
            chosen.version.as_deref().unwrap_or("unknown version"),
            chosen.executable.display()
        );
        Ok((described, variables))
    }

    /// Resolve a tool the IDE runs as a service (for example a decompiler)
    /// through the probes, overrides and selection, with the environment
    /// its toolchain needs.
    pub(crate) fn resolve_service_tool(
        &self,
        tool: &str,
        constraint: Constraint,
        purpose: &str,
    ) -> Result<(ide_toolchains::Installation, Vec<(String, String)>), String> {
        let ecosystems = ecosystems_of(tool)?;
        let (snapshot, _) = self.snapshot_for(&ecosystems);
        self.choose_service_tool(tool, constraint, purpose, &snapshot)
    }

    /// Like [`Self::resolve_service_tool`], for a program that acts with a
    /// permission no folder can give (a service connection, ADR 0068):
    /// neither a program inside an open folder nor one that a folder's
    /// override file names is used, trusted or not. The person's own
    /// override still counts.
    pub(crate) fn resolve_tool_outside_folders(
        &self,
        tool: &str,
        purpose: &str,
    ) -> Result<(ide_toolchains::Installation, Vec<(String, String)>), String> {
        let ecosystems = ecosystems_of(tool)?;
        let folders: Vec<PathBuf> = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
        let from_a_folder = |i: &ide_toolchains::Installation| {
            matches!(
                i.origin,
                Origin::Override(OverrideScope::Project | OverrideScope::Workspace)
            ) || lies_in(&i.executable, &folders)
        };
        let (mut snapshot, _) = self.snapshot_for(&ecosystems);
        if snapshot.of(tool).iter().any(from_a_folder) {
            // What such an entry hides (the same program under its own
            // name, for example) is only found without it.
            let mut own = self.quick_discovery(&ecosystems, &folders);
            own.installations.retain(|i| !from_a_folder(i));
            snapshot = Arc::new(own);
        }
        self.choose_service_tool(tool, Constraint::Any, purpose, &snapshot)
    }

    /// The program of [`Self::resolve_tool_outside_folders`].
    #[cfg(any(test, feature = "testing"))]
    pub fn tool_outside_folders_for_test(&self, tool: &str) -> Result<PathBuf, String> {
        self.resolve_tool_outside_folders(tool, "a test")
            .map(|(chosen, _)| chosen.executable)
    }

    fn choose_service_tool(
        &self,
        tool: &str,
        constraint: Constraint,
        purpose: &str,
        snapshot: &Snapshot,
    ) -> Result<(ide_toolchains::Installation, Vec<(String, String)>), String> {
        let requirement = Requirement {
            tool: tool.to_owned(),
            role: Role::Service,
            constraint,
            source: RequirementSource::service(purpose),
            architecture: None,
            components: Vec::new(),
        };
        let resolution = resolve(&requirement, snapshot, None);
        let chosen = resolution
            .chosen()
            .cloned()
            .ok_or_else(|| resolution.explanation.clone())?;
        let variables = self.service_environment(&resolution).unwrap_or_default();
        Ok((chosen, variables))
    }

    /// Every tool id the probes describe, with its ecosystem, for setting
    /// an override (bounded by the bundled probe sets).
    pub fn known_tools(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = super::tool_discovery::all_probes()
            .iter()
            .flat_map(|p| {
                p.set
                    .tools
                    .iter()
                    .map(|t| (t.id.clone(), p.ecosystem().to_owned()))
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The ecosystems whose probes know `tool`.
fn ecosystems_of(tool: &str) -> Result<Vec<String>, String> {
    let ecosystems: Vec<String> = super::tool_discovery::all_probes()
        .iter()
        .filter(|p| p.set.tools.iter().any(|t| t.id == tool))
        .map(|p| p.ecosystem().to_owned())
        .collect();
    if ecosystems.is_empty() {
        return Err(format!("no toolchain probe knows the tool `{tool}`"));
    }
    Ok(ecosystems)
}

/// Whether `path`, as named or with its links followed, is inside one of
/// `folders`.
fn lies_in(path: &Path, folders: &[PathBuf]) -> bool {
    let real = crate::workspace::canonicalize(path).ok();
    folders
        .iter()
        .any(|f| path.starts_with(f) || real.as_ref().is_some_and(|r| r.starts_with(f)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tool home is a plain path on Windows (no `\\?\` prefix), which
    /// `mvn.cmd` and `gradle.bat` need in `JAVA_HOME`.
    #[test]
    fn a_tool_home_is_a_plain_path() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("jdk").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let java = bin.join(format!("java{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&java, "").unwrap();
        let home = tool_home(&java).unwrap();
        assert!(
            !home.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            home.display()
        );
        assert!(home.ends_with("jdk"), "{}", home.display());
    }

    #[test]
    fn a_server_runtime_may_carry_a_minimum_version() {
        let (tool, constraint) = runtime_requirement("java>=25");
        assert_eq!(tool, "java");
        assert!(constraint.admits(Some("25.0.1")) && !constraint.admits(Some("21.0.9")));
        let (tool, constraint) = runtime_requirement("node");
        assert_eq!((tool, constraint), ("node", Constraint::Any));
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_home_follows_links_to_the_installation() {
        let dir = tempfile::tempdir().unwrap();
        let jdk = dir.path().join("jdk-21");
        std::fs::create_dir_all(jdk.join("bin")).unwrap();
        std::fs::write(jdk.join("bin/java"), "").unwrap();
        std::fs::create_dir_all(dir.path().join("usr/bin")).unwrap();
        std::os::unix::fs::symlink(jdk.join("bin/java"), dir.path().join("usr/bin/java")).unwrap();
        assert_eq!(
            tool_home(&dir.path().join("usr/bin/java")),
            Some(std::fs::canonicalize(&jdk).unwrap())
        );
    }
}
