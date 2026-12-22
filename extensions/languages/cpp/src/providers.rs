//! C and C++ projects, compiler selection and clangd.
//!
//! A project is a CMake project (a `CMakeLists.txt` no other listfile
//! adds as a subdirectory), a Meson project (a `meson.build` that calls
//! `project()`), a folder with a Makefile and C or C++ sources, a folder
//! with only a `compile_commands.json`, or loose sources. Targets come
//! from the CMake File API codemodel or Meson's introspection files when
//! a configure wrote them (exact), otherwise from the build files read as
//! text, with whatever needs evaluation reported as unresolved.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::model::{self, CmakeKind};
use crate::read_small;
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProjectTarget, ProviderError,
    ProviderId, ProviderRole, ResolvedTools, RootMarker, TargetKind, ToolchainCandidate,
    ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};
use ide_language_api::project_model::ProjectFacts;

/// Loose source files read for a `main` per discovery.
const MAX_LOOSE_FILES: usize = 64;

pub(crate) fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

/// The build folder of each built-in configuration (relative to the
/// project). `build` is where clangd looks for the compile database.
pub(crate) const CONFIGURATIONS: &[(&str, &str)] = &[
    ("Debug", "build"),
    ("Release", "build-release"),
    ("ASan", "build-asan"),
];

pub(crate) fn build_dir(config: &str) -> Option<&'static str> {
    CONFIGURATIONS
        .iter()
        .find(|(c, _)| *c == config)
        .map(|(_, d)| *d)
}

/// Which build system a project uses; recorded as the package target's
/// first framework so tasks know without reading again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    Cmake,
    Meson,
    Make,
    Database,
    Standalone,
}

impl System {
    pub(crate) fn label(self) -> &'static str {
        match self {
            System::Cmake => "CMake",
            System::Meson => "Meson",
            System::Make => "Make",
            System::Database => "compile_commands.json",
            System::Standalone => "standalone",
        }
    }

    pub(crate) fn of(project: &ProjectDescriptor) -> Option<System> {
        let first = project.targets.first().and_then(|t| t.frameworks.first())?;
        [
            System::Cmake,
            System::Meson,
            System::Make,
            System::Database,
            System::Standalone,
        ]
        .into_iter()
        .find(|s| s.label() == first)
    }
}

pub(crate) const MAKEFILES: &[&str] = &["GNUmakefile", "makefile", "Makefile"];

fn is_under(path: &str, dir: &str) -> bool {
    dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/"))
}

pub(crate) fn relative_to(path: &str, root: &str) -> String {
    if path == root {
        ".".into()
    } else if root.is_empty() {
        path.to_owned()
    } else {
        path.strip_prefix(&format!("{root}/"))
            .unwrap_or(path)
            .to_owned()
    }
}

#[derive(Debug)]
pub(crate) struct CppProjects {
    id: ProviderId,
}

impl CppProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.cpp/project"),
        }
    }
}

const MARKERS: &[RootMarker] = &[
    RootMarker::File("CMakeLists.txt"),
    RootMarker::File("meson.build"),
    RootMarker::File("compile_commands.json"),
];

struct Found {
    root: String,
    system: System,
    targets: Vec<ProjectTarget>,
    cpp: bool,
    facts: ProjectFacts,
}

impl LanguageProvider for CppProjects {
    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![std::sync::Arc::new(crate::relations::CmakeSubdirectories)]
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
            RootMarker::File("CMakeLists.txt"),
            RootMarker::File("CMakePresets.json"),
            RootMarker::File("CMakeUserPresets.json"),
            RootMarker::File("meson.build"),
            RootMarker::File("Makefile"),
            RootMarker::File("makefile"),
            RootMarker::File("GNUmakefile"),
            // Written by every configure (with the File API reply).
            RootMarker::File("compile_commands.json"),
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
        crate::project_facts::next_step(project, done).map_err(ProviderError::Invalid)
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
        // Build folders (a CMake cache or Meson introspection inside) and
        // fetched dependencies are never projects.
        let mut generated: BTreeSet<String> = BTreeSet::new();
        for entry in &snapshot.entries {
            let name = entry.file_name();
            if name == "CMakeCache.txt" || (entry.is_dir && name == "meson-info") {
                generated.insert(entry.folder().to_owned());
            }
            if entry.is_dir && matches!(name, "_deps" | "CMakeFiles" | ".cache") {
                generated.insert(entry.path.clone());
            }
        }
        let in_generated = |path: &str| generated.iter().any(|g| is_under(path, g));
        let mut cmake: Vec<String> = Vec::new();
        let mut meson: Vec<String> = Vec::new();
        let mut make: Vec<String> = Vec::new();
        let mut databases: Vec<String> = Vec::new();
        let mut sources: Vec<String> = Vec::new();
        for entry in snapshot.files() {
            cancel.check()?;
            if in_generated(&entry.path) {
                continue;
            }
            let dir = entry.folder().to_owned();
            match entry.file_name() {
                "CMakeLists.txt" => cmake.push(dir),
                "meson.build" => meson.push(dir),
                "compile_commands.json" => databases.push(dir),
                n if MAKEFILES.contains(&n) => {
                    if !make.contains(&dir) {
                        make.push(dir);
                    }
                }
                n if model::is_c_source(n) || model::is_cpp_source(n) => {
                    sources.push(entry.path.clone());
                }
                _ => {}
            }
        }
        let depth = |d: &String| d.split('/').filter(|p| !p.is_empty()).count();
        cmake.sort_by_key(depth);
        meson.sort_by_key(depth);
        make.sort_by_key(depth);

        let mut found: Vec<Found> = Vec::new();
        let mut covered: Vec<String> = Vec::new();
        for dir in &cmake {
            cancel.check()?;
            if covered.contains(dir) {
                continue;
            }
            let root = snapshot.absolute(dir);
            let listfiles = model::read_cmake(&root);
            for sub in &listfiles.dirs {
                covered.push(if dir.is_empty() {
                    sub.clone()
                } else if sub.is_empty() {
                    dir.clone()
                } else {
                    format!("{dir}/{sub}")
                });
            }
            let cpp = listfiles.languages.iter().any(|l| l == "CXX")
                || (!listfiles.languages.iter().any(|l| l == "C")
                    && sources
                        .iter()
                        .any(|s| is_under(s, dir) && model::is_cpp_source(s)));
            let presets = model::read_presets(&root).ok().flatten();
            let facts = crate::project_facts::cmake_facts(&root, &listfiles, presets.as_ref());
            found.push(Found {
                root: dir.clone(),
                system: System::Cmake,
                targets: cmake_targets(&root, listfiles, cpp),
                cpp,
                facts,
            });
        }
        for dir in &meson {
            let root = snapshot.absolute(dir);
            if found.iter().any(|f| is_under(dir, &f.root))
                || !read_small(&root.join("meson.build")).is_some_and(|t| t.contains("project("))
            {
                continue;
            }
            let files = model::read_meson(&root);
            let cpp = files.languages.iter().any(|l| l == "cpp");
            let facts = crate::project_facts::meson_facts(&root, &files);
            found.push(Found {
                root: dir.clone(),
                system: System::Meson,
                targets: meson_targets(&root, files, cpp),
                cpp,
                facts,
            });
        }
        for dir in &make {
            if found.iter().any(|f| is_under(dir, &f.root)) {
                continue;
            }
            let own: Vec<&String> = sources.iter().filter(|s| is_under(s, dir)).collect();
            if own.is_empty() {
                // A Makefile in a project of another language.
                continue;
            }
            let root = snapshot.absolute(dir);
            let cpp = own.iter().any(|s| model::is_cpp_source(s));
            found.push(Found {
                root: dir.clone(),
                system: System::Make,
                targets: make_targets(&root, cpp),
                cpp,
                facts: crate::project_facts::other_facts(&root),
            });
        }
        for dir in &databases {
            if found.iter().any(|f| is_under(dir, &f.root)) {
                continue;
            }
            let root = snapshot.absolute(dir);
            let cpp = sources
                .iter()
                .any(|s| is_under(s, dir) && model::is_cpp_source(s));
            let mut package = package_target(System::Database, &root, cpp, None);
            package.unresolved.push(
                "no CMake, Meson or Makefile here: Sorite offers no build tasks, and clangd uses this compile database".into(),
            );
            found.push(Found {
                root: dir.clone(),
                system: System::Database,
                targets: vec![package],
                cpp,
                facts: crate::project_facts::other_facts(&root),
            });
        }
        // Loose sources in no project: the shallowest folders that hold
        // them, each source with a `main` a runnable target.
        let mut loose: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in &sources {
            if found.iter().any(|f| is_under(file, &f.root)) {
                continue;
            }
            let dir = file.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
            let parent = loose.keys().find(|k| is_under(&dir, k)).cloned();
            loose
                .entry(parent.unwrap_or(dir))
                .or_default()
                .push(file.clone());
        }
        let mut read = 0;
        for (dir, files) in loose {
            let cpp = files.iter().any(|f| model::is_cpp_source(f));
            let root = snapshot.absolute(&dir);
            let mut targets = vec![package_target(System::Standalone, &root, cpp, None)];
            for file in &files {
                if read >= MAX_LOOSE_FILES {
                    targets[0].unresolved.push(format!(
                        "only the first {MAX_LOOSE_FILES} loose files are read for a main function"
                    ));
                    break;
                }
                read += 1;
                if read_small(&snapshot.absolute(file)).is_some_and(|t| has_main(&t)) {
                    targets.push(ProjectTarget {
                        name: relative_to(file, &dir),
                        kind: TargetKind::Binary,
                        package: Some(".".into()),
                        frameworks: vec!["standalone".into()],
                        ..ProjectTarget::default()
                    });
                }
            }
            found.push(Found {
                facts: crate::project_facts::other_facts(&root),
                root: dir,
                system: System::Standalone,
                targets,
                cpp,
            });
        }

        let mut out: Vec<ProjectDescriptor> = found
            .into_iter()
            .map(|f| ProjectDescriptor {
                id: format!(
                    "{}#{}",
                    self.id,
                    if f.root.is_empty() { "." } else { &f.root }
                ),
                provider: self.id.clone(),
                root: snapshot.absolute(&f.root),
                language: LanguageId::new(if f.cpp { "cpp" } else { "c" }),
                model: f.facts,
                toolchain: None,
                targets: {
                    debug_assert_eq!(
                        f.targets
                            .first()
                            .and_then(|t| t.frameworks.first())
                            .map(String::as_str),
                        Some(f.system.label())
                    );
                    f.targets
                },
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

pub(crate) fn has_main(text: &str) -> bool {
    regex::Regex::new(r"(?m)^\s*(?:int|void|auto)\s+(?:w?main|wWinMain)\s*\(")
        .expect("valid")
        .is_match(text)
}

/// The project as a whole: build system first, then what is known about
/// how it builds.
fn package_target(system: System, root: &Path, cpp: bool, name: Option<String>) -> ProjectTarget {
    let mut frameworks = vec![
        system.label().to_owned(),
        if cpp { "C++" } else { "C" }.into(),
    ];
    let mut unresolved = Vec::new();
    let build = root.join("build");
    match model::find_compile_database(root) {
        Some(path) => match model::read_compile_database(&path, &build) {
            Ok(db) => {
                let mut text = format!("compile_commands.json ({} files", db.entries);
                if !db.standards.is_empty() {
                    text.push_str(&format!(", {}", db.standards.join(", ")));
                }
                if !db.compilers.is_empty() {
                    text.push_str(&format!(", {}", db.compilers.join(", ")));
                }
                if db.generated > 0 {
                    text.push_str(&format!(", {} generated", db.generated));
                }
                text.push(')');
                frameworks.push(text);
            }
            Err(e) => unresolved.push(e),
        },
        None if matches!(system, System::Cmake | System::Meson) => unresolved.push(
            "no compile_commands.json yet: configure the Debug build; until then clangd guesses compile flags".into(),
        ),
        None => unresolved.push(
            "no compile_commands.json: clangd guesses compile flags (a tool such as Bear can write one for Make builds)".into(),
        ),
    }
    ProjectTarget {
        name: name.unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(root)".into())
        }),
        kind: TargetKind::Package,
        package: Some(".".into()),
        frameworks,
        references: Vec::new(),
        unresolved,
    }
}

fn cmake_targets(root: &Path, listfiles: model::CmakeProject, cpp: bool) -> Vec<ProjectTarget> {
    let mut package = package_target(System::Cmake, root, cpp, listfiles.name.clone());
    match model::read_presets(root) {
        Ok(Some(presets)) => {
            for (name, _, arch) in &presets.configure {
                package.frameworks.push(match arch {
                    Some(a) => format!("preset {name} ({a})"),
                    None => format!("preset {name}"),
                });
            }
        }
        Ok(None) => {}
        Err(e) => package.unresolved.push(e),
    }
    package
        .unresolved
        .extend(listfiles.unresolved.iter().cloned());
    let mut out = vec![package];
    let is_test = |name: &str, frameworks: &[String]| {
        listfiles.tests.iter().any(|t| t == name) || !frameworks.is_empty()
    };
    // Exact targets when the Debug configure wrote a codemodel.
    let build = root.join("build");
    match model::read_codemodel(&build, None) {
        Ok(targets) => {
            out[0].frameworks.push("configured (build)".into());
            for t in targets {
                let statics = listfiles.targets.iter().find(|s| s.name == t.name);
                let frameworks = statics.map(|s| s.frameworks.clone()).unwrap_or_default();
                let kind = match t.kind.as_str() {
                    "EXECUTABLE" if is_test(&t.name, &frameworks) => TargetKind::Test,
                    "EXECUTABLE" => TargetKind::Binary,
                    "STATIC_LIBRARY" | "SHARED_LIBRARY" | "MODULE_LIBRARY" | "OBJECT_LIBRARY"
                    | "INTERFACE_LIBRARY" => TargetKind::Library,
                    _ => continue,
                };
                let mut shown = frameworks;
                shown.extend(t.languages.iter().cloned());
                shown.push(format!(
                    "{} include folders, {} defines",
                    t.includes, t.defines
                ));
                out.push(ProjectTarget {
                    name: t.name,
                    kind,
                    package: Some(statics.map_or_else(|| ".".into(), |s| dir_or_dot(&s.dir))),
                    frameworks: shown,
                    references: Vec::new(),
                    unresolved: Vec::new(),
                });
            }
        }
        Err(_) => {
            out[0].unresolved.push(
                "targets read from CMakeLists.txt; configure to see exactly what CMake builds"
                    .into(),
            );
            for t in &listfiles.targets {
                let kind = match t.kind {
                    CmakeKind::Executable if is_test(&t.name, &t.frameworks) => TargetKind::Test,
                    CmakeKind::Executable => TargetKind::Binary,
                    CmakeKind::Library => TargetKind::Library,
                };
                out.push(ProjectTarget {
                    name: t.name.clone(),
                    kind,
                    package: Some(dir_or_dot(&t.dir)),
                    frameworks: t.frameworks.clone(),
                    references: Vec::new(),
                    unresolved: if t.conditional {
                        vec!["declared inside if(): CMake decides whether it exists".into()]
                    } else {
                        Vec::new()
                    },
                });
            }
        }
    }
    out
}

fn dir_or_dot(dir: &str) -> String {
    if dir.is_empty() {
        ".".into()
    } else {
        dir.to_owned()
    }
}

fn meson_targets(root: &Path, files: model::MesonProject, cpp: bool) -> Vec<ProjectTarget> {
    let mut package = package_target(System::Meson, root, cpp, files.name.clone());
    package.unresolved.extend(files.unresolved.iter().cloned());
    let mut out = vec![package];
    match model::read_meson_targets(&root.join("build")) {
        Ok(targets) => {
            out[0].frameworks.push("configured (build)".into());
            for t in targets {
                let kind = match t.kind.as_str() {
                    "executable" if files.tests.iter().any(|x| x == &t.name) => TargetKind::Test,
                    "executable" => TargetKind::Binary,
                    k if k.contains("library") => TargetKind::Library,
                    _ => continue,
                };
                out.push(ProjectTarget {
                    name: t.name,
                    kind,
                    package: Some(".".into()),
                    ..ProjectTarget::default()
                });
            }
        }
        Err(_) => {
            out[0].unresolved.push(
                "targets read from meson.build; set up the build to see exactly what Meson builds"
                    .into(),
            );
            for (name, executable) in &files.targets {
                out.push(ProjectTarget {
                    name: name.clone(),
                    kind: if *executable {
                        TargetKind::Binary
                    } else {
                        TargetKind::Library
                    },
                    package: Some(".".into()),
                    ..ProjectTarget::default()
                });
            }
        }
    }
    if !files.tests.is_empty() {
        out.push(ProjectTarget {
            name: "meson tests".into(),
            kind: TargetKind::Test,
            package: Some(".".into()),
            frameworks: files.tests.clone(),
            ..ProjectTarget::default()
        });
    }
    out
}

fn make_targets(root: &Path, cpp: bool) -> Vec<ProjectTarget> {
    let mut package = package_target(System::Make, root, cpp, None);
    package
        .unresolved
        .push("Make targets are listed as written; what they build is known only to Make".into());
    vec![package]
}

/// The Makefile of a folder, in GNU Make's search order.
pub(crate) fn makefile(root: &Path) -> Option<PathBuf> {
    MAKEFILES.iter().map(|n| root.join(n)).find(|p| p.is_file())
}

// ---- compilers ---------------------------------------------------------------------

/// Compiler tool ids in the order a platform prefers them when the
/// project chose none.
pub(crate) fn compiler_order() -> &'static [&'static str] {
    if cfg!(windows) {
        &["cl", "clang", "gcc"]
    } else if cfg!(target_os = "macos") {
        &["clang", "gcc"]
    } else {
        &["gcc", "clang"]
    }
}

/// The C++ driver next to a C compiler: `gcc-13` -> `g++-13`, `clang`
/// -> `clang++`; `cl` compiles both.
pub(crate) fn cxx_for(c: &Path) -> PathBuf {
    let Some(name) = c.file_name().and_then(|n| n.to_str()) else {
        return c.to_path_buf();
    };
    let cxx = if let Some(rest) = name.strip_prefix("gcc") {
        format!("g++{rest}")
    } else if let Some(rest) = name.strip_prefix("clang") {
        if rest.starts_with("++") {
            name.to_owned()
        } else {
            format!("clang++{rest}")
        }
    } else if let Some(rest) = name.strip_prefix("cc") {
        format!("c++{rest}")
    } else {
        name.to_owned()
    };
    c.with_file_name(cxx)
}

fn is_compiler_name(name: &str) -> bool {
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    stem == "cl"
        || stem == "cc"
        || stem == "c++"
        || stem.starts_with("gcc")
        || stem.starts_with("g++")
        || stem.starts_with("clang")
            && !stem.starts_with("clangd")
            && !stem.starts_with("clang-format")
            && !stem.starts_with("clang-tidy")
}

#[derive(Debug)]
pub(crate) struct CppToolchain {
    id: ProviderId,
}

impl CppToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.cpp/toolchain"),
        }
    }
}

impl LanguageProvider for CppToolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }

    fn toolchain_candidates(
        &self,
        _project: &ProjectDescriptor,
        tools: &ResolvedTools,
    ) -> Vec<ToolchainCandidate> {
        compiler_order()
            .iter()
            .flat_map(|tool| {
                tools.all(tool).iter().map(move |t| ToolchainCandidate {
                    label: format!("{} ({})", tool_name(tool), t.label),
                    path: t.path.clone(),
                    problem: None,
                })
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
        let named = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_compiler_name);
        if !named || !path.is_file() {
            return Err(ProviderError::Invalid(format!(
                "{} is not a GCC, Clang or MSVC compiler driver",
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
            return Ok(if selected.is_file() {
                ToolchainStatus::Found {
                    name: "compiler".into(),
                    path: selected,
                    version: Some("selected".into()),
                }
            } else {
                ToolchainStatus::Missing {
                    name: "compiler".into(),
                    guidance: format!(
                        "The selected compiler {} no longer exists. Select another one.",
                        selected.display()
                    ),
                }
            });
        }
        for tool in compiler_order() {
            if let Some(t) = request.tools.all(tool).first() {
                return Ok(ToolchainStatus::Found {
                    name: tool_name(tool).into(),
                    path: t.path.clone(),
                    version: Some(t.label.clone()),
                });
            }
        }
        Ok(ToolchainStatus::Missing {
            name: "compiler".into(),
            guidance: "No C or C++ compiler was found. Install GCC or Clang from your system packages, the Xcode command line tools on macOS (xcode-select --install), or Visual Studio Build Tools with the C++ workload on Windows. Sorite does not install compilers.".into(),
        })
    }
}

fn tool_name(tool: &str) -> &'static str {
    match tool {
        "cl" => "MSVC",
        "clang" => "Clang",
        _ => "GCC",
    }
}

// ---- clangd ------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct Clangd {
    id: ProviderId,
}

impl Clangd {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.cpp/clangd"),
        }
    }
}

impl LanguageProvider for Clangd {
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
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    /// clangd follows a selected configuration by reading that
    /// configuration's compile database: a CMake preset's `binaryDir`, or
    /// the build folder of a built-in configuration (`build`,
    /// `build-release`, `build-asan`). Applied only when the database
    /// exists (configure first); otherwise clangd keeps its default and
    /// results say the selection is not applied.
    fn apply_selection(
        &self,
        project: &ProjectDescriptor,
        selected: &[(String, String)],
        server: &mut ide_language_api::ServerConfig,
    ) -> Vec<String> {
        let Some((_, config)) = selected.iter().find(|(k, _)| k == "project.configuration") else {
            return Vec::new();
        };
        let dir = crate::model::preset_binary_dir(&project.root, config)
            .or_else(|| build_dir(config).map(|d| project.root.join(d)));
        let Some(dir) = dir.filter(|d| d.join("compile_commands.json").is_file()) else {
            return Vec::new();
        };
        server
            .args
            .retain(|a| !a.starts_with("--compile-commands-dir"));
        server
            .args
            .push(format!("--compile-commands-dir={}", dir.display()));
        vec!["project.configuration".to_owned()]
    }
    fn semantic(&self) -> Result<ide_language_api::prelude::SemanticConfig, ProviderError> {
        use ide_language_api::{Capability, CapabilitySet};
        Ok(ide_language_api::prelude::SemanticConfig {
            server: crate::clangd(),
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
mod tests;
