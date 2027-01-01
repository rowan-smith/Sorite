//! Maven and Gradle dependencies (Phase 3 028): the graph the build files
//! declare (`pom.xml` with parents, properties and dependency management
//! inside the build; Gradle scripts with project dependencies and the
//! `gradle/libs.versions.toml` catalog), the graph Gradle's
//! `gradle.lockfile`s pin, and, when the person asks, the graph the build
//! tool resolves (`mvn dependency:tree` as JSON, `gradle dependencies`).
//!
//! Reading is pure: the host passes the files' text. Gradle scripts are
//! read as text, never evaluated: what a script computes is not seen.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ide_language_api::dependencies::{
    DependencyFile, DependencyGraph, DependencyKind, DependencySource, Facts, FileRole,
    GraphBuilder, Location, Origin, PackageInfo, ResolveCommand, ResolvedOutput,
};
use ide_language_api::packages::{PackageAnswer, PackageOutput, PackagePlan, PackageRequest};
use ide_language_api::prelude::{
    Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    WorkspaceSnapshot,
};
use regex::Regex;
use serde_json::Value;

use crate::tasks::{maven_args, program};

/// The dependency plugin that prints JSON (3.7.0 on), pinned.
const MAVEN_TREE: &str = "org.apache.maven.plugins:maven-dependency-plugin:3.8.1:tree";
const TREE_FILE: &str = "dependency-tree.json";
pub(crate) const CATALOG: &str = "gradle/libs.versions.toml";

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

#[derive(Debug)]
pub(crate) struct JvmDependencies {
    id: ProviderId,
}

impl JvmDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: crate::providers::id("sorite.java/dependencies"),
        }
    }
}

impl LanguageProvider for JvmDependencies {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Dependencies]
    }
    fn dependency_files(
        &self,
        _project: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<DependencyFile> {
        files(snapshot)
    }
    fn read_dependencies(
        &self,
        _project: &ProjectDescriptor,
        files: &[DependencySource<'_>],
    ) -> Result<DependencyGraph, ProviderError> {
        read(files)
    }
    fn resolve_dependencies(
        &self,
        project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<ResolveCommand, ProviderError> {
        if project.root.join("pom.xml").is_file() {
            let out = folder.join(TREE_FILE);
            let mut args = maven_args(&[MAVEN_TREE]);
            args.extend([
                "-DoutputType=json".to_owned(),
                format!("-DoutputFile={}", out.display()),
                "-DappendOutput=true".to_owned(),
            ]);
            return Ok(ResolveCommand {
                invocation: Invocation {
                    program: program(&project.root, "mvnw", "mvn"),
                    args,
                    cwd: project.root.clone(),
                    env: Default::default(),
                },
                output_file: Some(TREE_FILE.into()),
                requires:
                    "Maven and the project's repositories (the dependency plugin is fetched once)"
                        .into(),
            });
        }
        // `dependencies` is a help task: named alone it runs in the root
        // project only, so every included project is named. Gradle's own
        // cache goes to the host's folder, not the project.
        let mut args: Vec<String> = vec![
            "-q".into(),
            "--console=plain".into(),
            "--project-cache-dir".into(),
            crate::project_facts::long_path(folder)
                .join("gradle-cache")
                .display()
                .to_string(),
            "dependencies".into(),
        ];
        args.extend(
            gradle_projects(&project.root)
                .into_iter()
                .map(|p| format!("{p}:dependencies")),
        );
        Ok(ResolveCommand {
            invocation: Invocation {
                program: program(&project.root, "gradlew", "gradle"),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            output_file: None,
            requires: "Gradle (or the project's wrapper) and the project's repositories".into(),
        })
    }
    fn read_resolved(
        &self,
        _project: &ProjectDescriptor,
        output: &ResolvedOutput<'_>,
    ) -> Result<DependencyGraph, ProviderError> {
        resolved(output.text, output.files)
    }
    fn plan_package(
        &self,
        project: &ProjectDescriptor,
        request: &PackageRequest,
        files: &[DependencySource<'_>],
        folder: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        crate::packages::plan(&project.root, request, files, folder)
    }
    fn managed_name(&self, package: &ide_language_api::dependencies::Package) -> String {
        // `package_id` puts the version after the coordinates.
        let id = package.id.split('@').next().unwrap_or(&package.id);
        if id.contains(':') { id } else { &package.name }.to_owned()
    }
    fn read_package_output(
        &self,
        _project: &ProjectDescriptor,
        request: &PackageRequest,
        output: &PackageOutput<'_>,
    ) -> Result<PackageAnswer, ProviderError> {
        crate::packages::read(request, output)
    }
}

fn folder_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

fn in_folder(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Every `pom.xml`, Gradle script and `gradle.lockfile` of the build, and
/// the version catalog.
pub(crate) fn files(snapshot: &WorkspaceSnapshot) -> Vec<DependencyFile> {
    let mut out: Vec<DependencyFile> = snapshot
        .files()
        .filter(|e| {
            matches!(
                e.file_name(),
                "pom.xml"
                    | "build.gradle"
                    | "build.gradle.kts"
                    | "settings.gradle"
                    | "settings.gradle.kts"
            ) || e.path == CATALOG
        })
        .map(|e| DependencyFile {
            path: e.path.clone(),
            role: FileRole::Manifest,
        })
        .collect();
    out.sort_by_key(|f| (f.path.matches('/').count(), f.path.clone()));
    out.truncate(ide_language_api::dependencies::MAX_DEPENDENCY_FILES / 2);
    let mut locks: Vec<DependencyFile> = snapshot
        .files()
        .filter(|e| e.file_name() == "gradle.lockfile")
        .map(|e| DependencyFile {
            path: e.path.clone(),
            role: FileRole::Lockfile,
        })
        .collect();
    locks.sort_by(|a, b| a.path.cmp(&b.path));
    locks.truncate(ide_language_api::dependencies::MAX_DEPENDENCY_FILES / 2);
    out.extend(locks);
    out
}

fn maven_central() -> Origin {
    Origin::Registry(Some("Maven Central".into()))
}

fn kind_of_scope(scope: &str, optional: bool) -> DependencyKind {
    match scope {
        "test" => DependencyKind::Dev,
        "provided" | "system" => DependencyKind::Build,
        _ if optional => DependencyKind::Optional,
        _ => DependencyKind::Normal,
    }
}

#[derive(Debug, Clone)]
struct Declared {
    /// `group:artifact`.
    key: String,
    version: Option<String>,
    kind: DependencyKind,
    location: Location,
}

#[derive(Debug)]
struct Member {
    /// `group:artifact` (Maven) or the project path `:lib` (Gradle).
    key: String,
    name: String,
    version: Option<String>,
    dir: String,
    manifest: String,
    deps: Vec<Declared>,
    /// Member keys this one depends on, with the place.
    members: Vec<(String, DependencyKind, Location)>,
}

impl Member {
    fn id(&self) -> String {
        match &self.version {
            Some(v) => format!("{}@{v}", self.key),
            None => self.key.clone(),
        }
    }
}

struct Build {
    members: Vec<Member>,
    notes: Vec<String>,
    gradle: bool,
}

impl Build {
    fn member(&self, key: &str) -> Option<usize> {
        self.members.iter().position(|m| m.key == key)
    }
}

// ---- Maven ----------------------------------------------------------------------------

struct Pom<'a> {
    path: &'a str,
    doc: roxmltree::Document<'a>,
}

pub(crate) fn child<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    tag: &str,
) -> Option<roxmltree::Node<'a, 'i>> {
    node.children()
        .find(|n| n.is_element() && n.has_tag_name(tag))
}

pub(crate) fn text_of(node: Option<roxmltree::Node<'_, '_>>) -> Option<String> {
    node.and_then(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

pub(crate) fn parse_pom(text: &str) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 200_000,
        entity_resolver: None,
    };
    roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())
}

/// `${name}` placeholders from `props`; unknown ones stay as written.
fn interpolate(text: &str, props: &HashMap<String, String>) -> String {
    let mut out = text.to_owned();
    for _ in 0..8 {
        let Some(start) = out.find("${") else { break };
        let Some(end) = out[start..].find('}') else {
            break;
        };
        let name = &out[start + 2..start + end];
        let Some(value) = props.get(name) else { break };
        out = format!("{}{}{}", &out[..start], value, &out[start + end + 1..]);
    }
    out
}

fn maven(files: &[DependencySource<'_>]) -> Result<Build, ProviderError> {
    let mut notes = Vec::new();
    let mut poms: Vec<Pom<'_>> = Vec::new();
    for f in files
        .iter()
        .filter(|f| f.path == "pom.xml" || f.path.ends_with("/pom.xml"))
    {
        match parse_pom(f.text) {
            Ok(doc) if doc.root_element().has_tag_name("project") => {
                poms.push(Pom { path: f.path, doc })
            }
            Ok(_) => notes.push(format!("{}: the root element is not <project>", f.path)),
            Err(e) if f.path == "pom.xml" => {
                return Err(ProviderError::Invalid(format!(
                    "pom.xml is not valid XML: {e}"
                )));
            }
            Err(e) => notes.push(format!("{} is not valid XML: {e}", f.path)),
        }
    }
    // Modules of the build: the root pom and the modules it lists, down.
    let mut in_build: Vec<usize> = Vec::new();
    let mut queue = vec!["pom.xml".to_owned()];
    while let Some(path) = queue.pop() {
        let Some(i) = poms.iter().position(|p| p.path == path) else {
            continue;
        };
        if in_build.contains(&i) {
            continue;
        }
        in_build.push(i);
        let root = poms[i].doc.root_element();
        for m in child(root, "modules")
            .into_iter()
            .flat_map(|m| m.children())
            .filter(|n| n.has_tag_name("module"))
        {
            if let Some(dir) = text_of(Some(m)) {
                queue.push(in_folder(
                    folder_of(&path),
                    &format!("{}/pom.xml", dir.trim_end_matches('/')),
                ));
            }
        }
    }
    in_build.sort();
    // Coordinates, properties and managed versions, each pom inheriting
    // from a parent inside the build.
    struct PomFacts {
        group: Option<String>,
        artifact: String,
        version: Option<String>,
        parent: Option<String>,
        props: HashMap<String, String>,
        managed: HashMap<String, String>,
    }
    let mut facts: Vec<PomFacts> = Vec::new();
    for &i in &in_build {
        let root = poms[i].doc.root_element();
        let parent = child(root, "parent");
        let pg = text_of(parent.and_then(|p| child(p, "groupId")));
        let pa = text_of(parent.and_then(|p| child(p, "artifactId")));
        let pv = text_of(parent.and_then(|p| child(p, "version")));
        let mut props: HashMap<String, String> = child(root, "properties")
            .into_iter()
            .flat_map(|p| p.children())
            .filter(|n| n.is_element())
            .filter_map(|n| Some((n.tag_name().name().to_owned(), text_of(Some(n))?)))
            .collect();
        let group = text_of(child(root, "groupId")).or(pg.clone());
        let version = text_of(child(root, "version")).or(pv.clone());
        let artifact = text_of(child(root, "artifactId")).unwrap_or_default();
        for (k, v) in [
            ("project.groupId", &group),
            ("project.version", &version),
            ("project.artifactId", &Some(artifact.clone())),
        ] {
            if let Some(v) = v {
                props.insert(k.into(), v.clone());
            }
        }
        let managed = child(root, "dependencyManagement")
            .and_then(|d| child(d, "dependencies"))
            .into_iter()
            .flat_map(|d| d.children())
            .filter(|n| n.has_tag_name("dependency"))
            .filter_map(|d| {
                let key = format!(
                    "{}:{}",
                    text_of(child(d, "groupId"))?,
                    text_of(child(d, "artifactId"))?
                );
                if text_of(child(d, "scope")).as_deref() == Some("import") {
                    return None;
                }
                Some((key, text_of(child(d, "version"))?))
            })
            .collect();
        facts.push(PomFacts {
            group,
            artifact,
            version,
            parent: pg.zip(pa).map(|(g, a)| format!("{g}:{a}")),
            props,
            managed,
        });
    }
    // Inherit properties and managed versions from parents in the build.
    let keys: Vec<String> = facts
        .iter()
        .map(|f| format!("{}:{}", f.group.as_deref().unwrap_or("?"), f.artifact))
        .collect();
    let chain = |i: usize| -> Vec<usize> {
        let mut out = vec![i];
        let mut at = i;
        while let Some(p) = facts[at]
            .parent
            .as_ref()
            .and_then(|p| keys.iter().position(|k| k == p))
        {
            if out.contains(&p) || out.len() > 16 {
                break;
            }
            out.push(p);
            at = p;
        }
        out
    };
    let mut members = Vec::new();
    for (n, &i) in in_build.iter().enumerate() {
        let lineage = chain(n);
        let mut props = HashMap::new();
        let mut managed = HashMap::new();
        for &a in lineage.iter().rev() {
            props.extend(facts[a].props.clone());
        }
        // Children's own coordinates win.
        props.extend(facts[n].props.clone());
        for &a in lineage.iter().rev() {
            for (k, v) in &facts[a].managed {
                managed.insert(k.clone(), interpolate(v, &props));
            }
        }
        let root = poms[i].doc.root_element();
        let path = poms[i].path;
        let mut deps = Vec::new();
        let mut imports = false;
        for d in child(root, "dependencies")
            .into_iter()
            .flat_map(|d| d.children())
            .filter(|n| n.has_tag_name("dependency"))
        {
            let (Some(g), Some(a)) = (
                text_of(child(d, "groupId")),
                text_of(child(d, "artifactId")),
            ) else {
                continue;
            };
            let key = format!("{}:{}", interpolate(&g, &props), interpolate(&a, &props));
            let version = text_of(child(d, "version"))
                .map(|v| interpolate(&v, &props))
                .or_else(|| managed.get(&key).cloned());
            imports |= version.is_none();
            let scope = text_of(child(d, "scope")).unwrap_or_default();
            let optional = text_of(child(d, "optional")).as_deref() == Some("true");
            deps.push(Declared {
                key,
                version,
                kind: kind_of_scope(&scope, optional),
                location: Location::bytes(path, d.range()),
            });
        }
        if imports {
            notes.push(format!("{path}: some versions come from outside the build (an imported BOM or a parent not in the workspace)"));
        }
        let f = &facts[n];
        members.push(Member {
            key: keys[n].clone(),
            name: f.artifact.clone(),
            version: f.version.as_ref().map(|v| interpolate(v, &props)),
            dir: folder_of(path).to_owned(),
            manifest: path.to_owned(),
            deps,
            members: Vec::new(),
        });
    }
    // Dependencies on other modules are member edges.
    let module_keys: Vec<String> = members.iter().map(|m| m.key.clone()).collect();
    for m in &mut members {
        let (inner, outer): (Vec<Declared>, Vec<Declared>) =
            m.deps.drain(..).partition(|d| module_keys.contains(&d.key));
        m.deps = outer;
        m.members = inner
            .into_iter()
            .map(|d| (d.key, d.kind, d.location))
            .collect();
    }
    if members.is_empty() {
        return Err(ProviderError::Invalid("the build has no pom.xml".into()));
    }
    Ok(Build {
        members,
        notes,
        gradle: false,
    })
}

// ---- Gradle ---------------------------------------------------------------------------

/// Byte ranges of `//` and `/* */` comments (strings are not tracked).
pub(crate) fn comments(text: &str) -> Vec<Range<usize>> {
    static COMMENT: OnceLock<Regex> = OnceLock::new();
    re(&COMMENT, r"(?s)/\*.*?\*/|(?m)(?:^|[^:])//[^\n]*")
        .find_iter(text)
        .map(|m| m.range())
        .collect()
}

/// The catalog's libraries: accessor (`commons.lang3`) -> `group:artifact`
/// and version.
fn catalog(text: &str) -> HashMap<String, (String, Option<String>)> {
    let Ok(doc) = text.parse::<toml::Table>() else {
        return HashMap::new();
    };
    let versions = doc.get("versions").and_then(toml::Value::as_table);
    let mut out = HashMap::new();
    for (alias, lib) in doc
        .get("libraries")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        let (module, version) = match lib {
            toml::Value::String(s) => {
                let mut parts = s.splitn(3, ':');
                let (g, a, v) = (parts.next(), parts.next(), parts.next());
                match (g, a) {
                    (Some(g), Some(a)) => (format!("{g}:{a}"), v.map(str::to_owned)),
                    _ => continue,
                }
            }
            toml::Value::Table(t) => {
                let module = match (
                    t.get("module").and_then(toml::Value::as_str),
                    t.get("group"),
                    t.get("name"),
                ) {
                    (Some(m), ..) => m.to_owned(),
                    (None, Some(g), Some(n)) => {
                        format!("{}:{}", g.as_str().unwrap_or(""), n.as_str().unwrap_or(""))
                    }
                    _ => continue,
                };
                let version = match t.get("version") {
                    Some(toml::Value::String(v)) => Some(v.clone()),
                    Some(toml::Value::Table(v)) => v
                        .get("ref")
                        .and_then(toml::Value::as_str)
                        .and_then(|r| versions?.get(r)?.as_str())
                        .map(str::to_owned)
                        .or_else(|| {
                            v.get("strictly")
                                .or_else(|| v.get("require"))
                                .and_then(toml::Value::as_str)
                                .map(str::to_owned)
                        }),
                    _ => None,
                };
                (module, version)
            }
            _ => continue,
        };
        out.insert(alias.replace(['-', '_'], "."), (module, version));
    }
    out
}

fn gradle_kind(configuration: &str) -> DependencyKind {
    let c = configuration.to_ascii_lowercase();
    if c.starts_with("test") || c.contains("test") {
        DependencyKind::Dev
    } else if c == "compileonly" || c.contains("annotationprocessor") || c == "kapt" || c == "ksp" {
        DependencyKind::Build
    } else {
        DependencyKind::Normal
    }
}

/// `implementation 'g:a:v'`, `api("g:a:v")`, `testImplementation libs.x`,
/// `implementation project(':lib')`, each placed by byte range.
fn gradle_script(
    path: &str,
    text: &str,
    libs: &HashMap<String, (String, Option<String>)>,
) -> (Vec<Declared>, Vec<(String, DependencyKind, Location)>) {
    static DEP: OnceLock<Regex> = OnceLock::new();
    let skip = comments(text);
    let dep = re(
        &DEP,
        r#"(?m)\b(implementation|api|compileOnly|runtimeOnly|testImplementation|testCompileOnly|testRuntimeOnly|annotationProcessor|testAnnotationProcessor|kapt|ksp|compile|testCompile)\s*\(?\s*(?:platform\s*\(\s*)?(?:(["'])([^"'\n]+)["']|project\s*\(\s*(?:path\s*:\s*)?["'](:[\w:.\-]*)["']\s*\)|(libs(?:\.[A-Za-z][\w]*)+))"#,
    );
    let mut deps = Vec::new();
    let mut projects = Vec::new();
    for c in dep.captures_iter(text) {
        let whole = c.get(0).unwrap();
        if skip.iter().any(|r| r.contains(&whole.start())) {
            continue;
        }
        let kind = gradle_kind(&c[1]);
        let location = Location::bytes(path, whole.range());
        if let Some(coords) = c.get(3) {
            let mut parts = coords.as_str().splitn(3, ':');
            if let (Some(g), Some(a)) = (parts.next(), parts.next()) {
                deps.push(Declared {
                    key: format!("{g}:{a}"),
                    version: parts
                        .next()
                        .map(|v| v.split('@').next().unwrap_or(v).to_owned()),
                    kind,
                    location,
                });
            }
        } else if let Some(project) = c.get(4) {
            projects.push((project.as_str().to_owned(), kind, location));
        } else if let Some(accessor) = c.get(5) {
            let alias = accessor.as_str().trim_start_matches("libs.");
            if let Some((module, version)) = libs.get(alias) {
                deps.push(Declared {
                    key: module.clone(),
                    version: version.clone(),
                    kind,
                    location,
                });
            }
        }
    }
    (deps, projects)
}

/// The included projects' paths (`:app`, `:libs:core`) from the build's
/// settings script, read with the same bounded parser as the static graph.
fn gradle_projects(root: &Path) -> Vec<String> {
    let text = ["settings.gradle", "settings.gradle.kts"]
        .iter()
        .find_map(|n| {
            let path = root.join(n);
            let size = std::fs::metadata(&path).ok()?.len();
            (size <= SETTINGS_LIMIT)
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten()
        })
        .unwrap_or_default();
    crate::model::parse_settings(&text)
        .includes
        .iter()
        .map(|dir| format!(":{}", dir.replace('/', ":")))
        .collect()
}

/// Settings scripts larger than this are not read to name projects.
const SETTINGS_LIMIT: u64 = 1024 * 1024;

fn gradle(files: &[DependencySource<'_>]) -> Result<Build, ProviderError> {
    let settings = files
        .iter()
        .find(|f| f.path == "settings.gradle" || f.path == "settings.gradle.kts");
    let parsed = settings
        .map(|s| crate::model::parse_settings(s.text))
        .unwrap_or_default();
    let libs = files
        .iter()
        .find(|f| f.path == CATALOG)
        .map(|f| catalog(f.text))
        .unwrap_or_default();
    let mut dirs: Vec<String> = vec![String::new()];
    dirs.extend(parsed.includes.iter().cloned());
    let mut notes: Vec<String> = parsed.unresolved.clone();
    let mut members = Vec::new();
    for dir in dirs {
        let script = ["build.gradle", "build.gradle.kts"]
            .iter()
            .map(|n| in_folder(&dir, n))
            .find_map(|p| files.iter().find(|f| f.path == p));
        let key = if dir.is_empty() {
            ":".to_owned()
        } else {
            format!(":{}", dir.replace('/', ":"))
        };
        let name = if dir.is_empty() {
            parsed.root_name.clone().unwrap_or_else(|| "root".into())
        } else {
            dir.rsplit('/').next().unwrap_or(&dir).to_owned()
        };
        let (deps, projects) = script
            .map(|s| gradle_script(s.path, s.text, &libs))
            .unwrap_or_default();
        if script.is_none() && settings.is_none() {
            continue;
        }
        members.push(Member {
            key,
            name,
            version: None,
            manifest: script.map_or_else(
                || settings.map(|s| s.path.to_owned()).unwrap_or_default(),
                |s| s.path.to_owned(),
            ),
            dir,
            deps,
            members: projects,
        });
    }
    if members.is_empty() {
        return Err(ProviderError::Invalid(
            "the build has no Gradle script".into(),
        ));
    }
    notes.push(
        "Gradle scripts are read as text, not run: dependencies a script computes are not seen"
            .into(),
    );
    Ok(Build {
        members,
        notes,
        gradle: true,
    })
}

// ---- static graphs ------------------------------------------------------------------

fn build(files: &[DependencySource<'_>]) -> Result<Build, ProviderError> {
    if files.iter().any(|f| f.path == "pom.xml") {
        maven(files)
    } else {
        gradle(files)
    }
}

pub(crate) fn read(files: &[DependencySource<'_>]) -> Result<DependencyGraph, ProviderError> {
    let b = build(files)?;
    if !b.gradle {
        return Ok(declared_graph(&b));
    }
    let locks: HashMap<&str, &DependencySource<'_>> = files
        .iter()
        .filter(|f| f.role == FileRole::Lockfile)
        .map(|f| (folder_of(f.path), f))
        .collect();
    let unlocked: Vec<&str> = b
        .members
        .iter()
        .filter(|m| !m.deps.is_empty() && !locks.contains_key(m.dir.as_str()))
        .map(|m| m.key.as_str())
        .collect();
    let mut graph = if locks.is_empty() || !unlocked.is_empty() {
        let mut g = declared_graph(&b);
        if !locks.is_empty() {
            g.notes.push(format!(
                "{} has no gradle.lockfile: showing what the scripts declare",
                unlocked.join(", ")
            ));
        }
        g
    } else {
        gradle_locked(&b, &locks)
    };
    graph.notes.dedup();
    Ok(graph)
}

fn builder(b: &Build, facts: Facts) -> (GraphBuilder, Vec<Option<usize>>) {
    let mut g = GraphBuilder::new(facts);
    for n in &b.notes {
        g.note(n.clone());
    }
    let index = b
        .members
        .iter()
        .map(|m| {
            let i = g.package(&m.id(), &m.name, m.version.as_deref(), Origin::Member)?;
            g.locate(i, Location::bytes(&m.manifest, 0..0));
            Some(i)
        })
        .collect();
    (g, index)
}

fn member_edges(g: &mut GraphBuilder, b: &Build, index: &[Option<usize>]) {
    for (m, member) in b.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for (key, kind, location) in &member.members {
            if let Some(to) = b.member(key).and_then(|j| index[j]) {
                g.edge(from, to, *kind, None, Some(location.clone()));
            }
        }
    }
}

fn package_id(key: &str, version: Option<&str>) -> String {
    match version {
        Some(v) => format!("{key}@{v}"),
        None => key.to_owned(),
    }
}

fn add_package(g: &mut GraphBuilder, key: &str, version: Option<&str>) -> Option<usize> {
    let name = key.rsplit(':').next().unwrap_or(key);
    g.package(&package_id(key, version), name, version, maven_central())
}

fn declared_graph(b: &Build) -> DependencyGraph {
    let (mut g, index) = builder(b, Facts::Declared);
    member_edges(&mut g, b, &index);
    for (m, member) in b.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for d in &member.deps {
            if let Some(to) = add_package(&mut g, &d.key, d.version.as_deref()) {
                g.locate(to, d.location.clone());
                g.edge(
                    from,
                    to,
                    d.kind,
                    d.version.as_deref(),
                    Some(d.location.clone()),
                );
            }
        }
    }
    g.finish()
}

/// `gradle.lockfile`s: `group:artifact:version=configurations` per
/// project, flat. Declared dependencies are edges with their place; the
/// rest of a project's locked packages are reached by a path the lockfile
/// does not say ([`Edge::indirect`]).
///
/// [`Edge::indirect`]: ide_language_api::dependencies::Edge::indirect
fn gradle_locked(b: &Build, locks: &HashMap<&str, &DependencySource<'_>>) -> DependencyGraph {
    let (mut g, index) = builder(b, Facts::Locked);
    member_edges(&mut g, b, &index);
    for (m, member) in b.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        let Some(lock) = locks.get(member.dir.as_str()) else {
            continue;
        };
        let mut found = HashSet::new();
        for line in lock.text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("empty=") {
                continue;
            }
            let (coords, configurations) = line.split_once('=').unwrap_or((line, ""));
            let mut parts = coords.splitn(3, ':');
            let (Some(gr), Some(a), version) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let key = format!("{gr}:{a}");
            let Some(to) = add_package(&mut g, &key, version) else {
                continue;
            };
            let kind = if configurations
                .split(',')
                .all(|c| gradle_kind(c) == DependencyKind::Dev)
            {
                DependencyKind::Dev
            } else {
                DependencyKind::Normal
            };
            match member.deps.iter().find(|d| d.key == key) {
                Some(d) => {
                    found.insert(key.clone());
                    g.locate(to, d.location.clone());
                    g.edge(
                        from,
                        to,
                        d.kind,
                        d.version.as_deref(),
                        Some(d.location.clone()),
                    );
                }
                None => g.indirect(from, to, kind),
            }
        }
        for d in member.deps.iter().filter(|d| !found.contains(&d.key)) {
            g.missing(
                from,
                &d.key,
                d.version.as_deref(),
                d.kind,
                "declared but not in gradle.lockfile: write the locks again",
                Some(d.location.clone()),
            );
        }
    }
    g.finish()
}

// ---- resolved graphs ----------------------------------------------------------------

pub(crate) fn resolved(
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let b = build(files)?;
    if text.trim_start().starts_with('{') {
        maven_tree(&b, text)
    } else {
        Ok(gradle_tree(&b, text))
    }
}

/// `dependency:tree -DoutputType=json -DappendOutput=true`: one JSON
/// tree per module, one after another. A package's subtree is printed
/// where Maven's mediation keeps it; the union of the trees is the graph.
fn maven_tree(b: &Build, text: &str) -> Result<DependencyGraph, ProviderError> {
    let (mut g, index) = builder(b, Facts::Resolved);
    member_edges(&mut g, b, &index);
    let mut trees = 0;
    for tree in serde_json::Deserializer::from_str(text).into_iter::<Value>() {
        let tree = tree
            .map_err(|e| ProviderError::Invalid(format!("the dependency tree is not JSON: {e}")))?;
        trees += 1;
        let coords = |n: &Value| -> Option<(String, Option<String>)> {
            Some((
                format!(
                    "{}:{}",
                    n.get("groupId")?.as_str()?,
                    n.get("artifactId")?.as_str()?
                ),
                n.get("version").and_then(Value::as_str).map(str::to_owned),
            ))
        };
        let Some((key, _)) = coords(&tree) else {
            continue;
        };
        let Some(m) = b.member(&key) else { continue };
        let Some(root) = index[m] else { continue };
        let mut stack: Vec<(&Value, usize, Option<usize>)> = vec![(&tree, root, Some(m))];
        while let Some((node, from, member)) = stack.pop() {
            for c in node
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some((key, version)) = coords(c) else {
                    continue;
                };
                let scope = c.get("scope").and_then(Value::as_str).unwrap_or("");
                let optional = c.get("optional").and_then(Value::as_str) == Some("true");
                let (to, child_member) = match b.member(&key) {
                    Some(j) => (index[j], Some(j)),
                    None => (add_package(&mut g, &key, version.as_deref()), None),
                };
                let Some(to) = to else { continue };
                let declared = member.and_then(|m| b.members[m].deps.iter().find(|d| d.key == key));
                if let Some(d) = declared {
                    g.locate(to, d.location.clone());
                }
                if child_member.is_none() {
                    g.edge(
                        from,
                        to,
                        kind_of_scope(scope, optional),
                        declared.and_then(|d| d.version.as_deref()),
                        declared.map(|d| d.location.clone()),
                    );
                }
                stack.push((c, to, child_member));
            }
        }
    }
    if trees == 0 {
        return Err(ProviderError::Invalid(
            "Maven wrote no dependency tree".into(),
        ));
    }
    // Maven has just put each resolved artifact in the local repository.
    let jars: Vec<(usize, String)> = g
        .packages()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.origin != Origin::Member)
        .filter_map(|(i, p)| {
            let key = p.id.split('@').next()?;
            Some((i, local_jar(key, p.version.as_deref()?)?))
        })
        .collect();
    for (i, jar) in jars {
        g.info(
            i,
            PackageInfo {
                files: Some(jar),
                ..PackageInfo::default()
            },
        );
    }
    Ok(g.finish())
}

/// `group:artifact` at `version` in the default local repository
/// (`~/.m2/repository`); the host checks the file exists, since
/// `settings.xml` can move the repository.
fn local_jar(key: &str, version: &str) -> Option<String> {
    let (group, artifact) = key.split_once(':')?;
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let mut path = PathBuf::from(home).join(".m2").join("repository");
    path.extend(group.split('.'));
    path.push(artifact);
    path.push(version);
    path.push(format!("{artifact}-{version}.jar"));
    path.to_str().map(str::to_owned)
}

/// `gradle dependencies`: per project, each configuration's tree; the
/// runtime and test runtime classpaths are read.
fn gradle_tree(b: &Build, text: &str) -> DependencyGraph {
    static PROJECT: OnceLock<Regex> = OnceLock::new();
    let (mut g, index) = builder(b, Facts::Resolved);
    member_edges(&mut g, b, &index);
    let header = re(&PROJECT, r"^(?:Root project '([^']*)'|Project '([^']*)')");
    let mut member: Option<usize> = None;
    let mut kind: Option<DependencyKind> = None;
    // Parents by depth.
    let mut parents: Vec<usize> = Vec::new();
    let mut edges: Vec<((usize, usize), Pending)> = Vec::new();
    for line in text.lines() {
        if let Some(c) = header.captures(line) {
            member = match c.get(2) {
                Some(path) => b.member(path.as_str()),
                None => b.member(":"),
            };
            kind = None;
            continue;
        }
        if !line.starts_with(['+', '\\', '|', ' ']) {
            let name = line.split(" - ").next().unwrap_or("").trim();
            kind = match name {
                "runtimeClasspath" => Some(DependencyKind::Normal),
                "testRuntimeClasspath" => Some(DependencyKind::Dev),
                "compileClasspath" => Some(DependencyKind::Build),
                _ => None,
            };
            parents.clear();
            continue;
        }
        let (Some(m), Some(kind)) = (member, kind) else {
            continue;
        };
        let Some(root) = index[m] else { continue };
        let Some(at) = line.find("+--- ").or_else(|| line.find("\\--- ")) else {
            continue;
        };
        let depth = at / 5;
        let item = line[at + 5..].trim();
        let item = item
            .trim_end_matches(" (*)")
            .trim_end_matches(" (c)")
            .trim_end_matches(" (n)");
        parents.truncate(depth);
        let from = if depth == 0 {
            root
        } else {
            match parents.last() {
                Some(&p) => p,
                None => continue,
            }
        };
        let (to, requested) = if let Some(path) = item.strip_prefix("project ") {
            let path = path.split_whitespace().next().unwrap_or(path);
            (b.member(path).and_then(|j| index[j]), None)
        } else {
            if item.ends_with("FAILED") {
                let name = item.trim_end_matches("FAILED").trim();
                g.missing(from, name, None, kind, "Gradle could not resolve it", None);
                parents.push(from);
                continue;
            }
            let (coords, chosen) = match item.split_once(" -> ") {
                Some((c, v)) => (c, Some(v.split_whitespace().next().unwrap_or(v))),
                None => (item, None),
            };
            let mut parts = coords.splitn(3, ':');
            let (Some(gr), Some(a), written) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            let key = format!("{gr}:{a}");
            let version = chosen.or(written);
            (
                add_package(&mut g, &key, version),
                written.map(str::to_owned),
            )
        };
        let Some(to) = to else { continue };
        // A test-only edge counts as Dev, one on the classpath as normal;
        // the compile classpath adds compile-only ones.
        let declared = (depth == 0)
            .then(|| {
                b.members[m]
                    .deps
                    .iter()
                    .find(|d| item.starts_with(&format!("{}:", d.key)))
            })
            .flatten();
        if let Some(d) = declared {
            g.locate(to, d.location.clone());
        }
        let edge_kind = match declared {
            Some(d) => d.kind,
            None => kind,
        };
        let is_member = index.contains(&Some(to));
        if !(is_member && depth == 0) {
            // One edge per pair: on the runtime classpath it is normal,
            // else compile-only, else test-only; a declaration wins.
            let rank = |k: DependencyKind| match k {
                DependencyKind::Dev => 2,
                DependencyKind::Build => 1,
                _ => 0,
            };
            let entry = Pending {
                kind: edge_kind,
                requested: requested.clone(),
                location: declared.map(|d| d.location.clone()),
            };
            match edges.iter_mut().find(|(pair, _)| *pair == (from, to)) {
                Some((_, e)) => {
                    if e.location.is_none()
                        && (entry.location.is_some() || rank(entry.kind) < rank(e.kind))
                    {
                        *e = entry;
                    }
                }
                None => edges.push(((from, to), entry)),
            }
        }
        parents.push(to);
    }
    for ((from, to), e) in edges {
        g.edge(from, to, e.kind, e.requested.as_deref(), e.location);
    }
    g.finish()
}

/// An edge of a Gradle tree, kept until every configuration is read.
struct Pending {
    kind: DependencyKind,
    requested: Option<String>,
    location: Option<Location>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_interpolate_and_catalogs_read() {
        let props = HashMap::from([("a".to_owned(), "1".to_owned())]);
        assert_eq!(interpolate("${a}.${b}", &props), "1.${b}");
        let libs = catalog(
            "[versions]\nx = \"2\"\n[libraries]\nfoo-bar = { module = \"g:a\", version.ref = \"x\" }\nbaz = \"g:b:3\"\n",
        );
        assert_eq!(libs["foo.bar"], ("g:a".into(), Some("2".into())));
        assert_eq!(libs["baz"], ("g:b".into(), Some("3".into())));
    }

    #[test]
    fn gradle_scripts_declare_with_places_and_skip_comments() {
        let text = "dependencies {\n    // implementation 'x:y:1'\n    implementation(\"g:a:1.0\")\n    testImplementation libs.junit\n    api project(':core')\n}\n";
        let libs = HashMap::from([(
            "junit".to_owned(),
            ("junit:junit".to_owned(), Some("4".to_owned())),
        )]);
        let (deps, projects) = gradle_script("build.gradle", text, &libs);
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[0].key, "g:a");
        assert_eq!(deps[1].kind, DependencyKind::Dev);
        assert_eq!(projects[0].0, ":core");
        let ide_language_api::dependencies::Place::Bytes(r) = &deps[0].location.place else {
            panic!()
        };
        assert_eq!(&text[r.clone()], "implementation(\"g:a:1.0\"");
    }
}
