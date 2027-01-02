//! Rust providers: Cargo projects, toolchain, Cargo tasks with JSON
//! diagnostics and test results, and the debug launch plan.
//!
//! Discovery is static: `Cargo.toml` files from the bounded snapshot,
//! read as TOML (at most 256 KiB each), plus Cargo's conventional target
//! files. Cargo is never run to discover anything; it runs only as a task
//! the user starts in a trusted folder.
//!
//! `cargo metadata` is not used at discovery: the static model already
//! gives members, targets, features, editions and build scripts (marked
//! partial), and metadata would run Cargo (reading `.cargo/config.toml`)
//! at discovery. It runs only when the person evaluates the project model
//! in a trusted folder ([`crate::project_facts`], P4-008).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::read_small_toml;
use ide_language_api::build_definition::{AgentBuild, AgentTests, BuildBlocked, BuildVariables};
use ide_language_api::prelude::{
    BuildArtifact, CancelToken, DebugConfig, DebugRequest, Invocation, LanguageId,
    LanguageProvider, LaunchPlan, OutputParser, OutputStream, ParsedItem, ProjectDescriptor,
    ProjectTarget, ProviderError, ProviderId, ProviderRole, ResolvedTools, RootMarker, TargetKind,
    TaskAction, TaskDescriptor, TaskDiagnostic, TaskOptions, TaskPlan, TaskSeverity, TestDebug,
    TestItem, TestOutcome, TestRequest, TestResult, TestSelection, ToolchainCandidate,
    ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};

/// Tasks offered per project at most.
const MAX_TASKS: usize = 200;
/// Entries read from one conventional target folder (`src/bin`, `tests`, ...).
const MAX_TARGET_FILES: usize = 500;

fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

// ---- static Cargo model -------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoPackage {
    pub name: String,
    /// Folder relative to the snapshot root (`""` for the root).
    pub dir: String,
    pub targets: Vec<ProjectTarget>,
    /// Folders of `path` dependencies, relative to the snapshot root
    /// (may contain `..`).
    pub path_deps: Vec<String>,
    /// Dependencies inherited from the workspace, by name.
    pub workspace_deps: Vec<String>,
    /// `[lib] proc-macro = true`.
    pub proc_macro: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoWorkspace {
    pub dir: String,
    pub packages: Vec<CargoPackage>,
    /// The folder's manifest has a `[workspace]` table.
    pub declared: bool,
    /// Custom `[profile.*]` names of the workspace manifest.
    pub profiles: Vec<String>,
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() {
        rest.to_owned()
    } else {
        format!("{dir}/{rest}")
    }
}

/// `rel` (a folder relative to a workspace root) matches a `members`
/// pattern: `*` matches one path component, other components literally.
pub(crate) fn member_matches(pattern: &str, rel: &str) -> bool {
    let pattern = pattern.trim_end_matches('/');
    let p: Vec<&str> = pattern.split('/').filter(|c| *c != ".").collect();
    let r: Vec<&str> = rel.split('/').collect();
    p.len() == r.len()
        && p.iter().zip(&r).all(|(p, r)| {
            *p == "*"
                || *p == *r
                || p.split_once('*').is_some_and(|(a, b)| {
                    r.starts_with(a) && r.ends_with(b) && r.len() >= a.len() + b.len()
                })
        })
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn named_targets(table: &toml::Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| t.get("name")?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn auto(table: &toml::Table, key: &str) -> bool {
    table
        .get("package")
        .and_then(|p| p.get(key))
        .and_then(toml::Value::as_bool)
        .unwrap_or(true)
}

/// Targets of a package, from its manifest and Cargo's conventional files.
fn package_targets(
    root: &Path,
    name: &str,
    dir: &str,
    table: &toml::Table,
    files: &HashSet<&str>,
) -> Vec<ProjectTarget> {
    let has = |rel: &str| files.contains(join(dir, rel).as_str());
    // Conventional target folders are listed from disk, one level (plus
    // `<name>/main.rs`), because the discovery snapshot skips folders
    // named `bin` and stops at a fixed depth.
    let prefixed = |folder: &str| -> Vec<String> {
        let base = root.join(join(dir, folder));
        let Ok(read) = std::fs::read_dir(&base) else {
            return Vec::new();
        };
        let mut names: Vec<String> = read
            .flatten()
            .take(MAX_TARGET_FILES)
            .filter_map(|entry| {
                let file_type = entry.file_type().ok()?;
                let file = entry.file_name().into_string().ok()?;
                if file_type.is_file() {
                    file.strip_suffix(".rs").map(str::to_owned)
                } else if file_type.is_dir() && entry.path().join("main.rs").is_file() {
                    Some(file)
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        names
    };
    let mut set: BTreeSet<(TargetKind, String)> = BTreeSet::new();
    let lib_name = table
        .get("lib")
        .and_then(|l| l.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    if lib_name.is_some() || has("src/lib.rs") {
        set.insert((
            TargetKind::Library,
            lib_name.unwrap_or_else(|| name.replace('-', "_")),
        ));
    }
    for bin in named_targets(table, "bin") {
        set.insert((TargetKind::Binary, bin));
    }
    if auto(table, "autobins") {
        if has("src/main.rs") {
            set.insert((TargetKind::Binary, name.to_owned()));
        }
        for bin in prefixed("src/bin") {
            set.insert((TargetKind::Binary, bin));
        }
    }
    for test in named_targets(table, "test") {
        set.insert((TargetKind::Test, test));
    }
    if auto(table, "autotests") {
        for test in prefixed("tests") {
            set.insert((TargetKind::Test, test));
        }
    }
    for example in named_targets(table, "example") {
        set.insert((TargetKind::Example, example));
    }
    if auto(table, "autoexamples") {
        for example in prefixed("examples") {
            set.insert((TargetKind::Example, example));
        }
    }
    let mut targets: Vec<ProjectTarget> = set
        .into_iter()
        .map(|(kind, target)| ProjectTarget {
            name: target,
            kind,
            package: Some(name.to_owned()),
            ..Default::default()
        })
        .collect();
    targets.insert(0, package_facts(name, table, &has));
    targets
}

/// The package as a whole: its edition, minimum Rust version, build script
/// and features, as `frameworks` entries (`edition 2024`, `rust 1.85`,
/// `build script`, `feature <name>`, `feature <name> (default)`). Values
/// inherited from the workspace (`edition.workspace = true`) are filled in
/// by [`cargo_model`].
fn package_facts(name: &str, table: &toml::Table, has: &dyn Fn(&str) -> bool) -> ProjectTarget {
    let package = table.get("package").and_then(toml::Value::as_table);
    let field = |key: &str| package.and_then(|p| p.get(key));
    let mut facts = Vec::new();
    let mut unresolved = Vec::new();
    for (key, label) in [("edition", "edition"), ("rust-version", "rust")] {
        match field(key) {
            Some(toml::Value::String(value)) => facts.push(format!("{label} {value}")),
            Some(toml::Value::Table(t))
                if t.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
            {
                facts.push(format!("{label} {INHERITED}"));
            }
            Some(_) => unresolved.push(format!("`package.{key}` is not a string")),
            None if key == "edition" => facts.push("edition 2015".into()),
            None => {}
        }
    }
    let build = match field("build") {
        Some(toml::Value::Boolean(on)) => *on && has("build.rs"),
        Some(toml::Value::String(_)) => true,
        _ => has("build.rs"),
    };
    if build {
        facts.push("build script".into());
    }
    for (feature, default) in features(table) {
        facts.push(if default {
            format!("{FEATURE}{feature} (default)")
        } else {
            format!("{FEATURE}{feature}")
        });
    }
    ProjectTarget {
        name: name.to_owned(),
        kind: TargetKind::Package,
        package: Some(name.to_owned()),
        frameworks: facts,
        unresolved,
        ..Default::default()
    }
}

/// Placeholder for a value inherited from `[workspace.package]`.
const INHERITED: &str = "(workspace)";
/// Prefix of a feature in a package target's facts.
const FEATURE: &str = "feature ";
/// Features listed per package at most.
const MAX_FEATURES: usize = 64;

/// A package's features with whether `default` turns each on: the
/// `[features]` table, plus the implicit feature of each optional
/// dependency that no feature names as `dep:<name>`. Sorted by name.
fn features(table: &toml::Table) -> Vec<(String, bool)> {
    let declared = table.get("features").and_then(toml::Value::as_table);
    let defaults: Vec<String> = declared
        .map(|t| strings(t.get("default")))
        .unwrap_or_default();
    let mut names: BTreeSet<String> = declared
        .map(|t| t.keys().filter(|k| *k != "default").cloned().collect())
        .unwrap_or_default();
    let named_dep = |dep: &str| {
        declared.is_some_and(|t| {
            t.values()
                .flat_map(|v| strings(Some(v)))
                .any(|v| v == format!("dep:{dep}"))
        })
    };
    for section in ["dependencies", "build-dependencies"] {
        let Some(deps) = table.get(section).and_then(toml::Value::as_table) else {
            continue;
        };
        for (dep, spec) in deps {
            if spec.get("optional").and_then(toml::Value::as_bool) == Some(true) && !named_dep(dep)
            {
                names.insert(dep.clone());
            }
        }
    }
    names
        .into_iter()
        .take(MAX_FEATURES)
        .map(|n| {
            let default = defaults.contains(&n);
            (n, default)
        })
        .collect()
}

/// The features a package target's facts name.
pub(crate) fn package_features(target: &ProjectTarget) -> impl Iterator<Item = &str> {
    target.frameworks.iter().filter_map(|f| {
        f.strip_prefix(FEATURE)
            .map(|f| f.strip_suffix(" (default)").unwrap_or(f))
    })
}

/// Group the snapshot's Cargo manifests into workspaces (a standalone
/// package is a workspace of one).
pub(crate) fn cargo_model(
    snapshot: &WorkspaceSnapshot,
    cancel: &CancelToken,
) -> Result<Vec<CargoWorkspace>, ProviderError> {
    let files: HashSet<&str> = snapshot
        .files()
        .filter(|e| !e.is_dir)
        .map(|e| e.path.as_str())
        .collect();
    let mut roots: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    // Workspace root folder → its `[workspace.package]` edition and
    // rust-version, for members that inherit them.
    let mut inherited: HashMap<String, [Option<String>; 2]> = HashMap::new();
    let mut packages: Vec<CargoPackage> = Vec::new();
    let mut profiles_of: HashMap<String, Vec<String>> = HashMap::new();
    for entry in snapshot.files() {
        cancel.check()?;
        if entry.is_dir || entry.file_name() != "Cargo.toml" {
            continue;
        }
        let Some(table) = read_small_toml(&snapshot.absolute(&entry.path)) else {
            continue;
        };
        let dir = entry.folder().to_owned();
        if let Some(profiles) = table.get("profile").and_then(toml::Value::as_table) {
            profiles_of.insert(
                dir.clone(),
                profiles
                    .keys()
                    .filter(|k| !matches!(k.as_str(), "dev" | "release" | "test" | "bench"))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
        }
        if let Some(workspace) = table.get("workspace") {
            let shared = workspace.get("package");
            let value = |key: &str| {
                shared
                    .and_then(|p| p.get(key))
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned)
            };
            inherited.insert(dir.clone(), [value("edition"), value("rust-version")]);
            roots.push((
                dir.clone(),
                strings(workspace.get("members")),
                strings(workspace.get("exclude")),
            ));
        }
        if let Some(name) = table
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
        {
            packages.push(CargoPackage {
                name: name.to_owned(),
                targets: package_targets(&snapshot.root, name, &dir, &table, &files),
                path_deps: crate::project_facts::path_dependencies(&table, &dir),
                workspace_deps: crate::project_facts::workspace_dependencies(&table),
                proc_macro: table
                    .get("lib")
                    .and_then(|l| l.get("proc-macro"))
                    .and_then(toml::Value::as_bool)
                    == Some(true),
                dir,
            });
        }
    }
    // Deepest workspace first, so a nested workspace keeps its members.
    roots.sort_by_key(|(dir, ..)| {
        std::cmp::Reverse(dir.matches('/').count() + usize::from(!dir.is_empty()))
    });
    let mut workspaces: BTreeMap<String, Vec<CargoPackage>> = BTreeMap::new();
    for package in packages {
        let owner = roots.iter().find(|(root, members, exclude)| {
            if package.dir == *root {
                return true;
            }
            let Some(rel) = (if root.is_empty() {
                Some(package.dir.as_str())
            } else {
                package.dir.strip_prefix(&format!("{root}/"))
            }) else {
                return false;
            };
            members.iter().any(|m| member_matches(m, rel))
                && !exclude.iter().any(|e| member_matches(e, rel))
        });
        let dir = owner.map_or_else(|| package.dir.clone(), |(root, ..)| root.clone());
        let mut package = package;
        let shared = inherited.get(&dir);
        for facts in package
            .targets
            .iter_mut()
            .filter(|t| t.kind == TargetKind::Package)
        {
            let mut unresolved = Vec::new();
            for (index, label) in ["edition", "rust"].into_iter().enumerate() {
                let placeholder = format!("{label} {INHERITED}");
                let Some(slot) = facts.frameworks.iter_mut().find(|f| **f == placeholder) else {
                    continue;
                };
                match shared.and_then(|s| s[index].as_ref()) {
                    Some(value) => *slot = format!("{label} {value}"),
                    None => unresolved.push(format!(
                        "{label} is inherited but the workspace does not set it"
                    )),
                }
            }
            facts.frameworks.retain(|f| !f.ends_with(INHERITED));
            facts.unresolved.extend(unresolved);
        }
        workspaces.entry(dir).or_default().push(package);
    }
    for (root, ..) in &roots {
        workspaces.entry(root.clone()).or_default();
    }
    Ok(workspaces
        .into_iter()
        .map(|(dir, mut packages)| {
            packages.sort_by(|a, b| a.name.cmp(&b.name));
            link_members(&mut packages);
            CargoWorkspace {
                declared: roots.iter().any(|(root, ..)| *root == dir),
                profiles: profiles_of.get(&dir).cloned().unwrap_or_default(),
                dir,
                packages,
            }
        })
        .collect())
}

/// Fill each package target's `references` with the workspace members it
/// depends on: by `path` (matched on the member's folder) or inherited
/// from the workspace (matched on the member's name).
fn link_members(packages: &mut [CargoPackage]) {
    use crate::project_facts::normalise;
    let by_dir: BTreeMap<String, String> = packages
        .iter()
        .map(|p| (normalise(&p.dir), p.name.clone()))
        .collect();
    let names: BTreeSet<String> = packages.iter().map(|p| p.name.clone()).collect();
    for package in packages.iter_mut() {
        let mut refs: BTreeSet<String> = package
            .path_deps
            .iter()
            .filter_map(|d| by_dir.get(&normalise(d)).cloned())
            .collect();
        refs.extend(
            package
                .workspace_deps
                .iter()
                .filter(|n| names.contains(*n))
                .cloned(),
        );
        refs.remove(&package.name);
        if let Some(target) = package
            .targets
            .iter_mut()
            .find(|t| t.kind == TargetKind::Package)
        {
            target.references = refs.into_iter().collect();
        }
    }
}

// ---- project provider ------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct CargoProjects {
    id: ProviderId,
}

impl CargoProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.rust/project"),
        }
    }
}

const RUST_MARKERS: &[RootMarker] = &[RootMarker::File("Cargo.toml")];

impl LanguageProvider for CargoProjects {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn framework_modules(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::frameworks::FrameworkModule>> {
        crate::frameworks::modules()
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![std::sync::Arc::new(crate::relations::CargoReferences)]
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        RUST_MARKERS
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[
            RootMarker::File("Cargo.toml"),
            RootMarker::File("Cargo.lock"),
        ]
    }
    fn language_version(
        &self,
        project: &ProjectDescriptor,
        file: &Path,
    ) -> Option<ide_language_api::LanguageVersion> {
        let package = project.model.target_of(file)?;
        let edition = project
            .targets
            .iter()
            .find(|t| t.kind == TargetKind::Package && t.name == package)?
            .frameworks
            .iter()
            .find_map(|f| f.strip_prefix("edition "))?;
        Some(ide_language_api::LanguageVersion {
            number: Some(edition.parse().ok()?),
            text: format!("the {edition} edition"),
            from: "Cargo.toml".into(),
        })
    }
    fn evaluation_consent(&self, project: &ProjectDescriptor) -> Option<String> {
        Some(crate::project_facts::consent(project))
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
        Ok(cargo_model(snapshot, cancel)?
            .into_iter()
            .map(|w| ProjectDescriptor {
                id: format!(
                    "{}#{}",
                    self.id,
                    if w.dir.is_empty() { "." } else { &w.dir }
                ),
                provider: self.id.clone(),
                root: snapshot.absolute(&w.dir),
                language: LanguageId::new("rust"),
                model: crate::project_facts::static_facts(&snapshot.root, &w),
                toolchain: None,
                targets: w.packages.into_iter().flat_map(|p| p.targets).collect(),
            })
            .collect())
    }
}

// ---- toolchain ----------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct RustToolchain {
    id: ProviderId,
}

impl RustToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.rust/toolchain"),
        }
    }
}

/// The toolchain a project selects with `rust-toolchain.toml` (or the
/// legacy `rust-toolchain` file), read without running rustup.
pub(crate) fn selected_toolchain(root: &Path) -> Option<String> {
    for dir in root.ancestors().take(8) {
        if let Some(table) = read_small_toml(&dir.join("rust-toolchain.toml")) {
            return table
                .get("toolchain")
                .and_then(|t| t.get("channel"))
                .and_then(toml::Value::as_str)
                .map(str::to_owned);
        }
        let legacy = dir.join("rust-toolchain");
        if let Ok(meta) = std::fs::symlink_metadata(&legacy)
            && meta.is_file()
            && meta.len() < 4096
        {
            let text = std::fs::read_to_string(&legacy).ok()?;
            if let Ok(table) = text.parse::<toml::Table>() {
                return table
                    .get("toolchain")
                    .and_then(|t| t.get("channel"))
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned);
            }
            return text
                .lines()
                .next()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty());
        }
    }
    None
}

impl LanguageProvider for RustToolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }
    fn selection_tool(&self) -> Option<&'static str> {
        Some("rustc")
    }
    /// Cargo runs the compiler beside it only when it is that toolchain's
    /// own: rustup's `cargo` picks a toolchain itself.
    fn toolchain_tools(&self) -> &[&'static str] {
        &["cargo", "rustfmt"]
    }

    fn toolchain_candidates(
        &self,
        _project: &ProjectDescriptor,
        tools: &ResolvedTools,
    ) -> Vec<ToolchainCandidate> {
        let found = tools.all("rustc").iter();
        found
            .map(|t| ToolchainCandidate {
                label: format!("Rust ({})", t.label),
                path: t.path.clone(),
                problem: None,
            })
            .collect()
    }

    fn validate_toolchain(
        &self,
        project: &ProjectDescriptor,
        path: &Path,
    ) -> Result<PathBuf, ProviderError> {
        let name = format!("rustc{}", std::env::consts::EXE_SUFFIX);
        // An absolute path stays as it is.
        let path = project.root.join(path);
        // A toolchain's folder is accepted for its `bin/rustc`.
        let path = if path.is_dir() {
            path.join("bin").join(&name)
        } else {
            path
        };
        let named = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&name));
        if !path.is_file() || !named {
            return Err(ProviderError::Invalid(format!(
                "{} is not a Rust compiler or toolchain folder",
                path.display()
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
        if let Some(chosen) = request.project.as_ref().and_then(|p| p.toolchain.clone()) {
            return Ok(if chosen.is_file() {
                ToolchainStatus::Found {
                    name: "rustc".into(),
                    version: Some(request.tools.describe_selected("rustc", &chosen)),
                    path: chosen,
                }
            } else {
                ToolchainStatus::Missing {
                    name: "rustc".into(),
                    guidance: format!(
                        "The selected Rust compiler {} no longer exists. Select another one.",
                        chosen.display()
                    ),
                }
            });
        }
        let selected = request
            .project
            .as_ref()
            .and_then(|p| selected_toolchain(&p.root));
        match request.tools.get("cargo") {
            Some(path) => Ok(ToolchainStatus::Found {
                name: "cargo".into(),
                path: path.to_path_buf(),
                version: selected.map(|c| format!("{c} (selected by rust-toolchain)")),
            }),
            None => Ok(ToolchainStatus::Missing {
                name: "cargo".into(),
                guidance: match selected {
                    Some(channel) => format!(
                        "This project selects Rust {channel}. Install it with rustup (https://rustup.rs): `rustup toolchain install {channel}`. Sorite never installs toolchains."
                    ),
                    None => "Install Rust with rustup (https://rustup.rs), then reopen the workspace. Sorite never installs toolchains.".into(),
                },
            }),
        }
    }
}

/// A failed test's message and location, from libtest's failure report.
type FailureDetail = (Option<String>, Option<(PathBuf, u32)>);

// ---- tasks -----------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct CargoTasks {
    id: ProviderId,
}

impl CargoTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.rust/cargo"),
        }
    }
}

/// Environment for Cargo tasks: never let rustup download a toolchain the
/// project selects, and keep output free of colour codes.
pub(crate) fn cargo_env() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("RUSTUP_AUTO_INSTALL".to_owned(), "0".to_owned()),
        ("CARGO_TERM_COLOR".to_owned(), "never".to_owned()),
    ])
}

/// The Cargo arguments for a task id, for names `project` discovered
/// only. Ids: `build`, `check`, `test`, `restore`, `check:all-features`,
/// `check:no-default-features`, `build:<pkg>`, `test:<pkg>`,
/// `run:<pkg>/<bin>`, `test:<pkg>/<test>`, `example:<pkg>/<example>`,
/// `feature:<pkg>/<feature>`.
fn cargo_args(project: &ProjectDescriptor, task: &str) -> Option<Vec<String>> {
    let json = "--message-format=json".to_owned();
    let s = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let target = |pkg: &str, kind: TargetKind, name: &str| {
        project
            .targets
            .iter()
            .any(|t| t.kind == kind && t.name == name && t.package.as_deref() == Some(pkg))
    };
    let package = |pkg: &str| {
        project
            .targets
            .iter()
            .any(|t| t.package.as_deref() == Some(pkg))
    };
    let feature = |pkg: &str, name: &str| {
        project
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Package && t.package.as_deref() == Some(pkg))
            .any(|t| package_features(t).any(|f| f == name))
    };
    Some(match task {
        "build" => [s(&["build", "--workspace"]), vec![json]].concat(),
        "check" => [s(&["check", "--workspace", "--all-targets"]), vec![json]].concat(),
        "check:all-features" => [
            s(&["check", "--workspace", "--all-targets", "--all-features"]),
            vec![json],
        ]
        .concat(),
        "check:no-default-features" => [
            s(&[
                "check",
                "--workspace",
                "--all-targets",
                "--no-default-features",
            ]),
            vec![json],
        ]
        .concat(),
        "test" => [s(&["test", "--workspace"]), vec![json]].concat(),
        "restore" => s(&["fetch"]),
        _ => {
            let (kind, rest) = task.split_once(':')?;
            // Names are Cargo's: never an option.
            if rest.starts_with('-') || rest.contains("/-") {
                return None;
            }
            match (kind, rest.split_once('/')) {
                ("build", None) if package(rest) => {
                    [s(&["build", "-p", rest]), vec![json]].concat()
                }
                ("test", None) if package(rest) => [s(&["test", "-p", rest]), vec![json]].concat(),
                ("run", Some((pkg, bin))) if target(pkg, TargetKind::Binary, bin) => {
                    [s(&["run", "-p", pkg, "--bin", bin]), vec![json]].concat()
                }
                ("test", Some((pkg, test))) if target(pkg, TargetKind::Test, test) => {
                    [s(&["test", "-p", pkg, "--test", test]), vec![json]].concat()
                }
                ("example", Some((pkg, example))) if target(pkg, TargetKind::Example, example) => {
                    [s(&["run", "-p", pkg, "--example", example]), vec![json]].concat()
                }
                ("feature", Some((pkg, name))) if feature(pkg, name) => [
                    s(&[
                        "check",
                        "-p",
                        pkg,
                        "--all-targets",
                        "--no-default-features",
                        "--features",
                        name,
                    ]),
                    vec![json],
                ]
                .concat(),
                _ => return None,
            }
        }
    })
}

impl LanguageProvider for CargoTasks {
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
        _project: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<ide_language_api::testing::TestFile> {
        crate::testing::test_files(snapshot)
    }
    fn discover_tests(
        &self,
        _project: &ProjectDescriptor,
        source: &ide_language_api::testing::TestSource,
    ) -> Vec<TestItem> {
        crate::testing::discover(source.path, source.context, source.text)
    }
    fn resolve_tests(
        &self,
        project: &ProjectDescriptor,
        request: &TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        let args = crate::testing::args(project, request)?;
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: PathBuf::from("cargo"),
                args,
                cwd: project.root.clone(),
                env: cargo_env(),
            },
            parser: Box::new(CargoParser::for_tests(
                &project.root,
                matches!(request, TestRequest::List),
            )),
        })
    }
    fn agent_build(
        &self,
        project: &ProjectDescriptor,
        program: &Path,
        output: &Path,
        variables: &BuildVariables<'_>,
    ) -> Result<AgentBuild, ProviderError> {
        crate::agent_build::build(project, program, output, variables)
    }
    fn agent_tests(
        &self,
        project: &ProjectDescriptor,
        request: Option<&TestRequest>,
        variables: &BuildVariables<'_>,
    ) -> Result<AgentTests, ProviderError> {
        crate::agent_build::test_run(project, request, variables)
    }
    fn build_inputs(
        &self,
        program: &Path,
    ) -> Option<ide_language_api::build_definition::BuildInputs> {
        crate::agent_build::inputs(program)
    }
    fn build_blocked(&self, errors: &str) -> Option<BuildBlocked> {
        crate::agent_build::blocked(errors)
    }
    fn debug_tests(
        &self,
        project: &ProjectDescriptor,
        selection: &TestSelection,
    ) -> Result<TestDebug, ProviderError> {
        crate::testing::debug_plan(project, selection)
    }
    fn coverage(
        &self,
        _project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<ide_language_api::testing::CoverageSetup, ProviderError> {
        Ok(crate::testing::coverage(folder))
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
        let mut tasks = vec![
            task(
                "build".into(),
                "cargo build".into(),
                None,
                TaskAction::Build,
            ),
            task(
                "check".into(),
                "cargo check".into(),
                None,
                TaskAction::Check,
            ),
            task("test".into(), "cargo test".into(), None, TaskAction::Test),
            task(
                "restore".into(),
                "cargo fetch".into(),
                None,
                TaskAction::Restore,
            ),
        ];
        if project
            .targets
            .iter()
            .any(|t| t.kind == TargetKind::Package && package_features(t).next().is_some())
        {
            tasks.push(task(
                "check:all-features".into(),
                "cargo check --all-features".into(),
                None,
                TaskAction::Check,
            ));
            tasks.push(task(
                "check:no-default-features".into(),
                "cargo check --no-default-features".into(),
                None,
                TaskAction::Check,
            ));
        }
        let packages: BTreeSet<&str> = project
            .targets
            .iter()
            .filter_map(|t| t.package.as_deref())
            .collect();
        for target in &project.targets {
            let Some(pkg) = target.package.as_deref() else {
                continue;
            };
            match target.kind {
                TargetKind::Binary => tasks.push(task(
                    format!("run:{pkg}/{}", target.name),
                    format!("cargo run --bin {}", target.name),
                    Some(format!("{pkg}/{}", target.name)),
                    TaskAction::Run,
                )),
                TargetKind::Test => tasks.push(task(
                    format!("test:{pkg}/{}", target.name),
                    format!("cargo test -p {pkg} --test {}", target.name),
                    Some(format!("{pkg}/{}", target.name)),
                    TaskAction::Test,
                )),
                TargetKind::Example => tasks.push(task(
                    format!("example:{pkg}/{}", target.name),
                    format!("cargo run -p {pkg} --example {}", target.name),
                    Some(format!("{pkg}/{}", target.name)),
                    TaskAction::Run,
                )),
                TargetKind::Package => {
                    for feature in package_features(target) {
                        tasks.push(task(
                            format!("feature:{pkg}/{feature}"),
                            format!(
                                "cargo check -p {pkg} --no-default-features --features {feature}"
                            ),
                            Some(pkg.to_owned()),
                            TaskAction::Check,
                        ));
                    }
                }
                _ => {}
            }
        }
        if packages.len() > 1 {
            for pkg in packages {
                tasks.push(task(
                    format!("build:{pkg}"),
                    format!("cargo build -p {pkg}"),
                    Some(pkg.to_owned()),
                    TaskAction::Build,
                ));
                tasks.push(task(
                    format!("test:{pkg}"),
                    format!("cargo test -p {pkg}"),
                    Some(pkg.to_owned()),
                    TaskAction::Test,
                ));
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
        // The build before debugging a test (Phase 3 026).
        if let Some(root) = task.id.strip_prefix("tests-build:") {
            let args = crate::testing::build_args(root)
                .filter(|_| project.root.join(root).is_file())
                .ok_or_else(|| {
                    ProviderError::Invalid(format!("unknown Cargo task `{}`", task.id))
                })?;
            return Ok(TaskPlan {
                prepare: Vec::new(),
                invocation: Invocation {
                    program: PathBuf::from("cargo"),
                    args,
                    cwd: project.root.clone(),
                    env: cargo_env(),
                },
                parser: Box::new(CargoParser::for_tests(&project.root, false)),
            });
        }
        let args = cargo_args(project, &task.id)
            .ok_or_else(|| ProviderError::Invalid(format!("unknown Cargo task `{}`", task.id)))?;
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: PathBuf::from("cargo"),
                args,
                cwd: project.root.clone(),
                env: cargo_env(),
            },
            parser: Box::new(CargoParser::default()),
        })
    }

    fn builds_configurations(&self, _project: &ProjectDescriptor) -> bool {
        true
    }

    /// A Cargo profile, and Cargo's own words in a terminal.
    fn resolve_task_with(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
        options: &TaskOptions,
    ) -> Result<TaskPlan, ProviderError> {
        let mut plan = self.resolve_task(project, task)?;
        let args = &mut plan.invocation.args;
        if options.terminal {
            args.retain(|a| !a.starts_with("--message-format"));
        }
        if let Some(profile) = &options.configuration {
            if args.first().is_some_and(|a| a == "fetch") {
                return Err(options.refuse_configuration(profile));
            }
            // `dev` is Cargo's default for each of these commands (`test`
            // for tests, which inherits it).
            if profile != "dev" {
                let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
                args.splice(end..end, ["--profile".to_owned(), profile.clone()]);
            }
        }
        Ok(plan)
    }
}

// ---- output parsing ---------------------------------------------------------------------

/// Reads Cargo's `--message-format=json` lines and libtest's text output.
#[derive(Debug, Default)]
pub struct CargoParser {
    /// Failed tests waiting for their failure section.
    failed: Vec<String>,
    /// Name of the `---- name stdout ----` section being read.
    section: Option<String>,
    /// name → (message, location) from failure sections.
    details: BTreeMap<String, FailureDetail>,
    expect_message: bool,
    /// A test listing or run (Phase 3 026): names get the binary's crate
    /// root, and listings are read.
    binaries: Option<crate::testing::Binaries>,
    /// name → the failure section's text.
    output: BTreeMap<String, String>,
}

impl CargoParser {
    /// The parser of a test listing or run of the project at `root`.
    pub(crate) fn for_tests(root: &Path, listing: bool) -> Self {
        Self {
            binaries: Some(crate::testing::Binaries::new(root, listing)),
            ..Self::default()
        }
    }

    /// libtest's `name` as the result's name: in a test run, the id with
    /// the binary's crate root; `None` for output no target owns.
    fn name(&self, name: &str) -> Option<String> {
        match &self.binaries {
            Some(b) => b.id(name),
            None => Some(name.to_owned()),
        }
    }
}

fn severity(level: &str) -> Option<TaskSeverity> {
    Some(match level {
        "error" | "error: internal compiler error" => TaskSeverity::Error,
        "warning" => TaskSeverity::Warning,
        "note" | "help" | "failure-note" => TaskSeverity::Note,
        _ => return None,
    })
}

/// Summary lines rustc adds after the real diagnostics.
fn is_summary(message: &str) -> bool {
    message.starts_with("aborting due to")
        || message.ends_with("warning emitted")
        || message.ends_with("warnings emitted")
        || message.starts_with("For more information about")
}

fn compiler_message(value: &Value) -> Option<ParsedItem> {
    let message = value.get("message")?;
    let level = message.get("level")?.as_str()?;
    let text = message.get("message")?.as_str()?;
    let severity = severity(level)?;
    if is_summary(text) {
        return None;
    }
    let code = message
        .get("code")
        .and_then(|c| c.get("code"))
        .and_then(Value::as_str);
    let text = match code {
        Some(code) => format!("{text} [{code}]"),
        None => text.to_owned(),
    };
    let spans = message.get("spans").and_then(Value::as_array);
    let primary = spans.and_then(|s| {
        s.iter()
            .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
            .or_else(|| s.first())
    });
    let (path, line, column) = match primary {
        Some(span) => (
            PathBuf::from(span.get("file_name")?.as_str()?),
            u32::try_from(span.get("line_start")?.as_u64()?).ok()?,
            span.get("column_start")
                .and_then(Value::as_u64)
                .and_then(|c| u32::try_from(c).ok()),
        ),
        // No location (for example a linker error): listed, not navigable.
        None => (PathBuf::new(), 0, None),
    };
    Some(ParsedItem::Diagnostic(TaskDiagnostic {
        source: Some(
            if code.is_some_and(|c| c.starts_with("clippy::")) {
                "clippy"
            } else {
                "rustc"
            }
            .to_owned(),
        ),
        code: code.map(str::to_owned),
        path,
        line,
        column,
        severity,
        message: text,
    }))
}

/// The files of a unit that Cargo built.
fn made(value: &Value) -> Option<ParsedItem> {
    if value.get("reason")?.as_str() != Some("compiler-artifact")
        || value.get("fresh")?.as_bool() != Some(false)
    {
        return None;
    }
    let files = value.get("filenames")?.as_array()?;
    let manifest = value.get("manifest_path").and_then(Value::as_str);
    Some(ParsedItem::Made {
        files: files
            .iter()
            .filter_map(Value::as_str)
            .map(PathBuf::from)
            .collect(),
        manifest: manifest.map(PathBuf::from),
    })
}

/// What a build script wrote; Cargo does not say whether it ran just now.
fn written(value: &Value) -> Option<ParsedItem> {
    if value.get("reason")?.as_str() != Some("build-script-executed") {
        return None;
    }
    let folder = PathBuf::from(value.get("out_dir")?.as_str()?);
    Some(ParsedItem::Done(vec![folder]))
}

fn artifact(value: &Value) -> Option<ParsedItem> {
    let executable = value.get("executable")?.as_str()?;
    let target = value.get("target")?;
    Some(ParsedItem::Artifact(BuildArtifact {
        target: target.get("name")?.as_str()?.to_owned(),
        kind: target
            .get("kind")
            .and_then(Value::as_array)
            .and_then(|k| k.first())
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        executable: PathBuf::from(executable),
        test: value
            .get("profile")
            .and_then(|p| p.get("test"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        fresh: value.get("fresh").and_then(Value::as_bool) == Some(true),
    }))
}

/// `thread 'name' panicked at src/lib.rs:10:5:` → path and line.
fn panic_location(line: &str) -> Option<(PathBuf, u32)> {
    let rest = line.split_once("panicked at ")?.1;
    let rest = rest.trim_end_matches(':').trim_end_matches(',');
    // Older toolchains: `panicked at 'msg', src/lib.rs:10:5`.
    let rest = rest.rsplit_once(", ").map_or(rest, |(_, r)| r);
    let mut parts = rest.rsplitn(3, ':');
    let _column = parts.next()?.parse::<u32>().ok()?;
    let line = parts.next()?.parse().ok()?;
    Some((PathBuf::from(parts.next()?), line))
}

impl OutputParser for CargoParser {
    /// A test run names each binary on stderr (`Running unittests …`)
    /// before its results on stdout: only one pipe keeps that order.
    fn merged_output(&self) -> bool {
        self.binaries.is_some()
    }

    fn line(&mut self, stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if stream == OutputStream::Stdout && line.starts_with("{\"reason\":") {
            match serde_json::from_str::<Value>(line) {
                Ok(value) => {
                    out.extend(made(&value));
                    out.extend(written(&value));
                    let item = match value.get("reason").and_then(Value::as_str) {
                        Some("compiler-message") => compiler_message(&value),
                        Some("compiler-artifact") => match &mut self.binaries {
                            // Test executables are named by their crate root.
                            Some(b) => b.artifact(&value).or_else(|| artifact(&value)),
                            None => artifact(&value),
                        },
                        _ => None,
                    };
                    out.extend(item);
                }
                Err(_) => out.push(ParsedItem::Malformed(line.chars().take(200).collect())),
            }
            return;
        }
        if let Some(b) = &mut self.binaries {
            if b.line(line) {
                return;
            }
            if b.listing {
                b.listed(line, out);
                return;
            }
        }
        // libtest's human output.
        if let Some(rest) = line.strip_prefix("test ")
            && let Some((name, result)) = rest.rsplit_once(" ... ")
        {
            let Some(name) = self.name(name) else {
                return;
            };
            match result.trim() {
                "ok" => out.push(ParsedItem::Test(TestResult {
                    case: None,
                    duration: None,
                    details: None,
                    name,
                    outcome: TestOutcome::Passed,
                    message: None,
                    location: None,
                })),
                "FAILED" => self.failed.push(name),
                other if other.starts_with("ignored") => out.push(ParsedItem::Test(TestResult {
                    case: None,
                    duration: None,
                    details: None,
                    name,
                    outcome: TestOutcome::Skipped,
                    message: other.strip_prefix("ignored, ").map(str::to_owned),
                    location: None,
                })),
                _ => {}
            }
            return;
        }
        if let Some(name) = line
            .strip_prefix("---- ")
            .and_then(|l| l.strip_suffix(" stdout ----"))
        {
            self.section = self.name(name);
            self.expect_message = false;
            return;
        }
        if line == "failures:" || line.starts_with("test result:") {
            self.section = None;
            return;
        }
        if let Some(name) = &self.section {
            if self.binaries.is_some() {
                let text = self.output.entry(name.clone()).or_default();
                if text.len() < 16 * 1024 {
                    text.push_str(line);
                    text.push('\n');
                }
            }
            let entry = self.details.entry(name.clone()).or_default();
            if self.expect_message {
                if entry.0.is_none() && !line.trim().is_empty() {
                    entry.0 = Some(line.trim().chars().take(500).collect());
                }
                self.expect_message = false;
            } else if line.contains("panicked at ") {
                entry.1 = panic_location(line);
                // Newer toolchains put the message on the next line.
                self.expect_message = line.ends_with(':');
                if let Some((_, msg)) = line.split_once("panicked at '") {
                    entry.0 = msg.rsplit_once("', ").map(|(m, _)| m.to_owned());
                }
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        for name in self.failed.drain(..) {
            let (message, location) = self.details.remove(&name).unwrap_or_default();
            let details = self.output.remove(&name);
            out.push(ParsedItem::Test(TestResult {
                case: None,
                duration: None,
                details,
                name,
                outcome: TestOutcome::Failed,
                message,
                location,
            }));
        }
    }
}

// ---- debugging ---------------------------------------------------------------------------

/// Launch plans for `lldb-dap` (LLVM's Debug Adapter Protocol server). The
/// program must be an artifact a build reported; nothing is guessed.
#[derive(Debug)]
pub(crate) struct RustDebug {
    id: ProviderId,
}

impl RustDebug {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.rust/lldb-dap"),
        }
    }
}

impl LanguageProvider for RustDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }
    fn thread_waits(&self) -> &[ide_language_api::concurrency::WaitRule] {
        ide_language_api::concurrency::NATIVE_WAITS
    }

    /// LLDB 22.1.8 ends with an access violation at some blocked threads of
    /// a program built for MSVC, also without Sorite (CI run 51943415086).
    fn stacks_on_request(&self) -> Option<&'static str> {
        cfg!(windows).then_some(
            "Call stacks are not read automatically: on Windows, LLDB can crash on a blocked Rust thread, which ends debugging. Selecting a thread reads its call stack.",
        )
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let adapter = config
            .tools
            .get("lldb-dap")
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                ProviderError::Failed(
                    "lldb-dap was not found. Install LLDB (LLVM 18 or newer) from your system packages or https://releases.llvm.org, or set an override in the Development Environment view; Sorite does not download it.".into(),
                )
            })?;
        let cwd = match &config.request {
            DebugRequest::Module { .. } => return Err(DebugRequest::module_refused("Rust")),
            DebugRequest::Connect { .. } => return Err(DebugRequest::connect_refused("Rust")),
            DebugRequest::Page { .. } => return Err(DebugRequest::page_refused("Rust")),
            DebugRequest::Launch { program, .. } => {
                if !program.is_absolute() || !program.is_file() {
                    return Err(ProviderError::Invalid(format!(
                        "{} is not a built executable; build the target first",
                        program.display()
                    )));
                }
                config
                    .cwd
                    .clone()
                    .or_else(|| program.parent().map(Path::to_path_buf))
                    .unwrap_or_default()
            }
            DebugRequest::Attach { .. } => PathBuf::new(),
        };
        // lldb-dap's documented launch arguments; the program's output
        // comes back as protocol events. `env` is a list of `NAME=value`.
        let arguments = match &config.request {
            DebugRequest::Launch { program, args } => serde_json::json!({
                "name": config.name,
                "program": program,
                "args": args,
                "cwd": cwd,
                "env": config.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>(),
                "stopOnEntry": false,
            }),
            DebugRequest::Attach { process_id } => {
                config.check_attach_options()?;
                serde_json::json!({ "pid": process_id })
            }
            DebugRequest::Module { .. }
            | DebugRequest::Connect { .. }
            | DebugRequest::Page { .. } => {
                unreachable!("modules, endpoints and pages are refused above")
            }
        };
        Ok(LaunchPlan {
            adapter: Invocation {
                program: adapter,
                args: Vec::new(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "lldb-dap".into(),
            // As the host's probe read it (`lldb-dap` reports no version
            // itself); unknown fails the agent inspection policy closed.
            adapter_version: config.tools.version("lldb-dap").map(str::to_owned),
            arguments,
            request: config.request.clone(),
            cwd,
            // lldb-dap reads locals from memory and debug information; its
            // formatters run in the debugger, never in the program.
            locals_without_side_effects: true,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::prelude::{ResolvedTools, SnapshotLimits};

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn members_group_packages_and_targets_follow_cargo_conventions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\", \"app\"]\nexclude = [\"crates/skip\"]\n",
        );
        write(
            root,
            "crates/core/Cargo.toml",
            "[package]\nname = \"my-core\"\n",
        );
        write(root, "crates/core/src/lib.rs", "");
        write(root, "crates/core/tests/smoke.rs", "");
        write(root, "crates/core/tests/multi/main.rs", "");
        write(
            root,
            "crates/skip/Cargo.toml",
            "[package]\nname = \"skip\"\n",
        );
        write(
            root,
            "app/Cargo.toml",
            "[package]\nname = \"app\"\n[[bin]]\nname = \"tool\"\npath = \"src/tool.rs\"\n",
        );
        write(root, "app/src/main.rs", "");
        write(root, "app/src/bin/extra.rs", "");
        write(root, "app/examples/demo.rs", "");
        write(
            root,
            "other/Cargo.toml",
            "[package]\nname = \"loose\"\nautobins = false\n",
        );
        write(root, "other/src/main.rs", "");
        let cancel = CancelToken::new();
        let snapshot = WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &cancel).unwrap();
        let model = cargo_model(&snapshot, &cancel).unwrap();
        let shape: Vec<(String, Vec<String>)> = model
            .iter()
            .map(|w| {
                (
                    w.dir.clone(),
                    w.packages.iter().map(|p| p.name.clone()).collect(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("".into(), vec!["app".into(), "my-core".into()]),
                ("crates/skip".into(), vec!["skip".into()]),
                ("other".into(), vec!["loose".into()]),
            ]
        );
        let targets = |pkg: &str| -> Vec<(TargetKind, String)> {
            model
                .iter()
                .flat_map(|w| &w.packages)
                .find(|p| p.name == pkg)
                .unwrap()
                .targets
                .iter()
                .filter(|t| t.kind != TargetKind::Package)
                .map(|t| (t.kind, t.name.clone()))
                .collect()
        };
        assert_eq!(
            targets("my-core"),
            [
                (TargetKind::Library, "my_core".into()),
                (TargetKind::Test, "multi".into()),
                (TargetKind::Test, "smoke".into()),
            ]
        );
        assert_eq!(
            targets("app"),
            [
                (TargetKind::Binary, "app".into()),
                (TargetKind::Binary, "extra".into()),
                (TargetKind::Binary, "tool".into()),
                (TargetKind::Example, "demo".into()),
            ]
        );
        assert!(targets("loose").is_empty(), "autobins = false");

        let project = CargoProjects::new()
            .discover_projects(&snapshot, &cancel)
            .unwrap();
        let tasks = CargoTasks::new().tasks(&project[0]).unwrap();
        let ids: Vec<_> = tasks.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.contains(&"run:app/tool"), "{ids:?}");
        assert!(ids.contains(&"test:my-core/smoke"), "{ids:?}");
        assert!(ids.contains(&"build:my-core"), "{ids:?}");
        let plan = CargoTasks::new()
            .resolve_task(
                &project[0],
                &tasks
                    .iter()
                    .find(|t| t.id == "run:app/tool")
                    .unwrap()
                    .clone(),
            )
            .unwrap();
        assert_eq!(
            plan.invocation.args,
            ["run", "-p", "app", "--bin", "tool", "--message-format=json"]
        );
        // A run configuration's build configuration and terminal (P4-037).
        let with = |id: &str, configuration: Option<&str>, terminal| {
            let task = tasks.iter().find(|t| t.id == id).unwrap();
            let options = TaskOptions {
                configuration: configuration.map(str::to_owned),
                terminal,
            };
            CargoTasks::new()
                .resolve_task_with(&project[0], task, &options)
                .map(|plan| plan.invocation.args)
        };
        assert_eq!(
            with("run:app/tool", Some("release"), true).unwrap(),
            ["run", "-p", "app", "--bin", "tool", "--profile", "release"]
        );
        assert_eq!(
            with("build:my-core", Some("dev"), false).unwrap(),
            ["build", "-p", "my-core", "--message-format=json"]
        );
        assert!(with("restore", Some("release"), false).is_err());
        assert_eq!(
            plan.invocation
                .env
                .get("RUSTUP_AUTO_INSTALL")
                .map(String::as_str),
            Some("0")
        );
        for bad in [
            "run:../../x",
            "bogus",
            "run:app/nope",
            "build:--config=x",
            "test:app/-x",
            "feature:app/none",
            "example:my-core/demo",
        ] {
            assert!(cargo_args(&project[0], bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn package_targets_reference_the_members_they_depend_on() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\n[workspace.dependencies]\nbase = { path = \"crates/base\" }\nserde = \"1\"\n",
        );
        for (name, manifest) in [
            ("base", "[package]\nname = \"base\"\n"),
            (
                "mid",
                "[package]\nname = \"mid\"\n[dependencies]\nbase.workspace = true\nserde = { workspace = true }\n",
            ),
            (
                "top",
                "[package]\nname = \"top\"\n[dev-dependencies]\nmid = { path = \"../mid\" }\n[target.'cfg(unix)'.dependencies]\nbase = { path = \"../base/\" }\n",
            ),
        ] {
            write(root, &format!("crates/{name}/Cargo.toml"), manifest);
            write(root, &format!("crates/{name}/src/lib.rs"), "");
        }
        let cancel = CancelToken::new();
        let snapshot = WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &cancel).unwrap();
        let model = cargo_model(&snapshot, &cancel).unwrap();
        let refs = |pkg: &str| -> Vec<String> {
            model
                .iter()
                .flat_map(|w| &w.packages)
                .find(|p| p.name == pkg)
                .unwrap()
                .targets
                .iter()
                .find(|t| t.kind == TargetKind::Package)
                .unwrap()
                .references
                .clone()
        };
        assert_eq!(refs("base"), Vec::<String>::new());
        // `serde` is inherited but not a member.
        assert_eq!(refs("mid"), ["base"]);
        assert_eq!(refs("top"), ["base", "mid"]);
        assert_eq!(crate::project_facts::normalise("a/b/../c/./d/"), "a/c/d");
        assert_eq!(crate::project_facts::normalise("../x"), "../x");
    }

    #[test]
    fn a_file_has_its_packages_edition() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "Cargo.toml",
            "[workspace]\nmembers = [\"new\", \"old\"]\n[workspace.package]\nedition = \"2024\"\n",
        );
        write(
            root,
            "new/Cargo.toml",
            "[package]\nname = \"new\"\nedition.workspace = true\n",
        );
        write(root, "new/src/lib.rs", "");
        write(root, "old/Cargo.toml", "[package]\nname = \"old\"\n");
        write(root, "old/tests/t.rs", "");
        let provider = CargoProjects::new();
        let cancel = CancelToken::new();
        let snapshot = WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &cancel).unwrap();
        let projects = provider.discover_projects(&snapshot, &cancel).unwrap();
        let edition = |file: &str| {
            projects
                .iter()
                .find_map(|p| provider.language_version(p, &root.join(file)))
                .and_then(|v| v.number)
        };
        assert_eq!(edition("new/src/lib.rs"), Some(2024));
        assert_eq!(edition("old/tests/t.rs"), Some(2015), "Cargo's default");
        assert_eq!(edition("elsewhere.rs"), None);
    }

    #[test]
    fn package_facts_features_and_their_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            "Cargo.toml",
            "[workspace]\nmembers = [\"lib\", \"old\"]\n[workspace.package]\nedition = \"2024\"\n",
        );
        write(
            root,
            "lib/Cargo.toml",
            r#"[package]
name = "calc"
edition.workspace = true
rust-version.workspace = true

[features]
default = ["fast"]
fast = []
serde = ["dep:serde"]

[dependencies]
serde = { version = "1", optional = true }
log = { version = "0.4", optional = true }
"#,
        );
        write(root, "lib/src/lib.rs", "");
        write(root, "lib/build.rs", "fn main() {}");
        write(root, "lib/examples/tour.rs", "fn main() {}");
        write(
            root,
            "old/Cargo.toml",
            "[package]\nname = \"old\"\nrust-version = \"1.70\"\nbuild = false\n",
        );
        write(root, "old/src/main.rs", "fn main() {}");
        write(root, "old/build.rs", "fn main() {}");
        let cancel = CancelToken::new();
        let snapshot = WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &cancel).unwrap();
        let project = CargoProjects::new()
            .discover_projects(&snapshot, &cancel)
            .unwrap()
            .remove(0);
        let facts = |pkg: &str| {
            project
                .targets
                .iter()
                .find(|t| t.kind == TargetKind::Package && t.name == pkg)
                .unwrap()
                .clone()
        };
        let calc = facts("calc");
        assert_eq!(
            calc.frameworks,
            [
                "edition 2024",
                "build script",
                "feature fast (default)",
                "feature log",
                "feature serde"
            ]
        );
        assert_eq!(
            calc.unresolved,
            ["rust is inherited but the workspace does not set it"]
        );
        let old = facts("old");
        assert_eq!(
            old.frameworks,
            ["edition 2015", "rust 1.70"],
            "build = false"
        );
        assert!(old.unresolved.is_empty());

        let provider = CargoTasks::new();
        let tasks = provider.tasks(&project).unwrap();
        let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        for id in [
            "check:all-features",
            "check:no-default-features",
            "feature:calc/fast",
            "feature:calc/log",
            "feature:calc/serde",
            "example:calc/tour",
            "run:old/old",
        ] {
            assert!(ids.contains(&id), "{id} in {ids:?}");
        }
        let args = |id: &str| cargo_args(&project, id).unwrap();
        assert_eq!(
            args("feature:calc/serde"),
            [
                "check",
                "-p",
                "calc",
                "--all-targets",
                "--no-default-features",
                "--features",
                "serde",
                "--message-format=json"
            ]
        );
        assert_eq!(
            args("example:calc/tour"),
            [
                "run",
                "-p",
                "calc",
                "--example",
                "tour",
                "--message-format=json"
            ]
        );
        assert_eq!(args("check:all-features")[3], "--all-features");
        assert!(cargo_args(&project, "feature:old/fast").is_none());
    }

    #[test]
    fn member_patterns() {
        assert!(member_matches("crates/*", "crates/a"));
        assert!(!member_matches("crates/*", "crates/a/b"));
        assert!(member_matches("./app/", "app"));
        assert!(member_matches("lib-*", "lib-x"));
        assert!(!member_matches("lib-*", "bin-x"));
    }

    #[test]
    fn toolchain_selection_is_read_not_run() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "rust-toolchain.toml",
            "[toolchain]\nchannel = \"1.80.0\"\n",
        );
        write(dir.path(), "a/b/x", "");
        assert_eq!(
            selected_toolchain(&dir.path().join("a/b")).as_deref(),
            Some("1.80.0")
        );
        let legacy = tempfile::tempdir().unwrap();
        write(legacy.path(), "rust-toolchain", "nightly-2024-01-01\n");
        assert_eq!(
            selected_toolchain(legacy.path()).as_deref(),
            Some("nightly-2024-01-01")
        );
        let status = RustToolchain::new()
            .discover_toolchain(
                &ToolchainRequest {
                    project: Some(ProjectDescriptor {
                        id: "x".into(),
                        provider: id("sorite.rust/project"),
                        root: dir.path().to_path_buf(),
                        language: LanguageId::new("rust"),
                        model: Default::default(),
                        toolchain: None,
                        targets: Vec::new(),
                    }),
                    tools: ResolvedTools::new(),
                },
                &CancelToken::new(),
            )
            .unwrap();
        let ToolchainStatus::Missing { guidance, .. } = status else {
            panic!()
        };
        assert!(
            guidance.contains("rustup toolchain install 1.80.0"),
            "{guidance}"
        );
    }

    fn parse(lines: &[&str]) -> Vec<ParsedItem> {
        let mut parser = CargoParser::default();
        let mut out = Vec::new();
        for line in lines {
            parser.line(OutputStream::Stdout, line, &mut out);
        }
        parser.finish(&mut out);
        out
    }

    #[test]
    fn cargo_json_and_libtest_output_become_results() {
        let error = r#"{"reason":"compiler-message","package_id":"x","manifest_path":"/w/Cargo.toml","target":{"kind":["bin"],"name":"demo"},"message":{"rendered":"...","message":"mismatched types","code":{"code":"E0308","explanation":null},"level":"error","spans":[{"file_name":"src/main.rs","byte_start":1,"byte_end":2,"line_start":4,"line_end":4,"column_start":21,"column_end":22,"is_primary":true,"text":[],"label":null,"suggested_replacement":null,"suggestion_applicability":null,"expansion":null}],"children":[]}}"#;
        let summary = r#"{"reason":"compiler-message","package_id":"x","manifest_path":"/w/Cargo.toml","target":{"kind":["bin"],"name":"demo"},"message":{"rendered":"","message":"aborting due to 1 previous error","code":null,"level":"error","spans":[],"children":[]}}"#;
        let linker = r#"{"reason":"compiler-message","package_id":"x","manifest_path":"/w/Cargo.toml","target":{"kind":["bin"],"name":"demo"},"message":{"rendered":"","message":"linking with `cc` failed","code":null,"level":"error","spans":[],"children":[]}}"#;
        let artifact = r#"{"reason":"compiler-artifact","package_id":"x","manifest_path":"/w/Cargo.toml","target":{"kind":["bin"],"crate_types":["bin"],"name":"demo","src_path":"/w/src/main.rs"},"profile":{"opt_level":"0","test":false},"features":[],"filenames":["/w/target/debug/demo"],"executable":"/w/target/debug/demo","fresh":false}"#;
        let items = parse(&[
            error,
            summary,
            linker,
            artifact,
            r#"{"reason":"build-finished","success":false}"#,
            r#"{"reason":"compiler-message", broken"#,
            "{not cargo json from the program}",
            "running 3 tests",
            "test tests::adds ... ok",
            "test tests::divides ... FAILED",
            "test tests::later ... ignored, not ready",
            "",
            "failures:",
            "",
            "---- tests::divides stdout ----",
            "",
            "thread 'tests::divides' panicked at src/lib.rs:12:9:",
            "assertion `left == right` failed",
            "",
            "failures:",
            "    tests::divides",
            "test result: FAILED. 1 passed; 1 failed; 1 ignored",
        ]);
        let ParsedItem::Diagnostic(d) = &items[0] else {
            panic!("{items:?}")
        };
        assert_eq!(
            (
                d.path.to_str().unwrap(),
                d.line,
                d.column,
                d.severity,
                d.message.as_str()
            ),
            (
                "src/main.rs",
                4,
                Some(21),
                TaskSeverity::Error,
                "mismatched types [E0308]"
            )
        );
        let ParsedItem::Diagnostic(d) = &items[1] else {
            panic!("{items:?}")
        };
        assert_eq!(
            (d.line, d.message.as_str()),
            (0, "linking with `cc` failed")
        );
        assert!(
            matches!(&items[3], ParsedItem::Artifact(a) if a.executable == Path::new("/w/target/debug/demo") && !a.test)
        );
        assert!(
            matches!(&items[2], ParsedItem::Made { files, manifest: Some(m) } if files.iter().any(|f| f.ends_with("demo")) && m == Path::new("/w/Cargo.toml"))
        );
        assert!(matches!(&items[4], ParsedItem::Malformed(_)));
        let tests: Vec<_> = items[5..]
            .iter()
            .map(|i| match i {
                ParsedItem::Test(t) => (
                    t.name.as_str(),
                    t.outcome,
                    t.message.clone(),
                    t.location.clone(),
                ),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            tests,
            [
                ("tests::adds", TestOutcome::Passed, None, None),
                (
                    "tests::later",
                    TestOutcome::Skipped,
                    Some("not ready".into()),
                    None
                ),
                (
                    "tests::divides",
                    TestOutcome::Failed,
                    Some("assertion `left == right` failed".into()),
                    Some((PathBuf::from("src/lib.rs"), 12))
                ),
            ]
        );
    }

    /// What an earlier build made is not named as made, and Cargo names a
    /// script's folder whether or not it ran.
    #[test]
    fn only_what_this_build_made_is_named_as_made() {
        let library = |fresh: bool| {
            let line = serde_json::json!({
                "reason": "compiler-artifact", "target": {"name": "a", "kind": ["lib"]},
                "filenames": ["/w/liba.rlib"], "executable": null, "fresh": fresh,
            });
            made(&line)
        };
        let files = vec![PathBuf::from("/w/liba.rlib")];
        assert_eq!(
            library(false),
            Some(ParsedItem::Made {
                files,
                manifest: None
            })
        );
        assert_eq!(library(true), None);
        let script = serde_json::json!({"reason": "build-script-executed", "out_dir": "/w/out"});
        assert_eq!(made(&script), None);
        let folder = vec![PathBuf::from("/w/out")];
        assert_eq!(written(&script), Some(ParsedItem::Done(folder)));
    }

    #[test]
    fn debug_plans_need_a_real_artifact() {
        let plan = RustDebug::new().debug_plan(&DebugConfig {
            env: Default::default(),
            cwd: None,
            toolchain: None,
            tools: ResolvedTools::new(),
            name: "x".into(),
            project: None,
            request: DebugRequest::Launch {
                program: PathBuf::from("target/debug/guessed"),
                args: Vec::new(),
            },
            adapter: None,
        });
        // No adapter was resolved.
        assert!(plan.is_err());
    }

    /// P4-037: a compiler, or the folder of its toolchain, is one choice for
    /// builds and rust-analyzer; one that is gone is not replaced.
    #[test]
    fn a_chosen_compiler_is_checked_and_reaches_rust_analyzer() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("1.90/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = |name: &str| bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(exe("rustc"), "").unwrap();
        std::fs::write(exe("cargo"), "").unwrap();
        let mut project = ProjectDescriptor {
            id: "sorite.rust/project#.".into(),
            provider: id("sorite.rust/project"),
            root: dir.path().to_path_buf(),
            language: LanguageId::new("rust"),
            targets: Vec::new(),
            toolchain: None,
            model: Default::default(),
        };
        let provider = RustToolchain::new();
        for picked in [dir.path().join("1.90"), exe("rustc")] {
            let chosen = provider.validate_toolchain(&project, &picked).unwrap();
            assert_eq!(chosen, exe("rustc"));
        }
        assert!(
            provider
                .validate_toolchain(&project, &exe("cargo"))
                .is_err()
        );

        let mut server = crate::rust_analyzer();
        crate::use_toolchain(&project, &mut server);
        assert!(server.env.is_empty(), "rustup decides");
        project.toolchain = Some(exe("rustc"));
        for _ in 0..2 {
            crate::use_toolchain(&project, &mut server);
            let named =
                |n: &str, tool: &str| (n.to_owned(), exe(tool).to_string_lossy().into_owned());
            assert_eq!(
                server.env,
                [named("RUSTC", "rustc"), named("CARGO", "cargo")]
            );
        }

        std::fs::remove_file(exe("rustc")).unwrap();
        let request = ToolchainRequest {
            project: Some(project),
            tools: ResolvedTools::new(),
        };
        let status = provider.discover_toolchain(&request, &CancelToken::new());
        assert!(matches!(
            status,
            Ok(ToolchainStatus::Missing { guidance, .. }) if guidance.contains("no longer exists")
        ));
    }
}
