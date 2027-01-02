//! Python providers: projects and packages, interpreter selection,
//! interpreter tasks (run a package, pytest, unittest) with structured
//! results, Pyright settings and the debugpy launch plan.
//!
//! Nothing here runs Python to discover anything. Projects come from
//! `pyproject.toml`/`setup.py`/`setup.cfg` and package folders; virtual
//! environments are recognised by their files (`pyvenv.cfg`, the
//! interpreter, `site-packages`), and their version is read from
//! `pyvenv.cfg`. An environment inside the workspace is used only after the
//! user selects it, because running it runs workspace files.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::environments;
use crate::read_small_toml;
use ide_language_api::prelude::{
    CancelToken, DebugConfig, DebugRequest, Invocation, LanguageId, LanguageProvider, LaunchPlan,
    OutputParser, OutputStream, ParsedItem, ProjectDescriptor, ProjectTarget, ProviderError,
    ProviderId, ProviderRole, ResolvedTools, RootMarker, TargetKind, TaskAction, TaskDescriptor,
    TaskDiagnostic, TaskPlan, TaskSeverity, TestOutcome, TestResult, ToolchainCandidate,
    ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};

/// Conventional environment folders, in order of preference.
pub(crate) const VENV_DIRS: &[&str] = &[".venv", "venv", "env"];
/// Largest JUnit XML read.
pub(crate) const MAX_JUNIT: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_XML_NODES: u32 = 500_000;
/// Largest `pyvenv.cfg` read.
const MAX_CFG: u64 = 64 * 1024;
const MAX_TASKS: usize = 100;
/// Dependencies listed in a package's facts at most.
const MAX_DEPENDENCY_FACTS: usize = 32;
/// Lock files of Python project managers, shown in the package's facts.
const LOCK_FILES: &[&str] = &[
    "uv.lock",
    "poetry.lock",
    "pdm.lock",
    "Pipfile.lock",
    "pylock.toml",
];

pub(crate) fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

/// The program name used when no interpreter is selected.
pub(crate) fn default_python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

// ---- projects -----------------------------------------------------------------

const PYTHON_MARKERS: &[RootMarker] = &[
    RootMarker::File("pyproject.toml"),
    RootMarker::File("setup.py"),
    RootMarker::File("setup.cfg"),
];

#[derive(Debug)]
pub(crate) struct PythonProjects {
    id: ProviderId,
}

impl PythonProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.python/project"),
        }
    }
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() {
        rest.to_owned()
    } else if rest.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir}/{rest}")
    }
}

/// A project's targets: the distribution, import packages (flat or `src`
/// layout), runnable packages (with `__main__.py`) and the test folder.
fn python_targets(root: &Path, dir: &str, files: &HashSet<&str>) -> Vec<ProjectTarget> {
    let mut targets = Vec::new();
    let manifest = read_small_toml(&root.join(join(dir, "pyproject.toml")));
    let mut unresolved = Vec::new();
    if let Some(table) = &manifest {
        // `[project]`, else Poetry's own `[tool.poetry]` (Poetry 1).
        let project = table.get("project");
        let poetry = table.get("tool").and_then(|t| t.get("poetry"));
        let text = |key: &str| {
            project
                .and_then(|p| p.get(key))
                .or_else(|| poetry.and_then(|p| p.get(key)))
                .and_then(toml::Value::as_str)
        };
        if let Some(name) = text("name") {
            let mut facts: Vec<String> = Vec::new();
            if let Some(requires) = project
                .and_then(|p| p.get("requires-python"))
                .and_then(toml::Value::as_str)
            {
                facts.push(format!("python{requires}"));
            }
            if let Some(version) = text("version") {
                facts.push(format!("version {version}"));
            }
            if let Some(backend) = table
                .get("build-system")
                .and_then(|b| b.get("build-backend"))
                .and_then(toml::Value::as_str)
            {
                facts.push(format!("backend {backend}"));
            }
            for lock in LOCK_FILES {
                if files.contains(join(dir, lock).as_str()) {
                    facts.push(format!("lock {lock}"));
                }
            }
            let dependencies = project
                .and_then(|p| p.get("dependencies"))
                .and_then(toml::Value::as_array)
                .map(|deps| {
                    deps.iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .or_else(|| {
                    // Poetry 1: `[tool.poetry.dependencies]`, Python itself
                    // aside.
                    poetry
                        .and_then(|p| p.get("dependencies"))
                        .and_then(toml::Value::as_table)
                        .map(|deps| deps.keys().filter(|k| *k != "python").cloned().collect())
                })
                .unwrap_or_default();
            let shown = dependencies.len().min(MAX_DEPENDENCY_FACTS);
            facts.extend(dependencies[..shown].iter().map(|d| format!("depends {d}")));
            if dependencies.len() > shown {
                facts.push(format!("depends on {} more", dependencies.len() - shown));
            }
            targets.push(ProjectTarget {
                name: name.to_owned(),
                kind: TargetKind::Package,
                package: Some(".".into()),
                frameworks: facts,
                ..Default::default()
            });
        }
        if table
            .get("project")
            .and_then(|p| p.get("dynamic"))
            .and_then(toml::Value::as_array)
            .is_some_and(|d| !d.is_empty())
        {
            unresolved.push("some project metadata is computed by the build backend".into());
        }
    } else if files.contains(join(dir, "setup.py").as_str()) {
        unresolved.push("setup.py is never run, so its metadata is unknown".into());
    }
    // Import packages: folders with __init__.py directly under the project
    // or under src/.
    let mut packages: BTreeSet<(String, String)> = BTreeSet::new();
    for base in ["", "src"] {
        let prefix = join(dir, base);
        let prefix = if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix}/")
        };
        for file in files.iter().filter_map(|f| f.strip_prefix(prefix.as_str())) {
            if let Some((name, "__init__.py")) = file.split_once('/')
                && !matches!(name, "tests" | "test")
                && !name.starts_with('.')
            {
                packages.insert((name.to_owned(), join(base, name)));
            }
        }
    }
    for (name, rel) in &packages {
        let runnable = files.contains(join(dir, &format!("{rel}/__main__.py")).as_str());
        targets.push(ProjectTarget {
            name: name.clone(),
            kind: if runnable {
                TargetKind::Binary
            } else {
                TargetKind::Library
            },
            package: Some(rel.clone()),
            ..Default::default()
        });
    }
    let has_tests = ["tests", "test"].iter().find(|t| {
        let prefix = format!("{}/", join(dir, t));
        files.iter().any(|f| {
            f.strip_prefix(prefix.as_str()).is_some_and(|rest| {
                let file = rest.rsplit('/').next().unwrap_or(rest);
                file.ends_with(".py") && (file.starts_with("test_") || file.ends_with("_test.py"))
            })
        })
    });
    if let Some(folder) = has_tests {
        targets.push(ProjectTarget {
            name: (*folder).to_owned(),
            kind: TargetKind::Test,
            package: Some((*folder).to_owned()),
            ..Default::default()
        });
    }
    if let Some(first) = targets
        .first_mut()
        .filter(|t| t.kind == TargetKind::Package)
    {
        first.unresolved = unresolved;
    } else if !unresolved.is_empty() {
        // No [project] table: the distribution still exists (setup.py or a
        // dynamic backend), so it is listed first with what is unknown.
        targets.insert(
            0,
            ProjectTarget {
                name: dir
                    .rsplit('/')
                    .next()
                    .filter(|n| !n.is_empty())
                    .unwrap_or(".")
                    .to_owned(),
                kind: TargetKind::Package,
                package: Some(".".into()),
                unresolved,
                ..Default::default()
            },
        );
    }
    targets
}

impl LanguageProvider for PythonProjects {
    fn steps(&self) -> Option<&'static dyn ide_language_api::steps::StepReader> {
        Some(&crate::steps::Behave)
    }

    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![std::sync::Arc::new(crate::config_keys::DjangoSettings)]
    }
    fn framework_modules(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::frameworks::FrameworkModule>> {
        crate::frameworks::modules()
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        PYTHON_MARKERS
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[
            RootMarker::File("pyproject.toml"),
            RootMarker::File("setup.py"),
            RootMarker::File("setup.cfg"),
            RootMarker::File("requirements.txt"),
            RootMarker::File("Pipfile"),
            RootMarker::File("manage.py"),
        ]
    }
    fn evaluation_consent(&self, project: &ProjectDescriptor) -> Option<String> {
        crate::project_facts::consent(project)
    }
    fn evaluation_step(
        &self,
        project: &ProjectDescriptor,
        done: &[ide_language_api::project_model::EvaluationOutput],
    ) -> Result<Option<ide_language_api::project_model::EvaluationStep>, ProviderError> {
        Ok(crate::project_facts::next_step(project, done))
    }
    fn read_evaluation(
        &self,
        project: &ProjectDescriptor,
        outputs: &[ide_language_api::project_model::EvaluationOutput],
    ) -> Result<ide_language_api::project_model::EvaluatedModel, ProviderError> {
        crate::project_facts::read_evaluation(project, outputs).map_err(ProviderError::Invalid)
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        cancel: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let files: HashSet<&str> = snapshot.files().map(|e| e.path.as_str()).collect();
        let mut dirs = BTreeSet::new();
        for entry in snapshot.files() {
            cancel.check()?;
            if PYTHON_MARKERS.iter().any(|m| m.matches(entry.file_name())) {
                dirs.insert(entry.folder().to_owned());
            }
        }
        // Django's `manage.py` and pipenv's file mark a project where no
        // folder above it is one already.
        let inside = |dir: &str, d: &String| {
            d.is_empty()
                || dir
                    .strip_prefix(d.as_str())
                    .is_some_and(|r| r.is_empty() || r.starts_with('/'))
        };
        let mut more = BTreeSet::new();
        for entry in snapshot.files() {
            if matches!(entry.file_name(), "manage.py" | "Pipfile") {
                more.insert(entry.folder().to_owned());
            }
        }
        // Packages alone say little in a subfolder (documentation has them
        // too): only beside the workspace's own Python files.
        let code = |f: &&str| f.ends_with(".py") && f.matches('/').count() <= 1;
        if files.contains("requirements.txt") && files.iter().any(code) {
            more.insert(String::new());
        }
        for dir in more {
            if !dirs.iter().any(|d| inside(&dir, d)) {
                dirs.insert(dir);
            }
        }
        Ok(dirs
            .into_iter()
            .map(|dir| ProjectDescriptor {
                id: format!("{}#{}", self.id, if dir.is_empty() { "." } else { &dir }),
                provider: self.id.clone(),
                root: snapshot.absolute(&dir),
                language: LanguageId::new("python"),
                model: {
                    let prefix = if dir.is_empty() {
                        String::new()
                    } else {
                        format!("{dir}/")
                    };
                    let own: Vec<&str> = files
                        .iter()
                        .filter_map(|f| f.strip_prefix(prefix.as_str()))
                        .collect();
                    crate::project_facts::static_facts(
                        &snapshot.absolute(&dir),
                        &snapshot.root,
                        &own,
                    )
                },
                toolchain: None,
                targets: python_targets(&snapshot.root, &dir, &files),
            })
            .collect())
    }
}

// ---- interpreters ---------------------------------------------------------------

/// What the files of a virtual environment say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Venv {
    pub dir: PathBuf,
    pub python: PathBuf,
    pub version: Option<String>,
    pub problem: Option<String>,
}

fn venv_python(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("Scripts").join("python.exe")
    } else {
        dir.join("bin").join("python")
    }
}

fn read_cfg(dir: &Path) -> Option<BTreeMap<String, String>> {
    let path = dir.join("pyvenv.cfg");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CFG {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
            .collect(),
    )
}

/// The environment whose interpreter is `python`, if it is one.
pub(crate) fn venv_of(python: &Path) -> Option<PathBuf> {
    let dir = python.parent()?.parent()?;
    dir.join("pyvenv.cfg").is_file().then(|| dir.to_path_buf())
}

/// Inspect `dir` as a virtual environment without running it.
pub(crate) fn inspect_venv(dir: &Path) -> Option<Venv> {
    let cfg = read_cfg(dir)?;
    let python = venv_python(dir);
    let version = cfg
        .get("version_info")
        .or_else(|| cfg.get("version"))
        .cloned();
    let problem = if !python.exists() {
        Some(format!("{} is missing", python.display()))
    } else if std::fs::canonicalize(&python).is_err() {
        Some(format!(
            "{} points to an interpreter that no longer exists",
            python.display()
        ))
    } else {
        cfg.get("home")
            .filter(|home| !Path::new(home).is_dir())
            .map(|home| {
                format!("its base interpreter folder {home} is gone; recreate the environment")
            })
    };
    Some(Venv {
        dir: dir.to_path_buf(),
        python,
        version,
        problem,
    })
}

/// Whether `module` is installed in the environment (a package folder or
/// module file in its `site-packages`). `None` when it cannot be told
/// without running Python (not an environment).
pub(crate) fn venv_has(venv: &Path, module: &str) -> Option<bool> {
    let lib = if cfg!(windows) {
        venv.join("Lib")
    } else {
        venv.join("lib")
    };
    let mut site_dirs = Vec::new();
    if cfg!(windows) {
        site_dirs.push(lib.join("site-packages"));
    } else {
        for entry in std::fs::read_dir(&lib).ok()?.flatten().take(16) {
            if entry.file_name().to_string_lossy().starts_with("python") {
                site_dirs.push(entry.path().join("site-packages"));
            }
        }
    }
    let found = site_dirs
        .iter()
        .any(|site| site.join(module).is_dir() || site.join(format!("{module}.py")).is_file());
    // An environment that also sees the base interpreter's packages may
    // have the module there; that is not known without running it.
    let shares_base = std::fs::read_to_string(venv.join("pyvenv.cfg")).is_ok_and(|cfg| {
        cfg.lines().any(|l| {
            l.split_once('=').is_some_and(|(k, v)| {
                k.trim() == "include-system-site-packages" && v.trim() == "true"
            })
        })
    });
    if !found && shares_base {
        return None;
    }
    Some(found)
}

#[derive(Debug)]
pub(crate) struct PythonToolchain {
    id: ProviderId,
}

impl PythonToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.python/toolchain"),
        }
    }
}

/// The project name Poetry uses, when the project uses Poetry (a
/// `[tool.poetry]` table or a `poetry.lock`).
fn poetry_project(root: &Path) -> Option<String> {
    let table = read_small_toml(&root.join("pyproject.toml"))?;
    let poetry = table.get("tool").and_then(|t| t.get("poetry"));
    if poetry.is_none() && !root.join("poetry.lock").is_file() {
        return None;
    }
    table
        .get("project")
        .and_then(|p| p.get("name"))
        .or_else(|| poetry.and_then(|p| p.get("name")))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
}

/// Lexically absolute, without resolving links (a venv's `python` is a
/// link to the base interpreter, and resolving it would leave the venv).
fn absolute(path: &Path, base: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

impl LanguageProvider for PythonToolchain {
    fn selection_tool(&self) -> Option<&'static str> {
        Some("python")
    }

    fn default_toolchain(&self, project: &ProjectDescriptor) -> Option<PathBuf> {
        crate::project_facts::own_environment(&project.root)
    }

    fn toolchain_folders(&self, toolchain: &Path) -> Vec<PathBuf> {
        environments::activated_folders(toolchain)
    }

    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }

    fn toolchain_candidates(
        &self,
        project: &ProjectDescriptor,
        tools: &ResolvedTools,
    ) -> Vec<ide_language_api::prelude::ToolchainCandidate> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for dir in project.root.ancestors().take(3) {
            for name in VENV_DIRS {
                if let Some(venv) = inspect_venv(&dir.join(name))
                    && seen.insert(venv.python.clone())
                {
                    let where_ = dir
                        .strip_prefix(&project.root)
                        .ok()
                        .filter(|d| d.as_os_str().is_empty())
                        .map_or_else(|| venv.dir.display().to_string(), |_| (*name).to_owned());
                    out.push(ToolchainCandidate {
                        label: match &venv.version {
                            Some(v) => format!("{where_} (Python {v})"),
                            None => where_,
                        },
                        path: venv.python,
                        problem: venv.problem,
                    });
                }
            }
        }
        // Environments outside the project that its files name.
        let mut named = |venv: Venv, label: String, out: &mut Vec<ToolchainCandidate>| {
            if seen.insert(venv.python.clone()) {
                out.push(ToolchainCandidate {
                    label: match &venv.version {
                        Some(v) => format!("{label} (Python {v})"),
                        None => label,
                    },
                    path: venv.python,
                    problem: venv.problem,
                });
            }
        };
        if let Some(venv) = environments::uv_project_env(&project.root) {
            named(venv, "UV_PROJECT_ENVIRONMENT".into(), &mut out);
        }
        if let Some(name) = poetry_project(&project.root) {
            for venv in environments::poetry_envs(
                &name,
                &project.root,
                &environments::poetry_virtualenv_dirs(),
            ) {
                let label = venv
                    .dir
                    .file_name()
                    .map_or_else(String::new, |n| format!("Poetry {}", n.to_string_lossy()));
                named(venv, label, &mut out);
            }
        }
        if let Some(name) = environments::conda_env_name(&project.root) {
            for tool in tools.all("python") {
                if environments::is_conda_env(&tool.path, &name) && seen.insert(tool.path.clone()) {
                    out.push(ToolchainCandidate {
                        label: format!("conda {name} (environment.yml)"),
                        path: tool.path.clone(),
                        problem: None,
                    });
                }
            }
        }
        for tool in tools.all("python") {
            if seen.insert(tool.path.clone()) {
                let name = tool
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push(ToolchainCandidate {
                    label: format!("{name} ({})", tool.label),
                    path: tool.path.clone(),
                    problem: None,
                });
            }
        }
        out
    }

    fn validate_toolchain(
        &self,
        project: &ProjectDescriptor,
        path: &Path,
    ) -> Result<PathBuf, ProviderError> {
        let path = absolute(path, &project.root);
        let canonical = std::fs::canonicalize(&path).map_err(|e| {
            ProviderError::Invalid(format!("{} cannot be used: {e}", path.display()))
        })?;
        if !canonical.is_file() {
            return Err(ProviderError::Invalid(format!(
                "{} is not a program",
                path.display()
            )));
        }
        let name = canonical
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !name.starts_with("python") && !name.starts_with("pypy") {
            return Err(ProviderError::Invalid(format!(
                "{} does not look like a Python interpreter",
                path.display()
            )));
        }
        if let Some(problem) = venv_of(&path)
            .and_then(|v| inspect_venv(&v))
            .and_then(|v| v.problem)
        {
            return Err(ProviderError::Invalid(format!(
                "the environment is broken: {problem}"
            )));
        }
        Ok(path)
    }

    fn discover_toolchain(
        &self,
        request: &ToolchainRequest,
        cancel: &CancelToken,
    ) -> Result<ToolchainStatus, ProviderError> {
        cancel.check()?;
        let project = request.project.as_ref();
        if let Some(selected) = project.and_then(|p| p.toolchain.clone()) {
            if std::fs::canonicalize(&selected).is_err() {
                return Ok(ToolchainStatus::Missing {
                    name: "python".into(),
                    guidance: format!(
                        "The selected interpreter {} no longer exists. Select another one; Sorite never creates environments or installs packages.",
                        selected.display()
                    ),
                });
            }
            let venv = venv_of(&selected).and_then(|v| inspect_venv(&v));
            if let Some(problem) = venv.as_ref().and_then(|v| v.problem.clone()) {
                return Ok(ToolchainStatus::Missing {
                    name: "python".into(),
                    guidance: format!("The selected environment is broken: {problem}."),
                });
            }
            return Ok(ToolchainStatus::Found {
                name: "python".into(),
                path: selected,
                version: Some(match venv.and_then(|v| v.version) {
                    Some(v) => format!("{v} (selected environment)"),
                    None => "selected".into(),
                }),
            });
        }
        // The project's own environment, which everything uses while the
        // person chose none.
        if let Some(own) = project.and_then(|p| crate::project_facts::own_environment(&p.root)) {
            let venv = venv_of(&own).and_then(|v| inspect_venv(&v));
            let name = venv
                .as_ref()
                .and_then(|v| v.dir.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let version = venv.and_then(|v| v.version);
            return Ok(ToolchainStatus::Found {
                name: "python".into(),
                path: own,
                version: Some(format!(
                    "{} (the project's {name} environment, not selected)",
                    version.as_deref().unwrap_or("of unknown version")
                )),
            });
        }
        let found = request.tools.get("python").map(Path::to_path_buf);
        let hint = project
            .and_then(|p| VENV_DIRS.iter().find_map(|d| inspect_venv(&p.root.join(d))))
            .and_then(|v| v.problem)
            .map(|why| format!(" The project's own environment cannot be used: {why}."))
            .unwrap_or_default();
        Ok(match found {
            Some(path) => ToolchainStatus::Found {
                name: "python".into(),
                path,
                version: Some(format!("found by discovery, not selected.{hint}")),
            },
            None => ToolchainStatus::Missing {
                name: "python".into(),
                guidance: format!(
                    "Python 3 was not found. Install it (https://www.python.org/downloads/) or select an interpreter.{hint} Sorite never creates environments or installs packages."
                ),
            },
        })
    }
}

// ---- semantic settings --------------------------------------------------------------

/// Pyright with the project's interpreter and import roots.
#[derive(Debug)]
pub(crate) struct PyrightSemantic {
    id: ProviderId,
}

impl PyrightSemantic {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.python/pyright"),
        }
    }
}

impl LanguageProvider for PyrightSemantic {
    fn refactorings(&self) -> &[ide_language_api::refactoring::RefactorEntry] {
        crate::refactorings::TABLE
    }
    fn inspections(&self) -> &[ide_language_api::inspections::InspectionFamily] {
        crate::inspections::FAMILIES
    }
    fn unused_code(&self) -> Option<&'static ide_language_api::inspections::UnusedCode> {
        Some(&crate::inspections::UNUSED)
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn semantic(&self) -> Result<ide_language_api::prelude::SemanticConfig, ProviderError> {
        use ide_language_api::{Capability, CapabilitySet};
        Ok(ide_language_api::prelude::SemanticConfig {
            server: crate::pyright(),
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Definition),
        })
    }
    fn check_whole_project(&self, server: &mut ide_language_api::ServerConfig) -> bool {
        let analysis = server
            .settings
            .as_mut()
            .and_then(|s| s.get_mut("python")?.get_mut("analysis")?.as_object_mut());
        let Some(analysis) = analysis else {
            return false;
        };
        analysis.insert("diagnosticMode".into(), "workspace".into());
        true
    }
    /// Pyright reads `python.pythonPath` and `python.analysis.*` through
    /// `workspace/configuration` (documented in its settings reference).
    fn server_settings(&self, project: &ProjectDescriptor) -> Option<Value> {
        let mut python = json!({
            "analysis": {
                "autoSearchPaths": true,
                "diagnosticMode": "openFilesOnly",
                "useLibraryCodeForTypes": true,
            }
        });
        if let Some(interpreter) = crate::dependencies::environment(project) {
            python["pythonPath"] = Value::from(interpreter.to_string_lossy().into_owned());
        }
        Some(json!({ "python": python }))
    }
}

// ---- tasks ----------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct PythonTasks {
    id: ProviderId,
}

impl PythonTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.python/tasks"),
        }
    }
}

static RESULTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn results_file() -> PathBuf {
    ide_language_api::support::private_temp_dir().join(format!(
        "sorite-junit-{}-{}.xml",
        std::process::id(),
        RESULTS.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Unbuffered output, no bytecode files written into the project, and the
/// `src` layout on the import path.
pub(crate) fn python_env(project: &ProjectDescriptor) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([
        ("PYTHONUNBUFFERED".to_owned(), "1".to_owned()),
        ("PYTHONDONTWRITEBYTECODE".to_owned(), "1".to_owned()),
    ]);
    if let Some(python) = crate::dependencies::environment(project) {
        env.extend(environments::activated_variables(&python));
    }
    let src = project.root.join("src");
    if project
        .targets
        .iter()
        .any(|t| t.package.as_deref().is_some_and(|p| p.starts_with("src/")))
    {
        env.insert("PYTHONPATH".into(), src.to_string_lossy().into_owned());
    }
    env
}

impl LanguageProvider for PythonTasks {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[
            ProviderRole::Tasks,
            ProviderRole::Tests,
            ProviderRole::Profiling,
        ]
    }
    fn profile(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::profiling::ProfileRequest,
    ) -> Result<ide_language_api::profiling::ProfilePlan, ProviderError> {
        crate::profiling::plan(project, request)
    }
    fn test_files(
        &self,
        project: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<ide_language_api::testing::TestFile> {
        crate::testing::test_files(project, snapshot)
    }
    fn discover_tests(
        &self,
        _project: &ProjectDescriptor,
        source: &ide_language_api::testing::TestSource,
    ) -> Vec<ide_language_api::testing::TestItem> {
        crate::testing::discover(source.path, source.context, source.text)
    }
    fn resolve_tests(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::testing::TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        crate::testing::plan(project, request)
    }
    fn agent_tests(
        &self,
        project: &ProjectDescriptor,
        request: Option<&ide_language_api::testing::TestRequest>,
        variables: &ide_language_api::build_definition::BuildVariables<'_>,
    ) -> Result<ide_language_api::build_definition::AgentTests, ProviderError> {
        crate::testing::agent_plan(project, request, variables)
    }
    fn debug_tests(
        &self,
        project: &ProjectDescriptor,
        selection: &ide_language_api::testing::TestSelection,
    ) -> Result<ide_language_api::testing::TestDebug, ProviderError> {
        crate::testing::debug_plan(project, selection)
    }
    fn coverage(
        &self,
        _project: &ProjectDescriptor,
        folder: &std::path::Path,
    ) -> Result<ide_language_api::testing::CoverageSetup, ProviderError> {
        Ok(crate::testing::coverage(folder))
    }
    /// No task reports analyser findings yet (Pyright and Ruff report through the language server).
    fn workspace_analysis_action(&self) -> Option<TaskAction> {
        None
    }

    fn tasks(&self, project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        let task = |id: String, label: String, target: Option<String>, action| TaskDescriptor {
            id,
            label,
            provider: self.id.clone(),
            project: project.id.clone(),
            target,
            action,
        };
        let mut tasks = Vec::new();
        for target in &project.targets {
            match target.kind {
                TargetKind::Binary => tasks.push(task(
                    format!("run:{}", target.name),
                    format!("python -m {}", target.name),
                    Some(target.name.clone()),
                    TaskAction::Run,
                )),
                TargetKind::Test => {
                    let folder = target.package.clone().unwrap_or_else(|| "tests".into());
                    tasks.push(task(
                        "test:pytest".into(),
                        format!("pytest {folder}"),
                        Some(folder.clone()),
                        TaskAction::Test,
                    ));
                    tasks.push(task(
                        "test:unittest".into(),
                        format!("unittest discover {folder}"),
                        Some(folder),
                        TaskAction::Test,
                    ));
                }
                _ => {}
            }
        }
        tasks.truncate(MAX_TASKS);
        Ok(tasks)
    }

    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let unknown = || ProviderError::Invalid(format!("unknown Python task `{}`", task.id));
        let program = crate::dependencies::interpreter(project);
        let test_folder = || {
            project
                .targets
                .iter()
                .find(|t| t.kind == TargetKind::Test)
                .and_then(|t| t.package.clone())
                .ok_or_else(unknown)
        };
        let (args, parser): (Vec<String>, PythonParser) = match task.id.split_once(':') {
            Some(("run", name)) => {
                if !project
                    .targets
                    .iter()
                    .any(|t| t.kind == TargetKind::Binary && t.name == name)
                {
                    return Err(unknown());
                }
                (vec!["-m".into(), name.into()], PythonParser::default())
            }
            // A run configuration's module (P4-026): any dotted module
            // name, listed or not, run from the project's folder.
            Some(("module", name)) => {
                if !ide_language_api::provider::DebugRequest::valid_module(name) {
                    return Err(ProviderError::Invalid(format!(
                        "`{name}` is not a Python module name"
                    )));
                }
                (vec!["-m".into(), name.into()], PythonParser::default())
            }
            Some(("test", "pytest")) => {
                let report = results_file();
                (
                    vec![
                        "-m".into(),
                        "pytest".into(),
                        test_folder()?,
                        format!("--junitxml={}", report.display()),
                        "-p".into(),
                        "no:cacheprovider".into(),
                        "-q".into(),
                    ],
                    PythonParser {
                        junit: Some(report),
                        ..PythonParser::default()
                    },
                )
            }
            Some(("test", "unittest")) => {
                let folder = test_folder()?;
                let mut args = vec![
                    "-m".into(),
                    "unittest".into(),
                    "discover".into(),
                    "-v".into(),
                    "-s".into(),
                    folder.clone(),
                ];
                // A test package is imported from the project root; a plain
                // folder (no __init__.py, as pytest allows) is its own top
                // level, or unittest refuses to import it.
                if project.root.join(&folder).join("__init__.py").is_file() {
                    args.extend(["-t".into(), ".".into()]);
                }
                (
                    args,
                    PythonParser {
                        unittest: true,
                        ..PythonParser::default()
                    },
                )
            }
            _ => return Err(unknown()),
        };
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program,
                args,
                cwd: project.root.clone(),
                env: python_env(project),
            },
            parser: Box::new(parser),
        })
    }
}

// ---- output parsing ---------------------------------------------------------------------

/// A failed test's message and innermost frame.
type FailureDetail = (Option<String>, Option<(PathBuf, u32)>);

/// Tracebacks (as problems), unittest's verbose lines, and pytest's JUnit
/// XML report.
#[derive(Debug, Default)]
pub struct PythonParser {
    /// pytest's report, read and removed at the end.
    junit: Option<PathBuf>,
    unittest: bool,
    /// The innermost `File "...", line N` of the traceback being read.
    frame: Option<(PathBuf, u32)>,
    in_traceback: bool,
    /// unittest: name → outcome, in order.
    results: Vec<(String, TestOutcome)>,
    /// unittest: failure section being read, and the details found.
    section: Option<String>,
    details: BTreeMap<String, FailureDetail>,
    /// A missing test runner.
    missing_module: Option<String>,
}

/// `  File "/path/x.py", line 12, in name`
pub(crate) fn traceback_frame(line: &str) -> Option<(PathBuf, u32)> {
    let rest = line.trim_start().strip_prefix("File \"")?;
    let (path, rest) = rest.split_once("\", line ")?;
    let number: u32 = rest
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    Some((PathBuf::from(path), number))
}

/// `test_name (module.Class.test_name) ... ok`
pub(crate) fn unittest_line(line: &str) -> Option<(String, TestOutcome)> {
    let (head, status) = line.rsplit_once(" ... ")?;
    let name = head
        .rsplit_once(" (")
        .and_then(|(_, inner)| inner.strip_suffix(')'))
        .unwrap_or(head)
        .trim();
    let outcome = match status.trim() {
        "ok" => TestOutcome::Passed,
        "FAIL" | "ERROR" | "unexpected success" => TestOutcome::Failed,
        s if s.starts_with("skipped") || s == "expected failure" => TestOutcome::Skipped,
        _ => return None,
    };
    Some((name.to_owned(), outcome))
}

impl OutputParser for PythonParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if line.contains("No module named pytest") {
            self.missing_module = Some("pytest".into());
        }
        if self.unittest {
            if let Some((name, outcome)) = unittest_line(line) {
                self.results.push((name, outcome));
                return;
            }
            for prefix in ["FAIL: ", "ERROR: "] {
                if let Some(rest) = line.strip_prefix(prefix) {
                    let name = rest
                        .rsplit_once(" (")
                        .and_then(|(_, inner)| inner.strip_suffix(')'))
                        .unwrap_or(rest)
                        .trim()
                        .to_owned();
                    self.section = Some(name);
                    self.frame = None;
                    return;
                }
            }
            if let Some(name) = self.section.clone() {
                if let Some(frame) = traceback_frame(line) {
                    self.frame = Some(frame);
                } else if !line.starts_with(' ')
                    && !line.starts_with("Traceback")
                    && !line.starts_with('-')
                    && !line.is_empty()
                {
                    // `AssertionError: 2 != 3` ends the section.
                    self.details
                        .insert(name, (Some(line.to_owned()), self.frame.take()));
                    self.section = None;
                }
                return;
            }
        }
        // An uncaught exception in a program.
        if line.starts_with("Traceback (most recent call last):") {
            self.in_traceback = true;
            self.frame = None;
        } else if self.in_traceback {
            if let Some(frame) = traceback_frame(line) {
                self.frame = Some(frame);
            } else if !line.starts_with(' ') && !line.is_empty() {
                self.in_traceback = false;
                if let Some((path, number)) = self.frame.take() {
                    out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                        source: None,
                        code: None,
                        path,
                        line: number,
                        column: None,
                        severity: TaskSeverity::Error,
                        message: line.to_owned(),
                    }));
                }
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        if let Some(module) = self.missing_module.take() {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: PathBuf::new(),
                line: 0,
                column: None,
                severity: TaskSeverity::Error,
                message: format!(
                    "{module} is not installed for the selected interpreter. Install it yourself (for example `python -m pip install {module}` in your environment) or use the unittest task; Sorite never installs packages."
                ),
            }));
        }
        for (name, outcome) in std::mem::take(&mut self.results) {
            let (message, location) = self.details.remove(&name).unwrap_or_default();
            out.push(ParsedItem::Test(TestResult {
                case: None,
                duration: None,
                details: None,
                name,
                outcome,
                message,
                location: if outcome == TestOutcome::Failed {
                    location
                } else {
                    None
                },
            }));
        }
        let Some(report) = self.junit.take() else {
            return;
        };
        let text = std::fs::symlink_metadata(&report)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_JUNIT)
            .and_then(|_| std::fs::read_to_string(&report).ok());
        if let Some(text) = text {
            match parse_junit(&text) {
                Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                Err(err) => out.push(ParsedItem::Malformed(format!("test report: {err}"))),
            }
        }
        if report.starts_with(std::env::temp_dir())
            && report
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("sorite-junit-"))
        {
            let _ = std::fs::remove_file(&report);
        }
    }
}

/// Results from a JUnit XML report (pytest's `--junitxml`), read without
/// DTDs.
pub(crate) fn parse_junit(text: &str) -> Result<Vec<TestResult>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for case in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        let name = match (case.attribute("classname"), case.attribute("name")) {
            (Some(class), Some(name)) if !class.is_empty() => format!("{class}.{name}"),
            (_, Some(name)) => name.to_owned(),
            _ => continue,
        };
        let child = |tag: &str| case.children().find(|n| n.has_tag_name(tag));
        let (outcome, detail) = if let Some(node) = child("failure").or_else(|| child("error")) {
            (TestOutcome::Failed, Some(node))
        } else if let Some(node) = child("skipped") {
            (TestOutcome::Skipped, Some(node))
        } else {
            (TestOutcome::Passed, None)
        };
        let message = detail
            .and_then(|n| {
                n.attribute("message")
                    .map(str::to_owned)
                    .or_else(|| n.text().map(str::to_owned))
            })
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        // pytest prints `path/test_x.py:12: AssertionError` in the body.
        let location = detail
            .filter(|_| outcome == TestOutcome::Failed)
            .and_then(|n| n.text())
            .and_then(|body| {
                body.lines().rev().find_map(|l| {
                    let (path, rest) = l.split_once(".py:")?;
                    let number: u32 = rest.split(':').next()?.trim().parse().ok()?;
                    Some((PathBuf::from(format!("{}.py", path.trim())), number))
                })
            });
        results.push(TestResult {
            case: None,
            duration: None,
            details: None,
            name,
            outcome,
            message,
            location,
        });
    }
    Ok(results)
}

// ---- debugging ----------------------------------------------------------------------------

/// The `src` folder above `program` when it belongs to a `src`-layout
/// project (`src` next to `pyproject.toml`, `setup.py` or `setup.cfg`) and
/// sits in a package below it.
pub(crate) fn src_layout_root(program: &Path) -> Option<PathBuf> {
    let src = program
        .ancestors()
        .skip(2)
        .take(8)
        .find(|dir| dir.file_name().is_some_and(|n| n == "src"))?;
    let project = src.parent()?;
    ["pyproject.toml", "setup.py", "setup.cfg"]
        .iter()
        .any(|m| project.join(m).is_file())
        .then(|| src.to_path_buf())
}

/// What a Python debug session runs.
enum Target {
    Program(PathBuf),
    Module(String),
}

#[derive(Debug)]
pub(crate) struct PythonDebug {
    id: ProviderId,
}

impl PythonDebug {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.python/debugpy"),
        }
    }

    /// debugpy attaching to a running process by id: the adapter injects
    /// its server into the process (which needs the operating system to
    /// let this user debug it), then talks to it over loopback. Or, for an
    /// endpoint (P4-026), to a program already listening with `python -m
    /// debugpy --listen`: the host passes loopback endpoints only.
    fn attach_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        config.check_attach_options()?;
        let target = match &config.request {
            DebugRequest::Attach { process_id } => json!({ "processId": process_id }),
            // `python -m debugpy --listen` runs debugpy's own adapter at
            // the endpoint: the host connects to it, nothing is started.
            DebugRequest::Connect { .. } => {
                return Ok(LaunchPlan {
                    adapter: Invocation {
                        program: PathBuf::new(),
                        args: Vec::new(),
                        cwd: PathBuf::new(),
                        env: BTreeMap::new(),
                    },
                    adapter_id: "debugpy".into(),
                    adapter_version: None,
                    request: config.request.clone(),
                    arguments: json!({
                        "name": config.name,
                        "type": "debugpy",
                        "request": "attach",
                        "justMyCode": true,
                    }),
                    cwd: PathBuf::new(),
                    locals_without_side_effects: false,
                    transport: ide_language_api::provider::AdapterTransport::Endpoint,
                });
            }
            _ => unreachable!("only attach comes here"),
        };
        let interpreter = config
            .toolchain
            .clone()
            .or_else(|| config.tools.get("python").map(Path::to_path_buf))
            .ok_or_else(|| {
                ProviderError::Failed("no Python interpreter is selected or found".into())
            })?;
        if let Some(venv) = venv_of(&interpreter)
            && venv_has(&venv, "debugpy") == Some(false)
        {
            return Err(ProviderError::Failed(
                "debugpy is not installed in the selected environment. Install it yourself (`python -m pip install debugpy`); Sorite never installs packages.".into(),
            ));
        }
        let cwd = interpreter
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        Ok(LaunchPlan {
            adapter: Invocation {
                program: interpreter,
                args: vec!["-m".into(), "debugpy.adapter".into()],
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "debugpy".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments: {
                let mut arguments = json!({
                    "name": config.name,
                    "type": "debugpy",
                    "request": "attach",
                    "justMyCode": true,
                });
                if let (Some(a), Some(t)) = (arguments.as_object_mut(), target.as_object()) {
                    a.extend(t.clone());
                }
                arguments
            },
            cwd,
            locals_without_side_effects: false,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

impl LanguageProvider for PythonDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }
    /// A Python source file runs as a program under the interpreter.
    fn debugs_single_files(&self) -> bool {
        true
    }
    /// A module of the selected interpreter (`python -m pytest …`), for
    /// debugging tests: the same launch as a program, by module name.
    fn debug_module_plan(
        &self,
        config: &DebugConfig,
        module: &str,
        args: &[String],
    ) -> Result<LaunchPlan, ProviderError> {
        if module.is_empty()
            || !module
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        {
            return Err(ProviderError::Invalid(format!(
                "{module} is not a module name"
            )));
        }
        let interpreter = config
            .toolchain
            .clone()
            .or_else(|| config.tools.get("python").map(Path::to_path_buf))
            .ok_or_else(|| {
                ProviderError::Failed("no Python interpreter is selected or found".into())
            })?;
        if let Some(venv) = venv_of(&interpreter)
            && venv_has(&venv, "debugpy") == Some(false)
        {
            return Err(ProviderError::Failed(
                "debugpy is not installed in the selected environment. Install it yourself (`python -m pip install debugpy`); Sorite never installs packages.".into(),
            ));
        }
        let cwd = config
            .cwd
            .clone()
            .ok_or_else(|| ProviderError::Invalid("a module runs in its project folder".into()))?;
        let mut arguments = json!({
            "name": config.name,
            "type": "debugpy",
            "request": "launch",
            "module": module,
            "args": args,
            "cwd": cwd,
            "python": [interpreter.clone()],
            "console": "internalConsole",
            "redirectOutput": true,
            "justMyCode": true,
            "showReturnValue": false,
            "env": config.env,
        });
        // A `src`-layout project imports its package from `src`, as its
        // tasks do.
        let src = cwd.join("src");
        if src.is_dir()
            && ["pyproject.toml", "setup.py", "setup.cfg"]
                .iter()
                .any(|m| cwd.join(m).is_file())
            && !config.env.contains_key("PYTHONPATH")
        {
            arguments["env"]["PYTHONPATH"] = json!(src);
        }
        if arguments["env"].as_object().is_some_and(|e| e.is_empty())
            && let Some(object) = arguments.as_object_mut()
        {
            object.remove("env");
        }
        Ok(LaunchPlan {
            adapter: Invocation {
                program: interpreter,
                args: vec!["-m".into(), "debugpy.adapter".into()],
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "debugpy".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            locals_without_side_effects: false,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
    /// debugpy's adapter speaking DAP over stdio (`python -m
    /// debugpy.adapter`), run by the selected interpreter. The adapter
    /// talks to the program it starts over a loopback connection only.
    fn task_query(&self) -> Option<ide_language_api::concurrency::TaskQuery> {
        Some(crate::tasks_query::query())
    }

    fn read_tasks(&self, answer: &str) -> Result<ide_language_api::concurrency::Tasks, String> {
        crate::tasks_query::read(answer)
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        // What runs: a script file, or a module by name (`python -m`,
        // contract 3.24) from the project's folder.
        let (target, args, src) = match &config.request {
            DebugRequest::Attach { .. } | DebugRequest::Connect { .. } => {
                return self.attach_plan(config);
            }
            DebugRequest::Page { .. } => return Err(DebugRequest::page_refused("Python")),
            DebugRequest::Launch { program, args } => {
                let script = program
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("py"));
                if !program.is_absolute() || !program.is_file() || !script {
                    return Err(ProviderError::Invalid(format!(
                        "{} is not a Python file",
                        program.display()
                    )));
                }
                (
                    Target::Program(program.clone()),
                    args.clone(),
                    src_layout_root(program),
                )
            }
            DebugRequest::Module { module, args } => {
                if !DebugRequest::valid_module(module) {
                    return Err(ProviderError::Invalid(format!(
                        "`{module}` is not a Python module name"
                    )));
                }
                let Some(cwd) = config.cwd.as_deref().filter(|c| c.is_absolute()) else {
                    return Err(ProviderError::Invalid(
                        "a module is started from its project's folder, and none was given".into(),
                    ));
                };
                // A `src`-layout package imports as tasks run it.
                let top = module.split('.').next().unwrap_or(module);
                let src = cwd.join("src");
                let src = (src.join(top).is_dir() || src.join(format!("{top}.py")).is_file())
                    .then_some(src);
                (Target::Module(module.clone()), args.clone(), src)
            }
        };
        let interpreter = config
            .toolchain
            .clone()
            .or_else(|| config.tools.get("python").map(Path::to_path_buf))
            .ok_or_else(|| {
                ProviderError::Failed("no Python interpreter is selected or found".into())
            })?;
        if let Some(venv) = venv_of(&interpreter)
            && venv_has(&venv, "debugpy") == Some(false)
        {
            return Err(ProviderError::Failed(
                "debugpy is not installed in the selected environment. Install it yourself (`python -m pip install debugpy`); Sorite never installs packages.".into(),
            ));
        }
        let cwd = config
            .cwd
            .clone()
            .or_else(|| match &target {
                Target::Program(p) => p.parent().map(Path::to_path_buf),
                Target::Module(_) => None,
            })
            .unwrap_or_default();
        // debugpy's documented launch configuration: output comes back as
        // protocol events, and only the user's code is stepped into.
        let mut arguments = json!({
            "name": config.name,
            "type": "debugpy",
            "request": "launch",
            "args": args,
            "cwd": cwd,
            "python": [interpreter.clone()],
            "console": "internalConsole",
            "redirectOutput": true,
            "justMyCode": true,
            "showReturnValue": false,
            "env": config.env,
        });
        match &target {
            Target::Program(p) => arguments["program"] = json!(p),
            Target::Module(m) => arguments["module"] = json!(m),
        }
        if let Some(src) = src {
            let mut path = src.to_string_lossy().into_owned();
            if let Some(existing) = std::env::var_os("PYTHONPATH").filter(|p| !p.is_empty()) {
                path.push(if cfg!(windows) { ';' } else { ':' });
                path.push_str(&existing.to_string_lossy());
            }
            // The configuration's own PYTHONPATH wins.
            if !config.env.contains_key("PYTHONPATH") {
                arguments["env"]["PYTHONPATH"] = json!(path);
            }
        }
        // No variables: leave the key out, as before contract 3.1.
        if arguments["env"].as_object().is_some_and(|e| e.is_empty())
            && let Some(object) = arguments.as_object_mut()
        {
            object.remove("env");
        }
        Ok(LaunchPlan {
            adapter: Invocation {
                program: interpreter,
                args: vec!["-m".into(), "debugpy.adapter".into()],
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "debugpy".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            // debugpy shows values with repr(), which can run program code.
            locals_without_side_effects: false,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

#[cfg(test)]
mod tests;
