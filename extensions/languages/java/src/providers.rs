//! Java projects, JDK selection and JDT LS settings.
//!
//! A project is one build: a Maven reactor (the top `pom.xml` and its
//! modules), a Gradle build (a settings script and its included
//! projects, or a lone build script), or loose sources with no build
//! file. Each module is a package target; each class with a `main`
//! method is a binary target; each module with test sources is a test
//! target. Sources are read as text to find main classes, bounded in
//! count and size.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::model::{self, Pom};
use crate::read_small;
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProjectTarget, ProviderError,
    ProviderId, ProviderRole, ResolvedTools, RootMarker, TargetKind, ToolchainCandidate,
    ToolchainRequest, ToolchainStatus, WorkspaceSnapshot,
};

/// Build files parsed per discovery.
const MAX_BUILD_FILES: usize = 512;
/// Source files read per discovery to find main classes.
const MAX_SOURCES_READ: usize = 4000;
/// Modules followed from one reactor or settings script.
const MAX_MODULES: usize = 256;

pub(crate) fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

const JAVA_MARKERS: &[RootMarker] = &[
    RootMarker::File("pom.xml"),
    RootMarker::File("settings.gradle"),
    RootMarker::File("settings.gradle.kts"),
    RootMarker::File("build.gradle"),
    RootMarker::File("build.gradle.kts"),
];

/// How a project is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildKind {
    Maven,
    Gradle,
    /// Loose sources: `javac` and the source launcher.
    Standalone,
}

impl BuildKind {
    /// What a project folder says it is (a reactor root, a Gradle build or
    /// neither).
    pub(crate) fn of(root: &Path) -> BuildKind {
        if root.join("pom.xml").is_file() {
            BuildKind::Maven
        } else if [
            "settings.gradle",
            "settings.gradle.kts",
            "build.gradle",
            "build.gradle.kts",
        ]
        .iter()
        .any(|f| root.join(f).is_file())
        {
            BuildKind::Gradle
        } else {
            BuildKind::Standalone
        }
    }
}

/// One module of a build, relative to the workspace folder.
#[derive(Debug, Clone, Default)]
struct Module {
    dir: String,
    name: String,
    release: Option<String>,
    spring_boot: bool,
    /// Gradle's `application { mainClass }`.
    application_main: Option<String>,
    /// Folders of the modules it depends on.
    depends_on: Vec<String>,
    source_root: String,
    test_root: String,
    unresolved: Vec<String>,
}

#[derive(Debug, Clone)]
struct Build {
    root: String,
    modules: Vec<Module>,
}

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() || dir == "." {
        rest.to_owned()
    } else if rest.is_empty() || rest == "." {
        dir.to_owned()
    } else {
        format!("{dir}/{rest}")
    }
}

/// `a/./b/../c` -> `a/c`; `None` when it leaves the workspace folder.
fn normalize(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            p => out.push(p),
        }
    }
    Some(out.join("/"))
}

fn relative_to(dir: &str, root: &str) -> String {
    if root.is_empty() {
        return if dir.is_empty() {
            ".".into()
        } else {
            dir.to_owned()
        };
    }
    match dir.strip_prefix(root) {
        Some("") => ".".into(),
        Some(rest) => rest.trim_start_matches('/').to_owned(),
        None => dir.to_owned(),
    }
}

fn is_under(path: &str, dir: &str) -> bool {
    dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/"))
}

fn last_name(dir: &str, fallback: &str) -> String {
    dir.rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

#[derive(Debug)]
pub(crate) struct JavaProjects {
    id: ProviderId,
}

impl JavaProjects {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.java/project"),
        }
    }
}

struct Discovery<'a> {
    snapshot: &'a WorkspaceSnapshot,
    files: HashSet<&'a str>,
    cancel: &'a CancelToken,
    read: usize,
}

impl Discovery<'_> {
    fn text(&mut self, rel: &str) -> Option<String> {
        if self.read >= MAX_BUILD_FILES {
            return None;
        }
        self.read += 1;
        read_small(&self.snapshot.absolute(rel))
    }

    fn maven(&mut self, pom_dirs: &BTreeSet<String>) -> Result<Vec<Build>, ProviderError> {
        let mut poms: BTreeMap<String, Result<Pom, String>> = BTreeMap::new();
        for dir in pom_dirs {
            self.cancel.check()?;
            let parsed = match self.text(&join(dir, "pom.xml")) {
                Some(text) => model::parse_pom(&text),
                None => Err("too large or unreadable".into()),
            };
            poms.insert(dir.clone(), parsed);
        }
        let module_dirs = |dir: &str, pom: &Pom| -> Vec<String> {
            pom.modules
                .iter()
                .filter_map(|m| normalize(&join(dir, m.trim_end_matches("/pom.xml"))))
                .collect()
        };
        let children: HashSet<String> = poms
            .iter()
            .filter_map(|(dir, pom)| pom.as_ref().ok().map(|p| module_dirs(dir, p)))
            .flatten()
            .collect();
        let mut builds = Vec::new();
        for root in poms.keys().filter(|d| !children.contains(*d)) {
            let mut modules: Vec<Module> = Vec::new();
            let mut queue = vec![root.clone()];
            let mut seen = HashSet::new();
            while let Some(dir) = queue.pop() {
                if modules.len() >= MAX_MODULES || !seen.insert(dir.clone()) {
                    continue;
                }
                let module = match poms.get(&dir) {
                    Some(Ok(pom)) => {
                        let mut next: Vec<String> = module_dirs(&dir, pom);
                        next.reverse();
                        queue.extend(next);
                        Module {
                            name: pom
                                .artifact_id
                                .clone()
                                .unwrap_or_else(|| last_name(&dir, "project")),
                            release: pom.release.clone(),
                            spring_boot: pom.spring_boot,
                            depends_on: pom.dependencies.clone(),
                            source_root: join(
                                &dir,
                                pom.source_dir.as_deref().unwrap_or("src/main/java"),
                            ),
                            test_root: join(
                                &dir,
                                pom.test_source_dir.as_deref().unwrap_or("src/test/java"),
                            ),
                            unresolved: pom.unresolved.clone(),
                            dir: dir.clone(),
                            application_main: None,
                        }
                    }
                    Some(Err(err)) => Module {
                        name: last_name(&dir, "project"),
                        unresolved: vec![format!("pom.xml could not be read: {err}")],
                        source_root: join(&dir, "src/main/java"),
                        test_root: join(&dir, "src/test/java"),
                        dir: dir.clone(),
                        ..Module::default()
                    },
                    None => {
                        if let Some(parent) = modules.first_mut() {
                            parent
                                .unresolved
                                .push(format!("module {dir} has no pom.xml"));
                        }
                        continue;
                    }
                };
                modules.push(module);
            }
            // Dependencies by artifact id -> module folders of this build.
            let by_name: BTreeMap<String, String> = modules
                .iter()
                .map(|m| (m.name.clone(), m.dir.clone()))
                .collect();
            for module in &mut modules {
                module.depends_on = module
                    .depends_on
                    .iter()
                    .filter_map(|a| by_name.get(a).cloned())
                    .collect();
            }
            builds.push(Build {
                root: root.clone(),
                modules,
            });
        }
        Ok(builds)
    }

    fn gradle(
        &mut self,
        settings_dirs: &BTreeSet<(String, String)>,
        build_scripts: &BTreeMap<String, String>,
        taken: &[String],
    ) -> Result<Vec<Build>, ProviderError> {
        let mut builds = Vec::new();
        let mut claimed: HashSet<String> = HashSet::new();
        for (dir, file) in settings_dirs {
            self.cancel.check()?;
            if taken.contains(dir) {
                continue;
            }
            let settings = self
                .text(&join(dir, file))
                .map(|t| model::parse_settings(&t))
                .unwrap_or_default();
            let mut dirs = vec![dir.clone()];
            dirs.extend(
                settings
                    .includes
                    .iter()
                    .filter_map(|i| normalize(&join(dir, i)))
                    .take(MAX_MODULES),
            );
            let mut modules = Vec::new();
            for (i, module_dir) in dirs.iter().enumerate() {
                let present = self
                    .files
                    .iter()
                    .any(|f| is_under(f, module_dir) && f.len() > module_dir.len());
                if !present {
                    continue;
                }
                claimed.insert(module_dir.clone());
                let script = build_scripts.get(module_dir).cloned();
                let build = script
                    .and_then(|s| self.text(&join(module_dir, &s)))
                    .map(|t| model::parse_gradle_build(&t))
                    .unwrap_or_default();
                let mut unresolved = Vec::new();
                if i == 0 {
                    unresolved.extend(settings.unresolved.iter().cloned());
                }
                modules.push(Module {
                    name: if i == 0 {
                        settings
                            .root_name
                            .clone()
                            .unwrap_or_else(|| last_name(module_dir, "project"))
                    } else {
                        last_name(module_dir, "project")
                    },
                    spring_boot: build.spring_boot,
                    application_main: build.main_class.filter(|_| build.application),
                    depends_on: build
                        .project_dependencies
                        .iter()
                        .filter_map(|d| normalize(&join(dir, d)))
                        .collect(),
                    source_root: join(module_dir, "src/main/java"),
                    test_root: join(module_dir, "src/test/java"),
                    unresolved,
                    dir: module_dir.clone(),
                    release: None,
                });
            }
            builds.push(Build {
                root: dir.clone(),
                modules,
            });
        }
        // A build script that no settings script includes is a build of
        // its own.
        for (dir, script) in build_scripts {
            self.cancel.check()?;
            if claimed.contains(dir) || taken.contains(dir) {
                continue;
            }
            let build = self
                .text(&join(dir, script))
                .map(|t| model::parse_gradle_build(&t))
                .unwrap_or_default();
            builds.push(Build {
                root: dir.clone(),
                modules: vec![Module {
                    name: last_name(dir, "project"),
                    spring_boot: build.spring_boot,
                    application_main: build.main_class.filter(|_| build.application),
                    source_root: join(dir, "src/main/java"),
                    test_root: join(dir, "src/test/java"),
                    dir: dir.clone(),
                    ..Module::default()
                }],
            });
        }
        Ok(builds)
    }

    /// Main classes under `source_root`: `(fully qualified name, Spring
    /// Boot application)`.
    fn main_classes(&mut self, source_root: &str, budget: &mut usize) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let base = self.snapshot.absolute(source_root);
        for file in java_sources(&base, *budget, self.cancel) {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            let Some(text) = read_small(&file) else {
                continue;
            };
            let facts = model::scan_source(&text);
            if !facts.main {
                continue;
            }
            let stem = file
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let fqn = match &facts.package {
                Some(p) => format!("{p}.{stem}"),
                None => stem,
            };
            out.push((fqn, facts.spring_boot));
        }
        out
    }
}

/// Build output and tool folders never searched for sources.
const SKIP_DIRS: &[&str] = &[
    "target",
    "build",
    "out",
    "bin",
    "node_modules",
    ".git",
    ".gradle",
    ".idea",
];
/// Folders deep a source tree is followed.
const MAX_SOURCE_DEPTH: usize = 24;

/// `.java` files below `dir`, sorted, at most `limit`, read from disk
/// (package trees are deeper than the workspace snapshot goes). Hidden
/// and build-output folders are skipped, and so is a folder with its own
/// build file (another build's sources).
pub(crate) fn java_sources(dir: &Path, limit: usize, cancel: &CancelToken) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut folders = 0;
    while let Some((folder, depth)) = stack.pop() {
        folders += 1;
        if out.len() >= limit || folders > 20_000 || cancel.is_cancelled() {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut children: Vec<(PathBuf, bool)> = entries
            .flatten()
            .filter_map(|e| Some((e.path(), e.file_type().ok()?.is_dir())))
            .collect();
        children.sort();
        for (path, is_dir) in children.into_iter().rev() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if is_dir {
                let own_build = JAVA_MARKERS.iter().any(|m| match m {
                    RootMarker::File(f) => path.join(f).is_file(),
                    _ => false,
                });
                if depth < MAX_SOURCE_DEPTH
                    && !name.starts_with('.')
                    && !SKIP_DIRS.contains(&name.as_str())
                    && !own_build
                {
                    stack.push((path, depth + 1));
                }
            } else if name.ends_with(".java") {
                out.push(path);
            }
        }
    }
    out.sort();
    out.truncate(limit);
    out
}

fn targets(discovery: &mut Discovery<'_>, build: &Build, budget: &mut usize) -> Vec<ProjectTarget> {
    let mut packages = Vec::new();
    let mut binaries = Vec::new();
    let mut tests = Vec::new();
    for module in &build.modules {
        let package = relative_to(&module.dir, &build.root);
        let mut frameworks: Vec<String> =
            module.release.iter().map(|r| format!("java{r}")).collect();
        if module.spring_boot {
            frameworks.push("spring-boot".into());
        }
        packages.push(ProjectTarget {
            name: module.name.clone(),
            kind: TargetKind::Package,
            package: Some(package.clone()),
            frameworks,
            references: module
                .depends_on
                .iter()
                .filter_map(|d| build.modules.iter().find(|m| &m.dir == d))
                .map(|m| m.name.clone())
                .collect(),
            unresolved: module.unresolved.clone(),
        });
        let mains = discovery.main_classes(&module.source_root, budget);
        let mut names: BTreeSet<String> = BTreeSet::new();
        for (fqn, spring) in mains {
            names.insert(fqn.clone());
            binaries.push(ProjectTarget {
                name: fqn.clone(),
                kind: TargetKind::Binary,
                package: Some(package.clone()),
                frameworks: {
                    let mut f = Vec::new();
                    if spring || (module.spring_boot && build.modules.len() == 1) {
                        f.push("spring-boot".to_owned());
                    }
                    if module.application_main.as_deref() == Some(fqn.as_str()) {
                        f.push("application".to_owned());
                    }
                    f
                },
                ..Default::default()
            });
        }
        // The application plugin's main class, also when its source is
        // generated or elsewhere.
        if let Some(main) = &module.application_main
            && !names.contains(main)
        {
            binaries.push(ProjectTarget {
                name: main.clone(),
                kind: TargetKind::Binary,
                package: Some(package.clone()),
                frameworks: vec!["application".into()],
                ..Default::default()
            });
        }
        if !module.test_root.is_empty()
            && !java_sources(
                &discovery.snapshot.absolute(&module.test_root),
                1,
                discovery.cancel,
            )
            .is_empty()
        {
            tests.push(ProjectTarget {
                name: format!("{} tests", module.name),
                kind: TargetKind::Test,
                package: Some(package),
                ..Default::default()
            });
        }
    }
    packages.extend(binaries);
    packages.extend(tests);
    packages
}

/// The build's static project facts (P4-009).
fn build_facts(
    snapshot: &WorkspaceSnapshot,
    build: &Build,
) -> ide_language_api::project_model::ProjectFacts {
    let root = snapshot.absolute(&build.root);
    let modules: Vec<crate::project_facts::ModuleInfo> = build
        .modules
        .iter()
        .map(|m| crate::project_facts::ModuleInfo {
            dir: snapshot.absolute(&m.dir),
            name: m.name.clone(),
            source_root: snapshot.absolute(&m.source_root),
            test_root: (!m.test_root.is_empty()).then(|| snapshot.absolute(&m.test_root)),
            release: m.release.clone(),
            depends_on: m.depends_on.iter().map(|d| snapshot.absolute(d)).collect(),
            unresolved: m.unresolved.clone(),
        })
        .collect();
    crate::project_facts::static_facts(&root, BuildKind::of(&root), &modules)
}

impl LanguageProvider for JavaProjects {
    fn steps(&self) -> Option<&'static dyn ide_language_api::steps::StepReader> {
        Some(&crate::steps::CucumberJvm)
    }

    fn framework_modules(
        &self,
    ) -> Vec<std::sync::Arc<dyn ide_language_api::frameworks::FrameworkModule>> {
        crate::frameworks::modules()
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn ide_language_api::relations::RelationProvider>> {
        vec![
            std::sync::Arc::new(crate::relations::MavenModules),
            std::sync::Arc::new(crate::config_keys::SpringProperties),
        ]
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        JAVA_MARKERS
    }
    fn manifest_files(&self) -> &[RootMarker] {
        &[
            RootMarker::File("pom.xml"),
            RootMarker::File("settings.gradle"),
            RootMarker::File("settings.gradle.kts"),
            RootMarker::File("build.gradle"),
            RootMarker::File("build.gradle.kts"),
            RootMarker::File("gradle.properties"),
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
        let mut pom_dirs = BTreeSet::new();
        let mut settings = BTreeSet::new();
        let mut scripts: BTreeMap<String, String> = BTreeMap::new();
        let mut sources = Vec::new();
        for entry in snapshot.files() {
            cancel.check()?;
            let dir = entry.folder().to_owned();
            match entry.file_name() {
                "pom.xml" => {
                    pom_dirs.insert(dir);
                }
                name @ ("settings.gradle" | "settings.gradle.kts") => {
                    settings.insert((dir, name.to_owned()));
                }
                name @ ("build.gradle" | "build.gradle.kts") => {
                    scripts.entry(dir).or_insert_with(|| name.to_owned());
                }
                name if name.ends_with(".java") => sources.push(entry.path.as_str()),
                _ => {}
            }
        }
        let mut discovery = Discovery {
            snapshot,
            files: snapshot.files().map(|e| e.path.as_str()).collect(),
            cancel,
            read: 0,
        };
        let mut builds = discovery.maven(&pom_dirs)?;
        let maven_dirs: Vec<String> = builds
            .iter()
            .flat_map(|b| b.modules.iter().map(|m| m.dir.clone()))
            .collect();
        builds.extend(discovery.gradle(&settings, &scripts, &maven_dirs)?);
        // Loose sources: in no build's folder. The shallowest folders that
        // hold them are standalone projects.
        let roots: Vec<String> = builds.iter().map(|b| b.root.clone()).collect();
        let mut loose: BTreeSet<String> = BTreeSet::new();
        for file in sources {
            if roots.iter().any(|r| is_under(file, r)) {
                continue;
            }
            let dir = file.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
            loose.insert(dir);
        }
        let mut standalone: Vec<String> = Vec::new();
        for dir in loose {
            if !standalone.iter().any(|s| is_under(&dir, s)) {
                standalone.push(dir);
            }
        }
        for dir in standalone {
            builds.push(Build {
                modules: vec![Module {
                    name: last_name(&dir, "java"),
                    source_root: dir.clone(),
                    test_root: String::new(),
                    dir: dir.clone(),
                    unresolved: vec![
                        "no build file: sources compile with javac and run with the source launcher".into(),
                    ],
                    ..Module::default()
                }],
                root: dir,
            });
        }
        let mut budget = MAX_SOURCES_READ;
        let mut out = Vec::new();
        for build in &builds {
            cancel.check()?;
            out.push(ProjectDescriptor {
                id: format!(
                    "{}#{}",
                    self.id,
                    if build.root.is_empty() {
                        "."
                    } else {
                        &build.root
                    }
                ),
                provider: self.id.clone(),
                root: snapshot.absolute(&build.root),
                language: LanguageId::new("java"),
                model: build_facts(snapshot, build),
                toolchain: None,
                targets: targets(&mut discovery, build, &mut budget),
            });
        }
        if budget == 0
            && let Some(first) = out.first_mut().and_then(|p| p.targets.first_mut())
        {
            first.unresolved.push(format!(
                "only the first {MAX_SOURCES_READ} source files were read for main classes"
            ));
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

// ---- JDK -----------------------------------------------------------------------

/// The JDK folder of a `java` executable (`<home>/bin/java`), links
/// resolved.
pub(crate) fn jdk_home(java: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(java).ok()?;
    Some(real.parent()?.parent()?.to_path_buf())
}

/// `JAVA_VERSION` from a JDK's `release` file.
pub(crate) fn jdk_version(home: &Path) -> Option<String> {
    let text = read_small(&home.join("release"))?;
    text.lines().find_map(|l| {
        l.strip_prefix("JAVA_VERSION=")
            .map(|v| v.trim().trim_matches('"').to_owned())
    })
}

/// `21.0.2` -> 21, `1.8.0_402` -> 8.
pub(crate) fn major(version: &str) -> Option<u32> {
    let mut parts = version.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

fn java_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

fn javac_name() -> &'static str {
    if cfg!(windows) { "javac.exe" } else { "javac" }
}

#[derive(Debug)]
pub(crate) struct JavaToolchain {
    id: ProviderId,
}

impl JavaToolchain {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.java/toolchain"),
        }
    }
}

impl LanguageProvider for JavaToolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }
    fn selection_tool(&self) -> Option<&'static str> {
        Some("java")
    }

    fn toolchain_candidates(
        &self,
        _project: &ProjectDescriptor,
        tools: &ResolvedTools,
    ) -> Vec<ToolchainCandidate> {
        let mut seen = HashSet::new();
        tools
            .all("java")
            .iter()
            .filter(|t| seen.insert(jdk_home(&t.path).unwrap_or_else(|| t.path.clone())))
            .map(|t| {
                let home = jdk_home(&t.path);
                ToolchainCandidate {
                    label: format!("JDK ({})", t.label),
                    path: t.path.clone(),
                    problem: home
                        .filter(|h| !h.join("bin").join(javac_name()).is_file())
                        .map(|_| "a runtime without javac (a JRE): builds need a JDK".into()),
                }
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
        // A JDK folder is accepted for its `bin/java`.
        let path = if path.is_dir() {
            path.join("bin").join(java_name())
        } else {
            path
        };
        let real = std::fs::canonicalize(&path).map_err(|e| {
            ProviderError::Invalid(format!("{} cannot be used: {e}", path.display()))
        })?;
        let named_java = real
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(java_name()));
        if !real.is_file() || !named_java {
            return Err(ProviderError::Invalid(format!(
                "{} is not a java program or JDK folder",
                path.display()
            )));
        }
        let home = jdk_home(&real).ok_or_else(|| {
            ProviderError::Invalid(format!("{} is not inside a JDK", path.display()))
        })?;
        if !home.join("bin").join(javac_name()).is_file() {
            return Err(ProviderError::Invalid(format!(
                "{} is a Java runtime without javac; select a JDK",
                home.display()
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
        let describe = |java: &Path, how: &str| {
            let home = jdk_home(java);
            let version = home.as_deref().and_then(jdk_version);
            match version {
                Some(v) => format!("{v} ({how})"),
                None => how.to_owned(),
            }
        };
        if let Some(selected) = project.and_then(|p| p.toolchain.clone()) {
            if std::fs::canonicalize(&selected).is_err() {
                return Ok(ToolchainStatus::Missing {
                    name: "java".into(),
                    guidance: format!(
                        "The selected JDK {} no longer exists. Select another one.",
                        selected.display()
                    ),
                });
            }
            let version = describe(&selected, "selected");
            return Ok(ToolchainStatus::Found {
                name: "java".into(),
                path: selected,
                version: Some(version),
            });
        }
        Ok(match request.tools.get("java") {
            Some(path) => ToolchainStatus::Found {
                name: "java".into(),
                path: path.to_path_buf(),
                version: Some(describe(path, "found by discovery")),
            },
            None => ToolchainStatus::Missing {
                name: "java".into(),
                guidance: "No JDK was found. Install one (for example Eclipse Temurin from https://adoptium.net), set JAVA_HOME, or select a JDK folder. Sorite does not install a JDK unless you enable managed toolchains.".into(),
            },
        })
    }
}

// ---- JDT LS ---------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct JdtlsSemantic {
    id: ProviderId,
}

impl JdtlsSemantic {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.java/jdtls"),
        }
    }
}

/// JDT LS settings for a project: the project's own JDK (when one is
/// selected) as the default runtime for compiling it and for Gradle, so
/// the server's own Java 21 runtime never changes the project's JDK or
/// language level. Builds are read again automatically; nothing is
/// downloaded into the workspace.
pub(crate) fn jdtls_settings(project: &ProjectDescriptor) -> Value {
    let mut java = json!({
        "configuration": { "updateBuildConfiguration": "automatic" },
        "autobuild": { "enabled": true },
        "import": {
            "maven": { "enabled": true },
            "gradle": { "enabled": true, "wrapper": { "enabled": true } },
        },
        "maven": { "downloadSources": false },
        "referencesCodeLens": { "enabled": false },
        "implementationsCodeLens": { "enabled": false },
        "format": { "enabled": true },
    });
    if let Some(home) = project.toolchain.as_deref().and_then(jdk_home) {
        let version = jdk_version(&home).and_then(|v| major(&v));
        if let Some(major) = version {
            let name = if major <= 8 {
                format!("JavaSE-1.{major}")
            } else {
                format!("JavaSE-{major}")
            };
            java["configuration"]["runtimes"] = json!([{
                "name": name,
                "path": home,
                "default": true,
            }]);
        }
        java["import"]["gradle"]["java"] = json!({ "home": home });
    }
    json!({ "java": java })
}

impl LanguageProvider for JdtlsSemantic {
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
            server: crate::jdtls(),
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
    fn server_settings(&self, project: &ProjectDescriptor) -> Option<Value> {
        Some(jdtls_settings(project))
    }
}

#[cfg(test)]
pub(crate) mod tests;
