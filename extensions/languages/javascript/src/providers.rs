//! JavaScript and TypeScript projects, Node selection and the TypeScript
//! language server.
//!
//! A project is a workspace (a `package.json` with `workspaces`, or a
//! `pnpm-workspace.yaml`, and its member packages), a lone package, or
//! loose sources with no `package.json`. Each package is a package
//! target; its `main` entry, `bin` entries and development-server scripts
//! are binary targets; a package with Jest or Vitest is a test target.
//! Everything is read as text; no package manager runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::model::{self, Manager, Package, TsConfig};
use crate::read_small;
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProjectTarget, ProviderError,
    ProviderId, ProviderRole, ResolvedTools, RootMarker, TargetKind, ToolchainCandidate,
    ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};

/// Manifests parsed per discovery.
const MAX_MANIFESTS: usize = 1024;
/// Loose source files offered as run targets per folder.
const MAX_LOOSE_ENTRIES: usize = 64;

pub(crate) fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

pub(crate) const SOURCE_EXTENSIONS: &[&str] =
    &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];

/// Scripts that start a development server or the application.
pub(crate) const SERVER_SCRIPTS: &[&str] = &["dev", "start", "serve", "preview"];

pub(crate) fn is_source(name: &str) -> bool {
    !name.ends_with(".d.ts")
        && !name.ends_with(".d.mts")
        && !name.ends_with(".d.cts")
        && name
            .rsplit_once('.')
            .is_some_and(|(_, e)| SOURCE_EXTENSIONS.contains(&e))
}

pub(crate) fn is_typescript(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| matches!(e, "ts" | "mts" | "cts" | "tsx"))
}

fn is_under(path: &str, dir: &str) -> bool {
    dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/"))
}

/// `dir` relative to `root` (both relative to the workspace folder):
/// `.` for the root itself.
pub(crate) fn relative_to(dir: &str, root: &str) -> String {
    if dir == root {
        ".".into()
    } else if root.is_empty() {
        dir.to_owned()
    } else {
        dir.strip_prefix(&format!("{root}/"))
            .unwrap_or(dir)
            .to_owned()
    }
}

/// Lexically normalise `dir/rel` (`..` and `.`); `None` when it leaves
/// the workspace.
fn normalize(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

#[derive(Debug, Clone, Default)]
struct Member {
    /// Folder relative to the workspace folder.
    dir: String,
    package: Option<Package>,
    tsconfig: Option<TsConfig>,
    has_jsconfig: bool,
    problems: Vec<String>,
}

#[derive(Debug, Default)]
struct Project {
    root: String,
    members: Vec<Member>,
    /// Loose sources (no package.json): files offered as run targets.
    loose: Vec<String>,
    workspace: bool,
}

#[derive(Debug)]
pub(crate) struct JsProjects {
    id: ProviderId,
}

impl JsProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.javascript/project"),
        }
    }
}

const MARKERS: &[RootMarker] = &[
    RootMarker::File("package.json"),
    RootMarker::File("tsconfig.json"),
    RootMarker::File("jsconfig.json"),
];

/// The TypeScript a folder's language service and builds use: the
/// project's own installation (nearest `node_modules/typescript` from
/// `dir` up to `root`), with its version.
pub(crate) fn workspace_typescript(dir: &Path, root: &Path) -> Option<(PathBuf, String)> {
    let (folder, manifest) = installed_package(dir, root, "typescript")?;
    let version = manifest.version.unwrap_or_else(|| "unknown version".into());
    Some((folder, version))
}

/// An installed package: the nearest `node_modules/<name>` from `dir` up
/// to and including `root`, and its manifest.
pub(crate) fn installed_package(dir: &Path, root: &Path, name: &str) -> Option<(PathBuf, Package)> {
    let mut at = Some(dir);
    while let Some(folder) = at {
        let candidate = folder.join("node_modules").join(name);
        if let Some(text) = read_small(&candidate.join("package.json"))
            && let Ok(package) = model::parse_package(&text)
        {
            return Some((candidate, package));
        }
        if folder == root {
            break;
        }
        at = folder.parent().filter(|p| p.starts_with(root));
    }
    None
}

/// The language a project's files mostly are: TypeScript when it has a
/// `tsconfig.json` or depends on `typescript`.
fn project_language(project: &Project) -> &'static str {
    let ts = project.members.iter().any(|m| {
        m.tsconfig.is_some()
            || m.package
                .as_ref()
                .is_some_and(|p| p.depends_on("typescript"))
    }) || project.loose.iter().any(|f| is_typescript(f));
    if ts { "typescript" } else { "javascript" }
}

impl LanguageProvider for JsProjects {
    fn steps(&self) -> Option<&'static dyn ide_language_api::steps::StepReader> {
        Some(&crate::steps::CucumberJs)
    }

    fn markup(&self) -> Option<&'static dyn ide_language_api::markup::MarkupReader> {
        Some(&crate::markup::Jsx)
    }

    fn framework_modules(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::frameworks::FrameworkModule>> {
        crate::frameworks::modules()
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![std::sync::Arc::new(crate::relations::NpmReferences)]
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        MARKERS
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[
            RootMarker::File("package.json"),
            RootMarker::File("pnpm-workspace.yaml"),
            RootMarker::File("tsconfig.json"),
            RootMarker::File("jsconfig.json"),
            RootMarker::File("package-lock.json"),
            RootMarker::File("pnpm-lock.yaml"),
            RootMarker::File("yarn.lock"),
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
        let mut packages: BTreeMap<String, Member> = BTreeMap::new();
        let mut pnpm: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut configs: BTreeMap<String, Member> = BTreeMap::new();
        let mut sources: Vec<String> = Vec::new();
        let mut read = 0usize;
        for entry in snapshot.files() {
            cancel.check()?;
            let dir = entry.folder().to_owned();
            let name = entry.file_name();
            match name {
                "package.json" | "pnpm-workspace.yaml" | "tsconfig.json" | "jsconfig.json" => {
                    if read >= MAX_MANIFESTS {
                        continue;
                    }
                    read += 1;
                    let Some(text) = read_small(&snapshot.absolute(&entry.path)) else {
                        continue;
                    };
                    match name {
                        "package.json" => {
                            let member = packages.entry(dir.clone()).or_default();
                            member.dir = dir;
                            match model::parse_package(&text) {
                                Ok(p) => member.package = Some(p),
                                Err(e) => member.problems.push(e),
                            }
                        }
                        "pnpm-workspace.yaml" => {
                            pnpm.insert(dir, model::parse_pnpm_workspace(&text));
                        }
                        _ => {
                            let member = configs.entry(dir.clone()).or_default();
                            member.dir = dir;
                            if name == "jsconfig.json" {
                                member.has_jsconfig = true;
                            } else {
                                match model::parse_tsconfig(&text) {
                                    Ok(c) => member.tsconfig = Some(c),
                                    Err(e) => member.problems.push(e),
                                }
                            }
                        }
                    }
                }
                n if is_source(n) => sources.push(entry.path.clone()),
                _ => {}
            }
        }
        // Configs join the package of their folder; a config without one
        // makes its folder a package-less member.
        for (dir, config) in configs {
            let member = packages.entry(dir.clone()).or_insert_with(|| Member {
                dir,
                ..Member::default()
            });
            member.tsconfig = config.tsconfig;
            member.has_jsconfig |= config.has_jsconfig;
            member.problems.extend(config.problems);
        }

        // Workspace roots, shallowest first, claim their members.
        let mut roots: Vec<(String, Vec<String>)> = Vec::new();
        for (dir, member) in &packages {
            let mut patterns = member
                .package
                .as_ref()
                .map(|p| p.workspaces.clone())
                .unwrap_or_default();
            if let Some(more) = pnpm.get(dir) {
                patterns.extend(more.iter().cloned());
            }
            if !patterns.is_empty() || pnpm.contains_key(dir) {
                roots.push((dir.clone(), patterns));
            }
        }
        roots.sort_by_key(|(d, _)| d.split('/').filter(|p| !p.is_empty()).count());
        let mut claimed: BTreeSet<String> = BTreeSet::new();
        let mut projects: Vec<Project> = Vec::new();
        for (root, patterns) in &roots {
            if claimed.contains(root) {
                continue;
            }
            let mut project = Project {
                root: root.clone(),
                workspace: true,
                ..Project::default()
            };
            for (dir, member) in &packages {
                cancel.check()?;
                if claimed.contains(dir) || !is_under(dir, root) {
                    continue;
                }
                let rel = relative_to(dir, root);
                // tsconfig-only folders inside the workspace stay with the
                // package that holds them, not as members.
                let is_member = dir == root
                    || (member.package.is_some() && model::workspace_includes(patterns, &rel));
                if is_member {
                    claimed.insert(dir.clone());
                    project.members.push(member.clone());
                }
            }
            projects.push(project);
        }
        // Remaining packages (and config-only folders not inside one) are
        // projects of their own; config-only folders inside a package
        // belong to it.
        let lone: Vec<&Member> = packages
            .values()
            .filter(|m| !claimed.contains(&m.dir))
            .collect();
        for member in &lone {
            let inside_package = member.package.is_none()
                && packages.values().any(|p| {
                    p.package.is_some() && p.dir != member.dir && is_under(&member.dir, &p.dir)
                });
            let inside_workspace = projects.iter().any(|p| is_under(&member.dir, &p.root));
            if inside_package || (member.package.is_none() && inside_workspace) {
                continue;
            }
            projects.push(Project {
                root: member.dir.clone(),
                members: vec![(*member).clone()],
                ..Project::default()
            });
        }
        // Loose sources: in no project's folder. The shallowest folders
        // that hold them are projects with no package.json.
        let roots_now: Vec<String> = projects.iter().map(|p| p.root.clone()).collect();
        let mut loose: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in sources {
            if roots_now.iter().any(|r| is_under(&file, r)) {
                continue;
            }
            let dir = file.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
            loose.entry(dir).or_default().push(file);
        }
        let mut standalone: Vec<Project> = Vec::new();
        for (dir, files) in loose {
            if let Some(parent) = standalone.iter_mut().find(|s| is_under(&dir, &s.root)) {
                parent.loose.extend(files);
                continue;
            }
            standalone.push(Project {
                root: dir.clone(),
                members: vec![Member {
                    dir,
                    ..Member::default()
                }],
                loose: files,
                workspace: false,
            });
        }
        projects.extend(standalone);

        let mut out = Vec::new();
        for project in &projects {
            cancel.check()?;
            out.push(ProjectDescriptor {
                id: format!(
                    "{}#{}",
                    self.id,
                    if project.root.is_empty() {
                        "."
                    } else {
                        &project.root
                    }
                ),
                provider: self.id.clone(),
                root: snapshot.absolute(&project.root),
                language: LanguageId::new(project_language(project)),
                model: {
                    let members: Vec<crate::project_facts::MemberInfo<'_>> = project
                        .members
                        .iter()
                        .map(|m| crate::project_facts::MemberInfo {
                            dir: snapshot.absolute(&m.dir),
                            name: package_name(m),
                            package: m.package.as_ref(),
                            tsconfig: m.tsconfig.as_ref(),
                        })
                        .collect();
                    crate::project_facts::static_facts(
                        &snapshot.absolute(&project.root),
                        project.workspace,
                        &members,
                    )
                },
                toolchain: None,
                targets: targets(snapshot, project),
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

/// The name a package is shown and referenced by.
fn package_name(member: &Member) -> String {
    member
        .package
        .as_ref()
        .and_then(|p| p.name.clone())
        .unwrap_or_else(|| match member.dir.rsplit_once('/') {
            Some((_, last)) => last.to_owned(),
            None if member.dir.is_empty() => "(root)".to_owned(),
            None => member.dir.clone(),
        })
}

fn targets(snapshot: &WorkspaceSnapshot, project: &Project) -> Vec<ProjectTarget> {
    let root_abs = snapshot.absolute(&project.root);
    let names: BTreeMap<String, String> = project
        .members
        .iter()
        .map(|m| (m.dir.clone(), package_name(m)))
        .collect();
    let mut out = Vec::new();
    let manager = project
        .members
        .iter()
        .find(|m| m.dir == project.root)
        .map(|m| {
            let field = m.package.as_ref().and_then(|p| p.package_manager.clone());
            Manager::decide(field.as_deref(), |f| root_abs.join(f).is_file())
        });
    for member in &project.members {
        let rel = relative_to(&member.dir, &project.root);
        let name = package_name(member);
        let dir_abs = snapshot.absolute(&member.dir);
        let mut frameworks: Vec<String> = Vec::new();
        let mut references: Vec<String> = Vec::new();
        let mut unresolved = member.problems.clone();
        if member.dir == project.root
            && let Some((manager, why)) = &manager
            && member.package.is_some()
        {
            frameworks.push(format!("{} ({why})", manager.program()));
        }
        if let Some(package) = &member.package {
            for (dep, shown) in model::FRAMEWORKS {
                if package.depends_on(dep) {
                    frameworks.push((*shown).to_owned());
                }
            }
            for (dep, shown) in model::TEST_RUNNERS {
                if package.depends_on(dep) {
                    frameworks.push((*shown).to_owned());
                }
            }
            // Workspace packages it depends on.
            for (dir, other) in &names {
                if *dir != member.dir && package.depends_on(other) {
                    references.push(other.clone());
                }
            }
            unresolved.extend(package.unresolved.iter().cloned());
        }
        let declares_ts = member
            .package
            .as_ref()
            .is_some_and(|p| p.depends_on("typescript"));
        if member.tsconfig.is_some() || declares_ts {
            match workspace_typescript(&dir_abs, &root_abs) {
                Some((_, version)) => frameworks.push(format!("typescript {version} (workspace)")),
                None if declares_ts => unresolved.push(
                    "typescript is declared but not installed: run the package manager's install; until then the language server uses its own TypeScript".into(),
                ),
                None => frameworks.push("typescript (language server's own)".into()),
            }
        }
        if let Some(config) = &member.tsconfig {
            for reference in &config.references {
                // `../core` or `../core/tsconfig.json`.
                let path = reference.trim_end_matches(".json");
                let path = if path.ends_with("tsconfig") || path.contains("tsconfig.") {
                    path.rsplit_once('/').map_or("", |(d, _)| d)
                } else {
                    path
                };
                match normalize(&member.dir, path).and_then(|d| names.get(&d)) {
                    Some(other) if !references.contains(other) => references.push(other.clone()),
                    Some(_) => {}
                    None => unresolved.push(format!(
                        "tsconfig reference `{reference}` is outside this project"
                    )),
                }
            }
            for base in &config.extends {
                if !base.starts_with('.') && !base.starts_with('/') {
                    unresolved.push(format!(
                        "tsconfig extends `{base}` from a package; its options are not read"
                    ));
                }
            }
        }
        if member.package.is_none() && member.tsconfig.is_none() && !member.has_jsconfig {
            unresolved.push("no package.json: files run with Node directly".into());
        }
        out.push(ProjectTarget {
            name: name.clone(),
            kind: TargetKind::Package,
            package: Some(rel.clone()),
            frameworks: frameworks.clone(),
            references,
            unresolved,
        });
        let ui: Vec<String> = frameworks
            .iter()
            .filter(|f| model::FRAMEWORKS.iter().any(|(_, s)| s == f))
            .cloned()
            .collect();
        if let Some(package) = &member.package {
            for script in SERVER_SCRIPTS {
                if package.scripts.contains_key(*script) {
                    out.push(ProjectTarget {
                        name: format!("{name}:{script}"),
                        kind: TargetKind::Binary,
                        package: Some(rel.clone()),
                        frameworks: ui.clone(),
                        ..ProjectTarget::default()
                    });
                }
            }
            if let Some(main) = &package.main
                && let Some(file) = normalize(&member.dir, main)
                && snapshot.absolute(&file).is_file()
            {
                out.push(ProjectTarget {
                    name: relative_to(&file, &project.root),
                    kind: TargetKind::Binary,
                    package: Some(rel.clone()),
                    frameworks: vec!["node".into()],
                    ..ProjectTarget::default()
                });
            }
            let runners: Vec<String> = model::TEST_RUNNERS
                .iter()
                .filter(|(d, _)| package.depends_on(d))
                .map(|(_, s)| (*s).to_owned())
                .collect();
            if !runners.is_empty() || package.scripts.contains_key("test") {
                out.push(ProjectTarget {
                    name: format!("{name} tests"),
                    kind: TargetKind::Test,
                    package: Some(rel.clone()),
                    frameworks: runners,
                    ..ProjectTarget::default()
                });
            }
        }
    }
    for file in project.loose.iter().take(MAX_LOOSE_ENTRIES) {
        out.push(ProjectTarget {
            name: relative_to(file, &project.root),
            kind: TargetKind::Binary,
            package: Some(".".into()),
            frameworks: vec!["node".into()],
            ..ProjectTarget::default()
        });
    }
    if project.loose.len() > MAX_LOOSE_ENTRIES
        && let Some(first) = out.first_mut()
    {
        first.unresolved.push(format!(
            "only the first {MAX_LOOSE_ENTRIES} loose files are offered to run"
        ));
    }
    if project.workspace
        && let Some(first) = out.first_mut()
    {
        first.frameworks.push("workspace".into());
    }
    out
}

// ---- Node -----------------------------------------------------------------------

pub(crate) fn node_name() -> &'static str {
    if cfg!(windows) { "node.exe" } else { "node" }
}

#[derive(Debug)]
pub(crate) struct NodeToolchain {
    id: ProviderId,
}

impl NodeToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.javascript/toolchain"),
        }
    }
}

impl LanguageProvider for NodeToolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }
    fn selection_tool(&self) -> Option<&'static str> {
        Some("node")
    }

    fn toolchain_candidates(
        &self,
        _project: &ProjectDescriptor,
        tools: &ResolvedTools,
    ) -> Vec<ToolchainCandidate> {
        tools
            .all("node")
            .iter()
            .map(|t| ToolchainCandidate {
                label: format!("Node.js ({})", t.label),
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
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            project.root.join(path)
        };
        // A Node folder is accepted for its `bin/node` (`node.exe` at the
        // top on Windows).
        let path = if path.is_dir() {
            let bin = path.join("bin").join(node_name());
            if bin.is_file() {
                bin
            } else {
                path.join(node_name())
            }
        } else {
            path
        };
        let real = std::fs::canonicalize(&path).map_err(|e| {
            ProviderError::Invalid(format!("{} cannot be used: {e}", path.display()))
        })?;
        let named = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(node_name()));
        if !real.is_file() || !named {
            return Err(ProviderError::Invalid(format!(
                "{} is not a node program or Node.js folder",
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
        if let Some(selected) = request.project.as_ref().and_then(|p| p.toolchain.clone()) {
            if !selected.is_file() {
                return Ok(ToolchainStatus::Missing {
                    name: "node".into(),
                    guidance: format!(
                        "The selected Node.js {} no longer exists. Select another one.",
                        selected.display()
                    ),
                });
            }
            return Ok(ToolchainStatus::Found {
                name: "node".into(),
                version: Some(request.tools.describe_selected("node", &selected)),
                path: selected,
            });
        }
        Ok(match request.tools.all("node").first() {
            Some(t) => ToolchainStatus::Found {
                name: "node".into(),
                path: t.path.clone(),
                version: Some(t.label.clone()),
            },
            None => ToolchainStatus::Missing {
                name: "node".into(),
                guidance: "No Node.js was found. Install it (https://nodejs.org, or a version manager such as nvm, fnm, Volta or mise), or select a node program. Sorite does not install Node.js unless you enable managed toolchains.".into(),
            },
        })
    }
}

// ---- TypeScript language server ---------------------------------------------------

#[derive(Debug)]
pub(crate) struct TsSemantic {
    id: ProviderId,
    /// The installed server's version, read once.
    version: std::sync::OnceLock<Option<String>>,
}

impl TsSemantic {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.javascript/typescript-language-server"),
            version: std::sync::OnceLock::new(),
        }
    }
}

/// typescript-language-server reports no `serverInfo`: its version comes
/// from the `package.json` of the installation the command on PATH
/// resolves to. Runs nothing.
fn installed_server_version() -> Option<String> {
    let path = std::env::var_os("PATH");
    let command = ide_toolchains::find_on_path("typescript-language-server", path.as_deref())?;
    let script = std::fs::canonicalize(command).ok()?;
    // A link to `lib/cli.mjs` (Unix), or npm's `.cmd` launcher beside
    // `node_modules` (Windows).
    let manifest = if script.extension().is_some_and(|e| e == "cmd") {
        script
            .parent()?
            .join("node_modules/typescript-language-server/package.json")
    } else {
        script.parent()?.parent()?.join("package.json")
    };
    let text = ide_language_api::support::read_small_file(&manifest, 64 * 1024)?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if value["name"] != "typescript-language-server" {
        return None;
    }
    value["version"].as_str().map(str::to_owned)
}

impl LanguageProvider for TsSemantic {
    fn refactorings(&self) -> &[ide_language_api::refactoring::RefactorEntry] {
        crate::refactorings::TABLE
    }
    fn inspections(&self) -> &[ide_language_api::inspections::InspectionFamily] {
        crate::inspections::FAMILIES
    }
    fn unused_code(&self) -> Option<&'static ide_language_api::inspections::UnusedCode> {
        Some(&crate::inspections::UNUSED)
    }
    fn refactor_commands(&self) -> &[ide_language_api::refactoring::RefactorCommand] {
        crate::refactorings::COMMANDS
    }
    fn server_version(&self) -> Option<String> {
        self.version.get_or_init(installed_server_version).clone()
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
            server: crate::typescript_language_server(),
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Completion)
                .with(Capability::Hover)
                .with(Capability::Definition)
                .with(Capability::References)
                .with(Capability::Rename)
                .with(Capability::Formatting)
                .with(Capability::CodeActions)
                .with(Capability::SignatureHelp),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
