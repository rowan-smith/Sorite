//! .NET providers: solutions and C# projects, SDK selection, `dotnet` tasks
//! with MSBuild diagnostics and TRX test results, and the debug launch plan.
//!
//! Discovery is static. `.sln` files are read as text; `.slnx`, `.csproj`
//! and TRX files are read as XML with DTDs refused, so no external entity is
//! ever resolved. Discovery never evaluates MSBuild: a property that depends
//! on a condition or another property is reported as unresolved, not
//! guessed, until the person runs the trusted `evaluate` task. That task
//! asks MSBuild for the evaluated values and writes them to
//! [`EVALUATION_FILE`] (version 1 of the protocol), which discovery reads
//! while it is newer than the project file.
//!
//! Microsoft.Testing.Platform test applications (MSTest.Sdk, xunit.v3,
//! TUnit) run as programs (`dotnet run -- --report-trx`), since `dotnet
//! test` in VSTest mode refuses them from .NET 10, unless `global.json`
//! switches `dotnet test` to the platform.
//! The SDK list comes from the `sdk` folder next to the `dotnet` host, which
//! is what `dotnet --list-sdks` prints, without running anything.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ide_language_api::prelude::{
    BuildArtifact, CancelToken, DebugConfig, DebugRequest, Invocation, LanguageId,
    LanguageProvider, LaunchPlan, LaunchProfile, OutputParser, OutputStream, ParsedItem,
    Preparation, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId, ProviderRole,
    RootMarker, TargetKind, TaskAction, TaskDescriptor, TaskDiagnostic, TaskOptions, TaskPlan,
    TaskSeverity, TestOutcome, TestResult, ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};

/// Largest solution or project file read.
const MAX_PROJECT_FILE: u64 = 1024 * 1024;
/// Largest `global.json` read.
const MAX_GLOBAL_JSON: u64 = 64 * 1024;
/// Largest TRX file read, and how many are read per run.
pub(crate) const MAX_TRX: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_TRX_FILES: usize = 64;
/// XML nodes parsed per file.
const MAX_XML_NODES: u32 = 200_000;
/// SDK folders listed.
const MAX_SDKS: usize = 200;
/// Tasks offered per project at most.
const MAX_TASKS: usize = 200;

fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

pub(crate) fn read_small(path: &Path, max: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// XML without DTDs (so without external entities) and with a node limit.
pub(crate) fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        // No resolver: an external entity is never loaded.
        entity_resolver: None,
    };
    roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())
}

/// `dir` + a Windows- or Unix-style relative path, normalised without
/// touching the disk. `None` when it leaves the snapshot root.
fn join_relative(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn folder_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn stem(rel: &str) -> &str {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

// ---- static model ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CsProject {
    /// Project file relative to the snapshot root.
    pub path: String,
    pub name: String,
    pub kind: TargetKind,
    pub frameworks: Vec<String>,
    /// Referenced project files, relative to the snapshot root.
    pub references: Vec<String>,
    pub unresolved: Vec<String>,
    /// A Microsoft.Testing.Platform test application (MSTest.Sdk, xunit.v3,
    /// TUnit, or the runner switched on): run as a program, not by VSTest.
    pub mtp: bool,
    /// The values came from an MSBuild evaluation, not the file as written.
    pub evaluated: bool,
    /// The switch that makes an MTP test application write TRX results:
    /// `--report-trx` (MSTest.Sdk, or the TrxReport extension referenced)
    /// or `--report-xunit-trx` (xunit.v3's own). `None`: results come only
    /// from the exit status and output.
    pub trx_switch: Option<&'static str>,
    /// `<LangVersion>` as written in the project file, unconditionally.
    pub lang_version: Option<String>,
}

/// Where the `evaluate` task asks MSBuild (`-getResultOutputFile`) to
/// write a project's evaluated properties, next to the project. Version 1
/// asks for [`EVALUATED_PROPERTIES`]; a new version gets a new name.
pub const EVALUATION_FILE: &str = "obj/sorite-evaluation-v1.json";

/// The properties version 1 of the evaluation asks for.
pub const EVALUATED_PROPERTIES: &[&str] = &[
    "TargetFramework",
    "TargetFrameworks",
    "OutputType",
    "AssemblyName",
    "IsTestProject",
    "IsTestingPlatformApplication",
    "TargetPath",
];

/// Test frameworks that run on Microsoft.Testing.Platform as programs.
const MTP_PACKAGES: &[&str] = &["xunit.v3", "tunit"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Solution {
    pub path: String,
    /// Project files it lists, relative to the snapshot root.
    pub projects: Vec<String>,
    pub unresolved: Vec<String>,
}

/// Read a project file's statically known facts.
pub(crate) fn read_csproj(root: &Path, rel: &str, has_build_props: bool) -> CsProject {
    let mut project = CsProject {
        path: rel.to_owned(),
        name: stem(rel).to_owned(),
        kind: TargetKind::Library,
        frameworks: Vec::new(),
        references: Vec::new(),
        unresolved: Vec::new(),
        mtp: false,
        evaluated: false,
        trx_switch: None,
        lang_version: None,
    };
    if has_build_props {
        project
            .unresolved
            .push("Directory.Build.props can change these properties".into());
    }
    let Some(text) = read_small(&root.join(rel), MAX_PROJECT_FILE) else {
        project
            .unresolved
            .push("the project file could not be read (missing, linked or too large)".into());
        return project;
    };
    let doc = match parse_xml(&text) {
        Ok(doc) => doc,
        Err(err) => {
            project.unresolved.push(format!("not valid XML: {err}"));
            return project;
        }
    };
    let root_el = doc.root_element();
    let sdk = root_el.attribute("Sdk").unwrap_or_default();
    // MSTest.Sdk projects are MTP test applications by default.
    let mut mtp = sdk.starts_with("MSTest.Sdk");
    let mut is_test = mtp;
    let mstest_sdk = mtp;
    let mut trx_extension = false;
    let mut xunit_v3 = false;
    let mut output_type: Option<String> = None;
    if sdk.contains("Sdk.Web") || sdk.contains("Sdk.Worker") || sdk.contains("Sdk.Razor") {
        output_type = Some("Exe".into());
    }
    let dir = folder_of(rel);
    for node in root_el.descendants().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        let conditional = node.has_attribute("Condition")
            || node
                .parent_element()
                .is_some_and(|p| p.has_attribute("Condition"));
        match name {
            "TargetFramework" | "TargetFrameworks" | "OutputType" | "AssemblyName"
            | "IsTestProject" | "LangVersion" => {
                let value = node.text().unwrap_or_default().trim().to_owned();
                if conditional || value.contains("$(") {
                    project
                        .unresolved
                        .push(format!("{name} depends on a condition or another property"));
                    continue;
                }
                match name {
                    "LangVersion" if !value.is_empty() => project.lang_version = Some(value),
                    "TargetFramework" | "TargetFrameworks" => {
                        project.frameworks = value
                            .split(';')
                            .map(str::trim)
                            .filter(|f| !f.is_empty())
                            .map(str::to_owned)
                            .collect();
                    }
                    "OutputType" => output_type = Some(value),
                    "AssemblyName" if !value.is_empty() => project.name = value,
                    "IsTestProject" => is_test = value.eq_ignore_ascii_case("true"),
                    _ => {}
                }
            }
            "PackageReference" => {
                let include = node.attribute("Include").unwrap_or_default();
                if include.eq_ignore_ascii_case("Microsoft.NET.Test.Sdk") {
                    is_test = true;
                }
                if MTP_PACKAGES.iter().any(|p| include.eq_ignore_ascii_case(p)) {
                    is_test = true;
                    mtp = true;
                }
                if include.eq_ignore_ascii_case("xunit.v3") {
                    xunit_v3 = true;
                }
                if include.eq_ignore_ascii_case("Microsoft.Testing.Extensions.TrxReport") {
                    trx_extension = true;
                }
            }
            "UseMicrosoftTestingPlatformRunner" | "EnableMSTestRunner" => {
                if node
                    .text()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("true")
                {
                    mtp = true;
                }
            }
            "ProjectReference" => {
                let Some(include) = node.attribute("Include") else {
                    continue;
                };
                if include.contains("$(") {
                    project
                        .unresolved
                        .push(format!("a project reference uses a property: {include}"));
                    continue;
                }
                match join_relative(dir, include) {
                    Some(path) => project.references.push(path),
                    None => project.unresolved.push(format!(
                        "references a project outside the folder: {include}"
                    )),
                }
            }
            _ => {}
        }
    }
    project.kind = if is_test {
        TargetKind::Test
    } else if output_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("Exe") || t.eq_ignore_ascii_case("WinExe"))
    {
        TargetKind::Binary
    } else {
        TargetKind::Library
    };
    project.mtp = mtp;
    project.trx_switch = if mstest_sdk || trx_extension {
        Some("--report-trx")
    } else if xunit_v3 {
        Some("--report-xunit-trx")
    } else {
        None
    };
    apply_evaluation(root, rel, &mut project);
    project.unresolved.sort();
    project.unresolved.dedup();
    project
}

/// Use the values of an MSBuild evaluation the person ran (the `evaluate`
/// task) while it is newer than the project file; a stale one is named.
fn apply_evaluation(root: &Path, rel: &str, project: &mut CsProject) {
    let file = root.join(rel);
    let Some(dir) = file.parent() else {
        return;
    };
    let result = dir.join(EVALUATION_FILE);
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let (Some(written), Some(edited)) = (modified(&result), modified(&file)) else {
        return;
    };
    if written < edited {
        project
            .unresolved
            .push("the MSBuild evaluation is older than the project file: evaluate again".into());
        return;
    }
    let Some(json) = read_small(&result, MAX_PROJECT_FILE)
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        project
            .unresolved
            .push("the MSBuild evaluation result could not be read".into());
        return;
    };
    let Some(properties) = json.get("Properties").and_then(|p| p.as_object()) else {
        return;
    };
    let get = |name: &str| {
        properties
            .get(name)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let frameworks = get("TargetFrameworks").or(get("TargetFramework"));
    if let Some(frameworks) = frameworks {
        project.frameworks = frameworks
            .split(';')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect();
    }
    if let Some(name) = get("AssemblyName") {
        project.name = name.to_owned();
    }
    let yes = |name: &str| get(name).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if yes("IsTestingPlatformApplication") {
        project.mtp = true;
    }
    project.kind = if yes("IsTestProject") || project.mtp && yes("IsTestingPlatformApplication") {
        TargetKind::Test
    } else if get("OutputType")
        .is_some_and(|t| t.eq_ignore_ascii_case("Exe") || t.eq_ignore_ascii_case("WinExe"))
    {
        TargetKind::Binary
    } else {
        TargetKind::Library
    };
    project.evaluated = true;
    // What evaluation answers is no longer unresolved.
    project.unresolved.retain(|u| {
        !u.contains("depends on a condition") && !u.starts_with("Directory.Build.props")
    });
}

/// Project paths listed by a solution, relative to the snapshot root.
pub(crate) fn read_solution(root: &Path, rel: &str) -> Solution {
    let mut solution = Solution {
        path: rel.to_owned(),
        projects: Vec::new(),
        unresolved: Vec::new(),
    };
    let Some(text) = read_small(&root.join(rel), MAX_PROJECT_FILE) else {
        solution
            .unresolved
            .push("the solution file could not be read (missing, linked or too large)".into());
        return solution;
    };
    let dir = folder_of(rel);
    let mut listed: Vec<String> = Vec::new();
    let mut dir = dir;
    let slnf_base;
    if rel.ends_with(".slnf") {
        // {"solution": {"path": "App.sln", "projects": ["src\\A\\A.csproj"]}}:
        // project paths are relative to the filtered solution's folder.
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(json) => {
                let solution_path = json["solution"]["path"].as_str().unwrap_or_default();
                slnf_base = join_relative(dir, &solution_path.replace('\\', "/"))
                    .map(|p| folder_of(&p).to_owned());
                match &slnf_base {
                    Some(base) => dir = base,
                    None => solution
                        .unresolved
                        .push(format!("filters {solution_path}, outside the folder")),
                }
                listed.extend(
                    json["solution"]["projects"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p.as_str())
                        .map(str::to_owned),
                );
            }
            Err(err) => solution.unresolved.push(format!("not valid JSON: {err}")),
        }
    } else if rel.ends_with(".slnx") {
        match parse_xml(&text) {
            Ok(doc) => listed.extend(
                doc.descendants()
                    .filter(|n| n.has_tag_name("Project"))
                    .filter_map(|n| n.attribute("Path"))
                    .map(str::to_owned),
            ),
            Err(err) => solution.unresolved.push(format!("not valid XML: {err}")),
        }
    } else {
        // Project("{type}") = "Name", "path\Name.csproj", "{id}"
        for line in text.lines().map(str::trim_start) {
            let Some(rest) = line.strip_prefix("Project(") else {
                continue;
            };
            let Some((_, values)) = rest.split_once('=') else {
                continue;
            };
            if let Some(path) = values.split(',').nth(1) {
                listed.push(path.trim().trim_matches('"').to_owned());
            }
        }
    }
    for path in listed {
        let lower = path.to_ascii_lowercase();
        if !lower.ends_with(".csproj") {
            // Solution folders and other languages' projects.
            if lower.ends_with("proj") {
                solution
                    .unresolved
                    .push(format!("{path} is not a C# project and is not shown"));
            }
            continue;
        }
        match join_relative(dir, &path) {
            Some(full) if root.join(&full).is_file() => solution.projects.push(full),
            Some(_) => solution
                .unresolved
                .push(format!("lists {path}, which does not exist")),
            None => solution
                .unresolved
                .push(format!("lists {path}, outside the folder")),
        }
    }
    solution.projects.sort();
    solution.projects.dedup();
    solution
}

/// One descriptor per folder that holds solutions; project files no
/// solution lists get the folder they are in.
pub(crate) fn dotnet_model(
    snapshot: &WorkspaceSnapshot,
    cancel: &CancelToken,
) -> Result<
    Vec<(
        String,
        Vec<ProjectTarget>,
        ide_language_api::project_model::ProjectFacts,
    )>,
    ProviderError,
> {
    let mut solutions = Vec::new();
    let mut csprojs = Vec::new();
    let mut props_dirs = HashSet::new();
    for entry in snapshot.files() {
        cancel.check()?;
        let name = entry.file_name();
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".sln") || lower.ends_with(".slnx") || lower.ends_with(".slnf") {
            solutions.push(entry.path.clone());
        } else if lower.ends_with(".csproj") {
            csprojs.push(entry.path.clone());
        } else if name == "Directory.Build.props" {
            props_dirs.insert(entry.folder().to_owned());
        }
    }
    let has_props = |rel: &str| {
        let mut dir = folder_of(rel);
        loop {
            if props_dirs.contains(dir) {
                return true;
            }
            if dir.is_empty() {
                return false;
            }
            dir = folder_of(dir);
        }
    };
    let mut projects: BTreeMap<String, CsProject> = BTreeMap::new();
    for rel in &csprojs {
        cancel.check()?;
        projects.insert(
            rel.clone(),
            read_csproj(&snapshot.root, rel, has_props(rel)),
        );
    }
    let solutions: Vec<Solution> = solutions
        .iter()
        .map(|rel| read_solution(&snapshot.root, rel))
        .collect();

    // folder → (solutions, project files)
    let mut groups: BTreeMap<String, (Vec<&Solution>, BTreeSet<String>)> = BTreeMap::new();
    let mut listed = HashSet::new();
    for solution in &solutions {
        let group = groups
            .entry(folder_of(&solution.path).to_owned())
            .or_default();
        group.0.push(solution);
        for project in &solution.projects {
            group.1.insert(project.clone());
            listed.insert(project.clone());
        }
    }
    for rel in projects.keys().filter(|p| !listed.contains(*p)) {
        groups
            .entry(folder_of(rel).to_owned())
            .or_default()
            .1
            .insert(rel.clone());
    }

    let mut out = Vec::new();
    for (dir, (in_dir, files)) in groups {
        let relative_to = |path: &str| -> String {
            if dir.is_empty() {
                path.to_owned()
            } else {
                path.strip_prefix(&format!("{dir}/"))
                    .map_or_else(|| format!("/{path}"), str::to_owned)
            }
        };
        let mut targets = Vec::new();
        for solution in &in_dir {
            targets.push(ProjectTarget {
                name: stem(&solution.path).to_owned(),
                kind: TargetKind::Solution,
                package: Some(relative_to(&solution.path)),
                references: solution
                    .projects
                    .iter()
                    .map(|p| stem(p).to_owned())
                    .collect(),
                unresolved: solution.unresolved.clone(),
                ..Default::default()
            });
        }
        for file in &files {
            // Listed by a solution but not found in the snapshot: the
            // solution reports it already.
            let Some(project) = projects.get(file) else {
                continue;
            };
            let mut unresolved = project.unresolved.clone();
            if !in_dir.is_empty() && !in_dir.iter().any(|s| s.projects.contains(file)) {
                unresolved.push("not listed in this folder's solution".into());
            }
            targets.push(ProjectTarget {
                name: project.name.clone(),
                kind: project.kind,
                package: Some(relative_to(&project.path)),
                frameworks: project.frameworks.clone(),
                references: project
                    .references
                    .iter()
                    .map(|r| {
                        projects
                            .get(r)
                            .map_or_else(|| stem(r).to_owned(), |p| p.name.clone())
                    })
                    .collect(),
                unresolved,
            });
        }
        let members: Vec<&CsProject> = files.iter().filter_map(|f| projects.get(f)).collect();
        let facts = crate::project_facts::static_facts(&snapshot.root, &dir, &in_dir, &members);
        out.push((dir, targets, facts));
    }
    Ok(out)
}

// ---- project provider -----------------------------------------------------------

#[derive(Debug)]
pub(crate) struct DotnetProjects {
    id: ProviderId,
}

impl DotnetProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.csharp/project"),
        }
    }
}

const DOTNET_MARKERS: &[RootMarker] = &[
    RootMarker::Suffix(".sln"),
    RootMarker::Suffix(".slnx"),
    RootMarker::Suffix(".slnf"),
    RootMarker::Suffix(".csproj"),
];

impl LanguageProvider for DotnetProjects {
    fn steps(&self) -> Option<&'static dyn ide_language_api::steps::StepReader> {
        Some(&crate::steps::Reqnroll)
    }

    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![
            std::sync::Arc::new(crate::relations::MsBuildReferences),
            std::sync::Arc::new(crate::config_keys::AppSettings),
        ]
    }
    fn framework_modules(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::frameworks::FrameworkModule>> {
        crate::frameworks::modules()
    }
    fn migrations(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::migrations::MigrationProvider>> {
        vec![std::sync::Arc::new(crate::migrations::EfMigrations)]
    }
    fn queries(&self) -> Option<&dyn ide_language_api::queries::QuerySupport> {
        Some(&crate::queries::Linq)
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        DOTNET_MARKERS
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[
            RootMarker::File("global.json"),
            RootMarker::File("Directory.Build.props"),
            RootMarker::File("Directory.Build.targets"),
            RootMarker::File("Directory.Packages.props"),
            RootMarker::Suffix(".slnf"),
            RootMarker::Suffix(".csproj"),
            RootMarker::Suffix(".fsproj"),
            RootMarker::Suffix(".vbproj"),
            RootMarker::Suffix(".sln"),
            RootMarker::Suffix(".slnx"),
        ]
    }
    fn language_version(
        &self,
        project: &ProjectDescriptor,
        file: &Path,
    ) -> Option<ide_language_api::LanguageVersion> {
        crate::project_facts::language_version(project, file)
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
        Ok(dotnet_model(snapshot, cancel)?
            .into_iter()
            .map(|(dir, targets, model)| ProjectDescriptor {
                id: format!("{}#{}", self.id, if dir.is_empty() { "." } else { &dir }),
                provider: self.id.clone(),
                root: snapshot.absolute(&dir),
                language: LanguageId::new("csharp"),
                model,
                toolchain: None,
                targets,
            })
            .collect())
    }
}

// ---- SDK selection -------------------------------------------------------------------

/// An SDK version: `major.minor.FPP[-pre]`, where F is the feature band.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SdkVersion {
    major: u32,
    minor: u32,
    band: u32,
    patch: u32,
    /// Releases sort after their previews.
    release: bool,
    pre: String,
}

impl SdkVersion {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, pre.to_owned()),
            None => (text, String::new()),
        };
        let mut parts = core.split('.').map(|p| p.parse::<u32>().ok());
        let (major, minor, third) = (parts.next()??, parts.next()??, parts.next()??);
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            band: third / 100,
            patch: third % 100,
            release: pre.is_empty(),
            pre,
        })
    }

    fn line(&self) -> (u32, u32, u32) {
        (self.major, self.minor, self.band)
    }
}

impl std::fmt::Display for SdkVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}.{}.{}",
            self.major,
            self.minor,
            self.band * 100 + self.patch
        )?;
        if !self.release {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

/// What a `global.json` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SdkRequest {
    pub file: PathBuf,
    pub version: Option<String>,
    pub roll_forward: String,
    pub allow_prerelease: bool,
}

/// The nearest `global.json` at or above `dir` (at most 16 levels).
pub(crate) fn global_json(dir: &Path) -> Option<Result<SdkRequest, String>> {
    for folder in dir.ancestors().take(16) {
        let file = folder.join("global.json");
        let Ok(meta) = std::fs::symlink_metadata(&file) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let parsed = read_small(&file, MAX_GLOBAL_JSON)
            .ok_or_else(|| "too large or unreadable".to_owned())
            .and_then(|text| {
                serde_json::from_str::<serde_json::Value>(&text).map_err(|e| e.to_string())
            });
        return Some(match parsed {
            Ok(json) => {
                let sdk = &json["sdk"];
                let version = sdk["version"].as_str().map(str::to_owned);
                Ok(SdkRequest {
                    file,
                    roll_forward: sdk["rollForward"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            if version.is_some() {
                                "latestPatch"
                            } else {
                                "latestMajor"
                            }
                            .into()
                        }),
                    allow_prerelease: sdk["allowPrerelease"].as_bool().unwrap_or(true),
                    version,
                })
            }
            Err(err) => Err(format!("{}: {err}", file.display())),
        });
    }
    None
}

/// Whether the nearest `global.json` at or above `dir` switches `dotnet
/// test` to Microsoft.Testing.Platform (`"test": {"runner":
/// "Microsoft.Testing.Platform"}`, .NET 10 SDK and later).
pub(crate) fn mtp_test_runner(dir: &Path) -> bool {
    for folder in dir.ancestors().take(16) {
        let file = folder.join("global.json");
        if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
            continue;
        }
        return read_small(&file, MAX_GLOBAL_JSON)
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| json["test"]["runner"].as_str().map(str::to_owned))
            .is_some_and(|r| r.eq_ignore_ascii_case("Microsoft.Testing.Platform"));
    }
    false
}

/// The SDK `dotnet` would pick from `installed` for `request`, following
/// the documented `rollForward` policies.
pub(crate) fn select_sdk(
    installed: &[SdkVersion],
    request: Option<&SdkRequest>,
) -> Result<Option<SdkVersion>, String> {
    let allow_pre = request.is_none_or(|r| r.allow_prerelease);
    let usable = installed.iter().filter(|v| allow_pre || v.release);
    let Some(request) = request else {
        return Ok(usable.max().cloned());
    };
    let Some(wanted) = request.version.as_deref() else {
        return Ok(usable.max().cloned());
    };
    let wanted = SdkVersion::parse(wanted)
        .ok_or_else(|| format!("global.json asks for `{wanted}`, which is not an SDK version"))?;
    let at_least: Vec<&SdkVersion> = usable.filter(|v| **v >= wanted).collect();
    // The highest patch of the lowest line that `same` accepts.
    let lowest_line = |same: &dyn Fn(&SdkVersion) -> bool| {
        let line = at_least
            .iter()
            .filter(|v| same(v))
            .map(|v| v.line())
            .min()?;
        at_least
            .iter()
            .filter(|v| v.line() == line)
            .max()
            .map(|v| (*v).clone())
    };
    let highest = |same: &dyn Fn(&SdkVersion) -> bool| {
        at_least
            .iter()
            .filter(|v| same(v))
            .max()
            .map(|v| (*v).clone())
    };
    let band = |v: &SdkVersion| v.line() == wanted.line();
    let minor = |v: &SdkVersion| (v.major, v.minor) == (wanted.major, wanted.minor);
    let major = |v: &SdkVersion| v.major == wanted.major;
    let any = |_: &SdkVersion| true;
    Ok(match request.roll_forward.as_str() {
        "disable" => at_least
            .iter()
            .find(|v| ***v == wanted)
            .map(|v| (*v).clone()),
        "patch" => at_least
            .iter()
            .find(|v| ***v == wanted)
            .map(|v| (*v).clone())
            .or_else(|| highest(&band)),
        "latestPatch" => highest(&band),
        "feature" => lowest_line(&minor),
        "latestFeature" => highest(&minor),
        "minor" => lowest_line(&major),
        "latestMinor" => highest(&major),
        "major" => lowest_line(&any),
        "latestMajor" => highest(&any),
        other => return Err(format!("global.json has an unknown rollForward `{other}`")),
    })
}

/// SDKs next to a `dotnet` host, as `dotnet --list-sdks` reports them.
pub(crate) fn installed_sdks(dotnet: &Path) -> Vec<SdkVersion> {
    let Some(home) = std::fs::canonicalize(dotnet)
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    let Ok(read) = std::fs::read_dir(home.join("sdk")) else {
        return Vec::new();
    };
    let mut sdks: Vec<SdkVersion> = read
        .flatten()
        .take(MAX_SDKS)
        .filter(|e| e.path().join("dotnet.dll").is_file())
        .filter_map(|e| SdkVersion::parse(&e.file_name().to_string_lossy()))
        .collect();
    sdks.sort();
    sdks
}

/// The highest `netX.Y` a project targets, as the SDK major it needs.
fn required_sdk_major(targets: &[ProjectTarget]) -> Option<(u32, String)> {
    targets
        .iter()
        .flat_map(|t| &t.frameworks)
        .filter_map(|tfm| {
            let version = tfm.strip_prefix("net")?;
            let major: u32 = version.split(['.', '-']).next()?.parse().ok()?;
            // `net48` and friends are .NET Framework, which is out of scope.
            (version.contains('.') && major >= 5).then(|| (major, tfm.clone()))
        })
        .max()
}

#[derive(Debug)]
pub(crate) struct DotnetToolchain {
    id: ProviderId,
}

impl DotnetToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.csharp/toolchain"),
        }
    }
}

const SDK_DOWNLOAD: &str = "https://dotnet.microsoft.com/download";

impl LanguageProvider for DotnetToolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }
    fn discover_toolchain(
        &self,
        request: &ToolchainRequest,
        cancel: &CancelToken,
    ) -> Result<ToolchainStatus, ProviderError> {
        cancel.check()?;
        let missing = |guidance: String| {
            Ok(ToolchainStatus::Missing {
                name: "dotnet".into(),
                guidance: format!("{guidance} Sorite never installs SDKs."),
            })
        };
        let Some(dotnet) = request.tools.get("dotnet").map(Path::to_path_buf) else {
            return missing(format!(
                "The .NET SDK was not found. Install it from {SDK_DOWNLOAD} (or from the Development Environment view), then rediscover."
            ));
        };
        let installed = installed_sdks(&dotnet);
        let project = request.project.as_ref();
        let wanted = match project.and_then(|p| global_json(&p.root)) {
            Some(Ok(request)) => Some(request),
            Some(Err(err)) => return missing(format!("global.json could not be read: {err}.")),
            None => None,
        };
        let list = if installed.is_empty() {
            "none".to_owned()
        } else {
            installed
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let selected = match select_sdk(&installed, wanted.as_ref()) {
            Ok(Some(sdk)) => sdk,
            Ok(None) => {
                return missing(match &wanted {
                    Some(w) => format!(
                        "{} asks for SDK {} (rollForward {}), but the installed SDKs are: {list}. Install a matching SDK from {SDK_DOWNLOAD} or change global.json.",
                        w.file.display(),
                        w.version.as_deref().unwrap_or("any"),
                        w.roll_forward
                    ),
                    None => format!(
                        "`dotnet` was found at {}, but it has no SDKs. Install one from {SDK_DOWNLOAD}.",
                        dotnet.display()
                    ),
                });
            }
            Err(err) => return missing(format!("{err}.")),
        };
        if let Some((major, tfm)) = project.and_then(|p| required_sdk_major(&p.targets))
            && selected.major < major
        {
            return missing(format!(
                "The project targets {tfm}, which needs .NET SDK {major} or newer; SDK {selected} would be used. Install it from {SDK_DOWNLOAD}."
            ));
        }
        Ok(ToolchainStatus::Found {
            name: "dotnet".into(),
            path: dotnet,
            version: Some(match &wanted {
                Some(w) => format!(
                    "SDK {selected} (global.json: {}, rollForward {})",
                    w.version.as_deref().unwrap_or("any"),
                    w.roll_forward
                ),
                None => format!("SDK {selected}"),
            }),
        })
    }
}

// ---- tasks -------------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct DotnetTasks {
    id: ProviderId,
}

impl DotnetTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.csharp/dotnet"),
        }
    }
}

/// No telemetry, no banner, and the classic logger whose lines the parser
/// reads.
///
/// No build process outlives the task: a task owns its process group, and
/// everything left in it is killed when `dotnet` exits. A reusable MSBuild
/// worker node or the MSBuild server (on by default from SDK 11) started by
/// one task could otherwise be used by a concurrent build in another task,
/// which then fails when the first task ends and its group is killed.
pub(crate) fn dotnet_env() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("DOTNET_CLI_TELEMETRY_OPTOUT".to_owned(), "1".to_owned()),
        ("DOTNET_NOLOGO".to_owned(), "1".to_owned()),
        ("MSBUILDTERMINALLOGGER".to_owned(), "off".to_owned()),
        (
            "DOTNET_CLI_USE_MSBUILD_SERVER".to_owned(),
            "false".to_owned(),
        ),
        ("MSBUILDDISABLENODEREUSE".to_owned(), "1".to_owned()),
    ])
}

/// Where a task's file is: a solution (`sln:`) or a project file, relative
/// to the project root, optionally with a target framework (`@net10.0`).
#[derive(Debug, PartialEq, Eq)]
struct TaskRef<'a> {
    verb: &'a str,
    file: Option<&'a str>,
    framework: Option<&'a str>,
}

fn parse_task(id: &str) -> Option<TaskRef<'_>> {
    let (verb, rest) = match id.split_once(':') {
        Some((verb, rest)) => (verb, Some(rest)),
        None => (id, None),
    };
    let (file, framework) = match rest {
        Some(rest) => match rest.rsplit_once('@') {
            Some((file, tfm)) => (Some(file), Some(tfm)),
            None => (Some(rest), None),
        },
        None => (None, None),
    };
    matches!(verb, "build" | "restore" | "run" | "test" | "evaluate").then_some(TaskRef {
        verb,
        file,
        framework,
    })
}

/// Unresolved notes an MSBuild evaluation answers.
fn needs_evaluation(note: &str) -> bool {
    note.contains("depends on a condition")
        || note.starts_with("Directory.Build.props")
        || note.contains("evaluate again")
}

/// A project file of the project, read again for what the descriptor does
/// not carry (whether it is an MTP test application). Files outside the
/// project folder (`/…`) are not read.
pub(crate) fn project_file(project: &ProjectDescriptor, file: &str) -> Option<CsProject> {
    (!file.starts_with('/') && !file.starts_with("sln:"))
        .then(|| read_csproj(&project.root, file, false))
}

static RESULTS: AtomicU64 = AtomicU64::new(0);

/// A fresh folder for one run's TRX files, outside the workspace.
pub(crate) fn results_dir() -> PathBuf {
    ide_language_api::support::private_temp_dir().join(format!(
        "sorite-trx-{}-{}",
        std::process::id(),
        RESULTS.fetch_add(1, Ordering::Relaxed)
    ))
}

impl LanguageProvider for DotnetTasks {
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
    fn locate_profile_frames(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::profiling::ProfileRequest,
        frames: &[ide_language_api::profiling::FrameQuery],
    ) -> Vec<Option<ide_language_api::profiling::FrameSource>> {
        crate::profiling::locate(project, request, frames)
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
    /// Roslyn analysers run inside an MSBuild build.
    fn workspace_analysis_action(&self) -> Option<TaskAction> {
        Some(TaskAction::Build)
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
        let solutions: Vec<&ProjectTarget> = project
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Solution)
            .collect();
        // The folder's entry point: its only solution, else its only project.
        let entries: Vec<&ProjectTarget> = if solutions.is_empty() {
            project.targets.iter().collect()
        } else {
            solutions.clone()
        };
        if let [entry] = entries.as_slice() {
            let file = entry.package.clone().unwrap_or_default();
            for (verb, action) in [
                ("build", TaskAction::Build),
                ("test", TaskAction::Test),
                ("restore", TaskAction::Restore),
            ] {
                tasks.push(task(
                    verb.into(),
                    format!("dotnet {verb} {file}"),
                    Some(file.clone()),
                    action,
                ));
            }
        } else {
            for solution in &solutions {
                let file = solution.package.clone().unwrap_or_default();
                for (verb, action) in [("build", TaskAction::Build), ("test", TaskAction::Test)] {
                    tasks.push(task(
                        format!("{verb}:sln:{file}"),
                        format!("dotnet {verb} {file}"),
                        Some(file.clone()),
                        action,
                    ));
                }
            }
        }
        for target in project
            .targets
            .iter()
            .filter(|t| t.kind != TargetKind::Solution)
        {
            let Some(file) = target.package.as_deref() else {
                continue;
            };
            tasks.push(task(
                format!("build:{file}"),
                format!("dotnet build {file}"),
                Some(file.to_owned()),
                TaskAction::Build,
            ));
            if !file.starts_with('/') && target.unresolved.iter().any(|u| needs_evaluation(u)) {
                tasks.push(task(
                    format!("evaluate:{file}"),
                    format!("Evaluate {file} with MSBuild"),
                    Some(file.to_owned()),
                    TaskAction::Restore,
                ));
            }
            let verb = match target.kind {
                TargetKind::Binary => ("run", TaskAction::Run),
                TargetKind::Test => ("test", TaskAction::Test),
                _ => continue,
            };
            let frameworks: Vec<Option<&str>> = if target.frameworks.len() > 1 {
                target.frameworks.iter().map(|f| Some(f.as_str())).collect()
            } else {
                vec![None]
            };
            for framework in frameworks {
                let (suffix, label) = match framework {
                    Some(f) => (format!("@{f}"), format!(" -f {f}")),
                    None => (String::new(), String::new()),
                };
                tasks.push(task(
                    format!("{}:{file}{suffix}", verb.0),
                    format!("dotnet {} {}{label}", verb.0, target.name),
                    Some(target.name.clone()),
                    verb.1,
                ));
            }
        }
        tasks.truncate(MAX_TASKS);
        Ok(tasks)
    }

    fn launch_profile(
        &self,
        project: &ProjectDescriptor,
        target: Option<&str>,
        profile: &str,
    ) -> Result<LaunchProfile, ProviderError> {
        crate::launch_settings::profile(project, target, profile)
    }

    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let unknown = || ProviderError::Invalid(format!("unknown .NET task `{}`", task.id));
        let parsed = parse_task(&task.id).ok_or_else(unknown)?;
        // Ids name files the provider discovered; anything else is refused.
        let file = match parsed.file {
            Some(file) => file.strip_prefix("sln:").unwrap_or(file).to_owned(),
            None => {
                let entries: Vec<&ProjectTarget> = project
                    .targets
                    .iter()
                    .filter(|t| t.kind == TargetKind::Solution)
                    .collect();
                let entries = if entries.is_empty() {
                    project.targets.iter().collect()
                } else {
                    entries
                };
                match entries.as_slice() {
                    [entry] => entry.package.clone().ok_or_else(unknown)?,
                    _ => {
                        return Err(ProviderError::Invalid(
                            "several solutions or projects here; pick one".into(),
                        ));
                    }
                }
            }
        };
        if !project
            .targets
            .iter()
            .any(|t| t.package.as_deref() == Some(file.as_str()))
        {
            return Err(unknown());
        }
        if let Some(framework) = parsed.framework
            && !project.targets.iter().any(|t| {
                t.package.as_deref() == Some(file.as_str())
                    && t.frameworks.iter().any(|f| f == framework)
            })
        {
            return Err(unknown());
        }
        let invocation = |args: Vec<String>| Invocation {
            program: PathBuf::from("dotnet"),
            args,
            cwd: project.root.clone(),
            env: dotnet_env(),
        };
        let parser = |results: Option<PathBuf>| -> Box<dyn OutputParser> {
            Box::new(DotnetParser {
                results,
                seen: HashSet::new(),
            })
        };
        if parsed.verb == "evaluate" {
            let path = project.root.join(&file);
            let lower = file.to_ascii_lowercase();
            let (false, true, Some(dir)) = (
                file.starts_with('/'),
                lower.ends_with(".csproj"),
                path.parent(),
            ) else {
                return Err(unknown());
            };
            let output = dir.join(EVALUATION_FILE);
            // MSBuild does not create the folder it writes the result to;
            // `obj` is the project's own intermediate folder.
            let folder = output.parent().map(Path::to_owned);
            let mut args = vec!["msbuild".to_owned(), file, "-nologo".to_owned()];
            args.extend(
                EVALUATED_PROPERTIES
                    .iter()
                    .map(|p| format!("-getProperty:{p}")),
            );
            args.push(format!("-getResultOutputFile:{}", output.display()));
            return Ok(TaskPlan {
                prepare: folder.map(Preparation::Folder).into_iter().collect(),
                invocation: invocation(args),
                parser: parser(None),
            });
        }
        let mtp_runner = mtp_test_runner(&project.root);
        if parsed.verb == "test" && !mtp_runner {
            // Microsoft.Testing.Platform applications run as programs:
            // `dotnet test` in VSTest mode refuses them from .NET 10.
            if let Some(csproj) = project_file(project, &file)
                && csproj.mtp
            {
                let dir = results_dir();
                let mut args = vec!["run".to_owned(), "--project".to_owned(), file];
                if let Some(framework) = parsed.framework {
                    args.extend(["--framework".to_owned(), framework.to_owned()]);
                }
                args.push("--".into());
                if let Some(switch) = csproj.trx_switch {
                    args.extend([
                        switch.to_owned(),
                        "--results-directory".to_owned(),
                        dir.to_string_lossy().into_owned(),
                    ]);
                }
                return Ok(TaskPlan {
                    prepare: Vec::new(),
                    invocation: invocation(args),
                    parser: parser(csproj.trx_switch.map(|_| dir)),
                });
            }
            let mtp_projects: Vec<&str> = project
                .targets
                .iter()
                .filter(|t| t.kind == TargetKind::Test)
                .filter_map(|t| t.package.as_deref())
                .filter(|f| project_file(project, f).is_some_and(|p| p.mtp))
                .collect();
            let whole = !file.to_ascii_lowercase().ends_with(".csproj");
            if whole && !mtp_projects.is_empty() {
                return Err(ProviderError::Invalid(format!(
                    "{} run on Microsoft.Testing.Platform, which `dotnet test` refuses \
                     unless global.json sets \"test\": {{\"runner\": \
                     \"Microsoft.Testing.Platform\"}}; run each project's own test task",
                    mtp_projects.join(", ")
                )));
            }
        }
        if parsed.verb == "test" && mtp_runner {
            // `dotnet test` on Microsoft.Testing.Platform: the file is
            // named by option, and TRX is asked for only when every test
            // project here understands the same switch.
            let dir = results_dir();
            let option = if file.to_ascii_lowercase().ends_with(".csproj") {
                "--project"
            } else {
                "--solution"
            };
            let mut args = vec!["test".to_owned(), option.to_owned(), file];
            if let Some(framework) = parsed.framework {
                args.extend(["--framework".to_owned(), framework.to_owned()]);
            }
            let all_trx = project
                .targets
                .iter()
                .filter(|t| t.kind == TargetKind::Test)
                .filter_map(|t| t.package.as_deref())
                .all(|f| {
                    project_file(project, f).is_some_and(|p| p.trx_switch == Some("--report-trx"))
                });
            let results = all_trx.then(|| {
                args.extend([
                    "--report-trx".to_owned(),
                    "--results-directory".to_owned(),
                    dir.to_string_lossy().into_owned(),
                ]);
                dir
            });
            return Ok(TaskPlan {
                prepare: Vec::new(),
                invocation: invocation(args),
                parser: parser(results),
            });
        }
        let mut args: Vec<String> = vec![parsed.verb.to_owned()];
        let mut results = None;
        match parsed.verb {
            "run" => args.extend(["--project".to_owned(), file]),
            "test" => {
                let dir = results_dir();
                args.extend([
                    file,
                    "--logger".into(),
                    "trx".into(),
                    "--results-directory".into(),
                    dir.to_string_lossy().into_owned(),
                ]);
                results = Some(dir);
            }
            _ => args.push(file),
        }
        if let Some(framework) = parsed.framework {
            args.extend(["--framework".to_owned(), framework.to_owned()]);
        }
        if parsed.verb != "run" {
            args.push("-nologo".into());
        }
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: invocation(args),
            parser: parser(results),
        })
    }

    fn builds_configurations(&self, _project: &ProjectDescriptor) -> bool {
        true
    }

    /// `--configuration`, before the program's own arguments.
    fn resolve_task_with(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
        options: &TaskOptions,
    ) -> Result<TaskPlan, ProviderError> {
        let mut plan = self.resolve_task(project, task)?;
        if let Some(configuration) = &options.configuration {
            let args = &mut plan.invocation.args;
            if !matches!(
                args.first().map(String::as_str),
                Some("build" | "run" | "test")
            ) {
                return Err(options.refuse_configuration(configuration));
            }
            let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
            args.splice(
                end..end,
                ["--configuration".to_owned(), configuration.clone()],
            );
        }
        Ok(plan)
    }
}

// ---- output parsing -----------------------------------------------------------------------

/// Reads MSBuild's diagnostic and `Project -> output` lines, and the TRX
/// files `dotnet test` wrote.
#[derive(Debug)]
pub struct DotnetParser {
    /// The run's own TRX folder, read and removed at the end.
    results: Option<PathBuf>,
    /// MSBuild may print a diagnostic more than once.
    seen: HashSet<String>,
}

impl OutputParser for DotnetParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if let Some(diagnostic) = msbuild_diagnostic(line) {
            if self.seen.insert(line.trim().to_owned()) {
                out.push(ParsedItem::Diagnostic(diagnostic));
            }
        } else if let Some(artifact) = output_line(line) {
            out.push(ParsedItem::Artifact(artifact));
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        let Some(dir) = self.results.take() else {
            return;
        };
        let Ok(read) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut files: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "trx"))
            .take(MAX_TRX_FILES)
            .collect();
        files.sort();
        for file in files {
            match read_small(&file, MAX_TRX) {
                Some(text) => match parse_trx(&text) {
                    Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                    Err(err) => out.push(ParsedItem::Malformed(format!("test results: {err}"))),
                },
                None => out.push(ParsedItem::Malformed(
                    "a test results file was too large to read".into(),
                )),
            }
        }
        // Only the folder this parser named, under the temporary folder.
        if dir.starts_with(std::env::temp_dir())
            && dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("sorite-trx-"))
        {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// `path(line,col[,endLine,endCol]): error CODE: message [project]`, or a
/// diagnostic with no position (`project.csproj : error NU1101: …`).
pub(crate) fn msbuild_diagnostic(line: &str) -> Option<TaskDiagnostic> {
    let line = line.trim();
    let (head, severity, tail) = [
        (": error ", TaskSeverity::Error),
        (": warning ", TaskSeverity::Warning),
    ]
    .into_iter()
    .find_map(|(marker, severity)| {
        line.split_once(marker)
            .map(|(head, tail)| (head, severity, tail))
    })?;
    let (code, message) = tail.split_once(": ")?;
    if code.is_empty() || code.contains(char::is_whitespace) {
        return None;
    }
    // Drop the trailing ` [/path/project.csproj]`.
    let message = match message.rsplit_once(" [") {
        Some((text, project)) if project.ends_with(']') => text,
        _ => message,
    };
    let head = head.trim_end();
    let (path, line_no, column) = match head.strip_suffix(')').and_then(|h| h.rsplit_once('(')) {
        Some((path, position)) => {
            let mut numbers = position.split(',').map(|n| n.trim().parse::<u32>().ok());
            let line_no = numbers.next()??;
            let column = numbers.next().flatten();
            (path, line_no, column)
        }
        None => (head, 0, None),
    };
    if path.is_empty() {
        return None;
    }
    Some(TaskDiagnostic {
        source: Some("msbuild".to_owned()),
        code: Some(code.to_owned()),
        path: PathBuf::from(path),
        line: line_no,
        column,
        severity,
        message: format!("{code}: {message}"),
    })
}

/// `  Name -> /absolute/path/Name.dll` (MSBuild's output summary line).
fn output_line(line: &str) -> Option<BuildArtifact> {
    let (name, path) = line.trim().split_once(" -> ")?;
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    let path = PathBuf::from(path.trim());
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if !path.is_absolute() || !matches!(extension.as_str(), "dll" | "exe") {
        return None;
    }
    Some(BuildArtifact {
        fresh: false,
        target: name.to_owned(),
        kind: extension,
        executable: path,
        test: false,
    })
}

/// Test results from a TRX (Visual Studio test results) file.
pub(crate) fn parse_trx(text: &str) -> Result<Vec<TestResult>, String> {
    let doc = parse_xml(text)?;
    // Test id → class, from the definitions: MSTest names a result by its
    // method only.
    let classes: BTreeMap<&str, &str> = doc
        .descendants()
        .filter(|n| n.has_tag_name("UnitTest"))
        .filter_map(|n| {
            let class = n
                .children()
                .find(|c| c.has_tag_name("TestMethod"))?
                .attribute("className")?;
            Some((n.attribute("id")?, class))
        })
        .collect();
    let mut results = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("UnitTestResult"))
    {
        let Some(name) = node.attribute("testName") else {
            continue;
        };
        let name = match node.attribute("testId").and_then(|id| classes.get(id)) {
            Some(class) if !name.starts_with(&format!("{class}.")) => format!("{class}.{name}"),
            _ => name.to_owned(),
        };
        let outcome = match node.attribute("outcome").unwrap_or_default() {
            "Passed" => TestOutcome::Passed,
            "NotExecuted" | "Inconclusive" | "Skipped" | "Pending" => TestOutcome::Skipped,
            _ => TestOutcome::Failed,
        };
        let text_of = |tag: &str| {
            node.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
        };
        let mut message = text_of("Message");
        if outcome == TestOutcome::Skipped && message.is_none() {
            message = text_of("Text");
        }
        let location = text_of("StackTrace").and_then(|trace| stack_location(&trace));
        results.push(TestResult {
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
        });
    }
    Ok(results)
}

/// The first `in /path/File.cs:line 12` frame of a .NET stack trace.
pub(crate) fn stack_location(trace: &str) -> Option<(PathBuf, u32)> {
    trace.lines().find_map(|frame| {
        let (_, rest) = frame.split_once(" in ")?;
        let (path, line) = rest.rsplit_once(":line ")?;
        let line: u32 = line.trim().parse().ok()?;
        let path = PathBuf::from(path.trim());
        // Library frames carry Source Link paths (`/_/src/…`) that are
        // absolute but not on this machine: the first frame whose file is.
        (path.is_absolute()
            && path
                .components()
                .all(|c| !matches!(c, Component::ParentDir))
            && path.is_file())
        .then_some((path, line))
    })
}

// ---- debugging --------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct DotnetDebug {
    id: ProviderId,
}

impl DotnetDebug {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.csharp/netcoredbg"),
        }
    }
}

impl LanguageProvider for DotnetDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }
    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let adapter = config
            .tools
            .get("netcoredbg")
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                ProviderError::Failed(
                    "netcoredbg was not found. Install it from https://github.com/Samsung/netcoredbg/releases, or set an override in the Development Environment view; Sorite does not download it.".into(),
                )
            })?;
        let cwd = match &config.request {
            DebugRequest::Module { .. } => return Err(DebugRequest::module_refused(".NET")),
            DebugRequest::Connect { .. } => return Err(DebugRequest::connect_refused(".NET")),
            DebugRequest::Page { .. } => return Err(DebugRequest::page_refused(".NET")),
            DebugRequest::Launch { program, .. } => {
                let assembly = program.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("dll") || e.eq_ignore_ascii_case("exe")
                });
                if !program.is_absolute() || !program.is_file() || !assembly {
                    return Err(ProviderError::Invalid(format!(
                        "{} is not a built assembly; build the project first",
                        program.display()
                    )));
                }
                config
                    .cwd
                    .clone()
                    .or_else(|| program.parent().map(Path::to_path_buf))
                    .unwrap_or_default()
            }
            DebugRequest::Attach { .. } => {
                config.check_attach_options()?;
                PathBuf::new()
            }
        };
        // netcoredbg's launch arguments (the `coreclr` configuration): an
        // assembly is started through the `dotnet` host it finds itself.
        let arguments = match &config.request {
            DebugRequest::Launch { program, args } => serde_json::json!({
                "name": config.name,
                "type": "coreclr",
                "request": "launch",
                "program": program,
                "args": args,
                "cwd": cwd,
                "env": config.env,
                "stopAtEntry": false,
                "console": "internalConsole",
                "justMyCode": true,
            }),
            DebugRequest::Attach { process_id } => serde_json::json!({ "processId": process_id }),
            DebugRequest::Module { .. }
            | DebugRequest::Connect { .. }
            | DebugRequest::Page { .. } => {
                unreachable!("modules, endpoints and pages are refused above")
            }
        };
        Ok(LaunchPlan {
            adapter: Invocation {
                program: adapter,
                args: vec!["--interpreter=vscode".into()],
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "coreclr".into(),
            adapter_version: config.tools.version("netcoredbg").map(str::to_owned),
            arguments,
            request: config.request.clone(),
            cwd,
            // netcoredbg may call property getters to show a value.
            locals_without_side_effects: false,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

#[cfg(test)]
mod tests;
