//! Conan and vcpkg dependencies (Phase 3 028): the graph the manifests
//! declare (`conanfile.txt`, `conanfile.py` read as text, `vcpkg.json`),
//! the packages `conan.lock` pins, and, when the person asks, the graph
//! the package manager resolves (`conan graph info --format=json`,
//! `vcpkg depend-info --format=json`).
//!
//! Reading is pure: the host passes the files' text. A `conanfile.py` is
//! never run; requirements it computes are not seen, and the graph says
//! so. Resolving runs the package manager, which may fetch recipes or
//! port metadata (Conan's remotes, vcpkg's registries); the host asks
//! first.

use std::collections::HashSet;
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

const CONAN_TXT: &str = "conanfile.txt";
const CONAN_PY: &str = "conanfile.py";
const CONAN_LOCK: &str = "conan.lock";
const VCPKG: &str = "vcpkg.json";

#[derive(Debug)]
pub(crate) struct NativeDependencies {
    id: ProviderId,
}

impl NativeDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.cpp/dependencies").expect("valid id"),
        }
    }
}

impl LanguageProvider for NativeDependencies {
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
        let present: HashSet<&str> = snapshot.files().map(|e| e.path.as_str()).collect();
        [
            (CONAN_TXT, FileRole::Manifest),
            (CONAN_PY, FileRole::Manifest),
            (VCPKG, FileRole::Manifest),
            (CONAN_LOCK, FileRole::Lockfile),
        ]
        .into_iter()
        .filter(|(p, _)| present.contains(p))
        .map(|(p, role)| DependencyFile {
            path: p.to_owned(),
            role,
        })
        .collect()
    }
    fn read_dependencies(
        &self,
        project: &ProjectDescriptor,
        files: &[DependencySource<'_>],
    ) -> Result<DependencyGraph, ProviderError> {
        read(&folder_name(&project.root), files)
    }
    fn resolve_dependencies(
        &self,
        project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<ResolveCommand, ProviderError> {
        let has = |name: &str| project.root.join(name).is_file();
        if has(CONAN_TXT) || has(CONAN_PY) {
            // `conan.lock`, when present, is used by Conan itself.
            return Ok(ResolveCommand {
                invocation: Invocation {
                    program: PathBuf::from("conan"),
                    args: ["graph", "info", ".", "--format=json"]
                        .map(String::from)
                        .into(),
                    cwd: project.root.clone(),
                    env: Default::default(),
                },
                output_file: None,
                requires: "Conan 2 with a default profile (`conan profile detect`) and its remotes"
                    .into(),
            });
        }
        if has(VCPKG) {
            // Anything vcpkg would install goes to the host's folder, not
            // the project's `vcpkg_installed`.
            return Ok(ResolveCommand {
                invocation: Invocation {
                    program: PathBuf::from("vcpkg"),
                    args: vec![
                        "depend-info".into(),
                        "--format=json".into(),
                        format!("--x-install-root={}", folder.join("installed").display()),
                    ],
                    cwd: project.root.clone(),
                    env: Default::default(),
                },
                output_file: None,
                requires: "vcpkg (VCPKG_ROOT or vcpkg on the PATH) and its registries".into(),
            });
        }
        Err(ProviderError::Invalid(
            "the project has no conanfile or vcpkg.json".into(),
        ))
    }
    fn read_resolved(
        &self,
        project: &ProjectDescriptor,
        output: &ResolvedOutput<'_>,
    ) -> Result<DependencyGraph, ProviderError> {
        resolved(&folder_name(&project.root), output.text, output.files)
    }
    fn plan_package(
        &self,
        project: &ProjectDescriptor,
        request: &PackageRequest,
        files: &[DependencySource<'_>],
        _folder: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        crate::packages::plan(&project.root, request, files)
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

fn folder_name(root: &Path) -> String {
    root.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_owned()
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

// ---- manifests ----------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Declared {
    name: String,
    requested: Option<String>,
    kind: DependencyKind,
    location: Location,
    /// Which manifest: Conan's or vcpkg's (their names can repeat).
    conan: bool,
}

#[derive(Debug, Default)]
struct Manifests {
    name: Option<String>,
    version: Option<String>,
    deps: Vec<Declared>,
    notes: Vec<String>,
    /// Where the project itself is written.
    location: Option<Location>,
    conan: bool,
    vcpkg: bool,
}

/// `name/version@user/channel#revision` -> (name, the rest without the
/// revision).
fn conan_ref(text: &str) -> Option<(String, Option<String>)> {
    let text = text.trim();
    let (name, rest) = match text.split_once('/') {
        Some((n, r)) => (n, Some(r)),
        None => (text, None),
    };
    let ok = |c: char| c.is_ascii_alphanumeric() || "_-+.".contains(c);
    if name.is_empty() || !name.chars().all(ok) {
        return None;
    }
    let rest = rest
        .map(|r| r.split('#').next().unwrap_or(r).trim().to_owned())
        .filter(|r| !r.is_empty());
    Some((name.to_owned(), rest))
}

fn section_kind(section: &str) -> Option<DependencyKind> {
    match section {
        "requires" => Some(DependencyKind::Normal),
        "tool_requires" | "build_requires" => Some(DependencyKind::Build),
        "test_requires" => Some(DependencyKind::Dev),
        _ => None,
    }
}

/// `[requires]`, `[tool_requires]` (`[build_requires]`) and
/// `[test_requires]` lines.
fn conanfile_txt(path: &str, text: &str, m: &mut Manifests) {
    let mut kind = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let body = line.split('#').next().unwrap_or("");
        let trimmed = body.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            kind = section_kind(&trimmed[1..trimmed.len() - 1]);
            continue;
        }
        let Some(kind) = kind else { continue };
        if trimmed.is_empty() {
            continue;
        }
        let lead = body.len() - body.trim_start().len();
        let begin = start + lead;
        if let Some((name, requested)) = conan_ref(trimmed) {
            m.deps.push(Declared {
                name,
                requested,
                kind,
                location: Location::bytes(path, begin..begin + trimmed.len()),
                conan: true,
            });
        }
    }
}

/// A recipe read as text: class attributes (`requires = "a/1", "b/2"`,
/// over several lines in brackets) and `self.requires("a/1")` calls.
/// Requirements built from variables or f-strings are not seen.
fn conanfile_py(path: &str, text: &str, m: &mut Manifests) {
    static CALL: OnceLock<Regex> = OnceLock::new();
    static ATTR: OnceLock<Regex> = OnceLock::new();
    static STR: OnceLock<Regex> = OnceLock::new();
    static META: OnceLock<Regex> = OnceLock::new();
    let call = re(
        &CALL,
        r#"self\.(requires|tool_requires|build_requires|test_requires)\(\s*(f?)("([^"\n]*)"|'([^'\n]*)')?"#,
    );
    let attr = re(
        &ATTR,
        r"(?m)^[ \t]+(requires|tool_requires|build_requires|test_requires)[ \t]*=",
    );
    let string = re(&STR, r#""([^"\n]*)"|'([^'\n]*)'"#);
    let meta = re(
        &META,
        r#"(?m)^[ \t]+(name|version)[ \t]*=[ \t]*(?:"([^"\n]*)"|'([^'\n]*)')"#,
    );
    // Comments blanked to spaces, so byte offsets stay.
    let code = strip_comments(text);
    let mut computed = false;
    let push = |m: &mut Manifests, section: &str, range: std::ops::Range<usize>, value: &str| {
        let Some(kind) = section_kind(section) else {
            return;
        };
        if let Some((name, requested)) = conan_ref(value) {
            m.deps.push(Declared {
                name,
                requested,
                kind,
                location: Location::bytes(path, range),
                conan: true,
            });
        }
    };
    for c in call.captures_iter(&code) {
        let section = c.get(1).map_or("", |g| g.as_str());
        match c.get(4).or_else(|| c.get(5)) {
            Some(value) if c[2].is_empty() => {
                let whole = c.get(3).expect("quoted");
                push(m, section, whole.range(), value.as_str());
            }
            _ => computed = true,
        }
    }
    for a in attr.find_iter(&code) {
        // The value: to the end of the line, or of the brackets it opens.
        let rest = &code[a.end()..];
        let mut depth = 0i32;
        let mut end = rest.len();
        for (i, ch) in rest.char_indices() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '\n' if depth <= 0 => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let section = code[a.start()..a.end()].trim().trim_end_matches('=').trim();
        for s in string.captures_iter(&rest[..end]) {
            let whole = s.get(0).expect("match");
            let value = s.get(1).or_else(|| s.get(2)).expect("a group");
            let at = a.end() + whole.start();
            push(m, section, at..at + whole.len(), value.as_str());
        }
    }
    for c in meta.captures_iter(&code) {
        let value = c.get(2).or_else(|| c.get(3)).map(|g| g.as_str().to_owned());
        match &c[1] {
            "name" => {
                m.name = value;
                m.location = Some(Location::bytes(path, c.get(0).expect("match").range()));
            }
            _ => m.version = value,
        }
    }
    if computed {
        m.notes.push(format!(
            "{path} computes some requirements: they are seen only when the graph is resolved"
        ));
    }
    m.notes.push(format!(
        "{path} is read as text, not run: requirements its methods add conditionally are listed as if always required"
    ));
}

/// `#` comments to spaces, outside strings.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quote: Option<char> = None;
    let mut comment = false;
    for ch in text.chars() {
        if comment {
            if ch == '\n' {
                comment = false;
                out.push(ch);
            } else {
                out.extend(std::iter::repeat_n(' ', ch.len_utf8()));
            }
            continue;
        }
        match (quote, ch) {
            (None, '#') => {
                comment = true;
                out.push(' ');
                continue;
            }
            (None, '"' | '\'') => quote = Some(ch),
            (Some(q), c) if c == q => quote = None,
            (Some(_), '\n') => quote = None,
            _ => {}
        }
        out.push(ch);
    }
    out
}

/// `dependencies` (strings or objects; `host` ones are build tools),
/// features' dependencies (optional), and `overrides` (exact versions).
fn vcpkg_json(path: &str, text: &str, m: &mut Manifests) -> Result<(), String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("{path} is not valid JSON ({e})"))?;
    let object = json
        .as_object()
        .ok_or_else(|| format!("{path} is not a JSON object"))?;
    if m.name.is_none() {
        m.name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        m.location = Some(Location::key(path, &["name"]));
    }
    if m.version.is_none() {
        m.version = [
            "version",
            "version-semver",
            "version-date",
            "version-string",
        ]
        .iter()
        .find_map(|k| object.get(*k).and_then(Value::as_str))
        .map(str::to_owned);
    }
    let overrides: Vec<(String, String)> = object
        .get("overrides")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            Some((
                o.get("name")?.as_str()?.to_owned(),
                o.get("version")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut list = |deps: &Value, keys: &[&str], optional: bool| {
        for (i, d) in deps.as_array().into_iter().flatten().enumerate() {
            let (name, minimum, host) = match d {
                Value::String(s) => (s.as_str(), None, false),
                Value::Object(o) => {
                    let Some(name) = o.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    (
                        name,
                        o.get("version>=").and_then(Value::as_str),
                        o.get("host").and_then(Value::as_bool) == Some(true),
                    )
                }
                _ => continue,
            };
            let requested = overrides
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| format!("={v}"))
                .or_else(|| minimum.map(|v| format!(">={v}")));
            let index = i.to_string();
            let mut at: Vec<&str> = keys.to_vec();
            at.push(&index);
            m.deps.push(Declared {
                name: name.to_owned(),
                requested,
                kind: if optional {
                    DependencyKind::Optional
                } else if host {
                    DependencyKind::Build
                } else {
                    DependencyKind::Normal
                },
                location: Location::key(path, &at),
                conan: false,
            });
        }
    };
    if let Some(deps) = object.get("dependencies") {
        list(deps, &["dependencies"], false);
    }
    for (feature, body) in object
        .get("features")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(deps) = body.get("dependencies") {
            list(deps, &["features", feature, "dependencies"], true);
        }
    }
    if let Some(baseline) = object.get("builtin-baseline").and_then(Value::as_str) {
        m.notes.push(format!(
            "vcpkg versions follow the registry baseline {baseline}: resolve to see them"
        ));
    } else {
        m.notes
            .push("vcpkg versions are chosen by the registry: resolve to see them".into());
    }
    Ok(())
}

fn manifests(files: &[DependencySource<'_>]) -> Result<Manifests, ProviderError> {
    let mut m = Manifests::default();
    let mut errors = Vec::new();
    for f in files {
        match f.path {
            CONAN_TXT => {
                conanfile_txt(f.path, f.text, &mut m);
                m.conan = true;
            }
            CONAN_PY => {
                conanfile_py(f.path, f.text, &mut m);
                m.conan = true;
            }
            VCPKG => match vcpkg_json(f.path, f.text, &mut m) {
                Ok(()) => m.vcpkg = true,
                Err(why) => errors.push(why),
            },
            _ => {}
        }
    }
    if !m.conan && !m.vcpkg {
        return Err(ProviderError::Invalid(errors.pop().unwrap_or_else(|| {
            "the project has no conanfile or vcpkg.json".into()
        })));
    }
    m.notes.extend(errors);
    Ok(m)
}

fn conan_origin() -> Origin {
    Origin::Registry(Some("Conan".into()))
}

fn vcpkg_origin() -> Origin {
    Origin::Registry(Some("vcpkg".into()))
}

fn member(b: &mut GraphBuilder, m: &Manifests, folder: &str) -> Option<usize> {
    let name = m.name.clone().unwrap_or_else(|| folder.to_owned());
    let id = match &m.version {
        Some(v) => format!("{name}@{v}"),
        None => name.clone(),
    };
    let i = b.package(&id, &name, m.version.as_deref(), Origin::Member)?;
    if let Some(l) = &m.location {
        b.locate(i, l.clone());
    }
    Some(i)
}

// ---- static graphs ------------------------------------------------------------------

/// The packages `conan.lock` pins when the project uses Conan alone; else
/// what the manifests declare.
pub(crate) fn read(
    folder: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let m = manifests(files)?;
    let lock = files.iter().find(|f| f.path == CONAN_LOCK);
    if let Some(lock) = lock
        && m.conan
    {
        if m.vcpkg {
            let mut graph = declared(folder, &m);
            graph.notes.push(
                "the project uses Conan and vcpkg: showing what the manifests declare".into(),
            );
            return Ok(graph);
        }
        return match locked(folder, &m, lock) {
            Ok(graph) => Ok(graph),
            Err(why) => {
                let mut graph = declared(folder, &m);
                graph
                    .notes
                    .push(format!("{why}: showing what the manifests declare"));
                Ok(graph)
            }
        };
    }
    Ok(declared(folder, &m))
}

fn declared(folder: &str, m: &Manifests) -> DependencyGraph {
    let mut b = GraphBuilder::new(Facts::Declared);
    for n in &m.notes {
        b.note(n.clone());
    }
    let Some(from) = member(&mut b, m, folder) else {
        return b.finish();
    };
    for d in &m.deps {
        let (id, origin) = if d.conan {
            (format!("conan:{}", d.name), conan_origin())
        } else {
            (format!("vcpkg:{}", d.name), vcpkg_origin())
        };
        if let Some(to) = b.package(&id, &d.name, None, origin) {
            b.locate(to, d.location.clone());
            b.edge(
                from,
                to,
                d.kind,
                d.requested.as_deref(),
                Some(d.location.clone()),
            );
        }
    }
    b.finish()
}

/// `conan.lock` (format 0.5): `requires` and `build_requires` as
/// `name/version[@user/channel]#revision%timestamp`, without the edges
/// between them. Declared requirements hang off the project with their
/// locked versions; the rest are reached from it by a path the lockfile
/// does not record.
fn locked(
    folder: &str,
    m: &Manifests,
    lock: &DependencySource<'_>,
) -> Result<DependencyGraph, String> {
    let json: Value = serde_json::from_str(lock.text)
        .map_err(|e| format!("{} is not valid JSON ({e})", lock.path))?;
    let mut b = GraphBuilder::new(Facts::Locked);
    for n in &m.notes {
        b.note(n.clone());
    }
    b.note("conan.lock lists packages without their edges: those not declared here are reached by a path it does not record");
    let from = member(&mut b, m, folder).ok_or("the graph is full")?;
    let mut seen = HashSet::new();
    let mut any = false;
    for (section, kind) in [
        ("requires", DependencyKind::Normal),
        ("build_requires", DependencyKind::Build),
    ] {
        let Some(entries) = json.get(section).and_then(Value::as_array) else {
            continue;
        };
        any = true;
        for (i, entry) in entries.iter().enumerate() {
            let Some(text) = entry.as_str() else { continue };
            let text = text.split('%').next().unwrap_or(text);
            let Some((name, version)) = conan_ref(text) else {
                continue;
            };
            let version = version.map(|v| v.split('@').next().unwrap_or(&v).to_owned());
            let id = format!("{name}@{}", version.as_deref().unwrap_or("?"));
            let Some(to) = b.package(&id, &name, version.as_deref(), conan_origin()) else {
                continue;
            };
            let index = i.to_string();
            b.locate(to, Location::key(lock.path, &[section, &index]));
            let mine: Vec<&Declared> = m
                .deps
                .iter()
                .filter(|d| d.conan && d.name == name)
                .collect();
            if mine.is_empty() {
                b.indirect(from, to, kind);
            }
            for d in mine {
                seen.insert(d.name.clone());
                b.locate(to, d.location.clone());
                b.edge(
                    from,
                    to,
                    d.kind,
                    d.requested.as_deref(),
                    Some(d.location.clone()),
                );
            }
        }
    }
    if !any {
        return Err(format!("{} has no requires", lock.path));
    }
    for d in m.deps.iter().filter(|d| d.conan && !seen.contains(&d.name)) {
        b.missing(
            from,
            &d.name,
            d.requested.as_deref(),
            d.kind,
            "declared but not in conan.lock: create the lockfile again",
            Some(d.location.clone()),
        );
    }
    Ok(b.finish())
}

// ---- resolved graphs ----------------------------------------------------------------

/// `conan graph info --format=json` (an object with `graph`) or `vcpkg
/// depend-info --format=json` (an object keyed `name:triplet`).
pub(crate) fn resolved(
    folder: &str,
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Invalid(format!("the output is not JSON ({e})")))?;
    let m = manifests(files).unwrap_or_default();
    if let Some(graph) = json.get("graph") {
        conan_graph(folder, &m, graph)
    } else {
        vcpkg_graph(folder, &m, &json)
    }
}

/// Conan's graph: node `0` is the project; each node lists every
/// requirement it sees, those it states itself marked `direct`, with
/// `build` and `test` flags.
fn conan_graph(
    folder: &str,
    m: &Manifests,
    graph: &Value,
) -> Result<DependencyGraph, ProviderError> {
    let nodes = graph
        .get("nodes")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Invalid("Conan's graph has no nodes".into()))?;
    let root = graph
        .get("root")
        .and_then(Value::as_object)
        .and_then(|r| r.keys().next().cloned())
        .unwrap_or_else(|| "0".into());
    let mut b = GraphBuilder::new(Facts::Resolved);
    if let Some(error) = graph.get("error").filter(|e| !e.is_null()) {
        let text = match error {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        b.note(format!("Conan reported: {text}"));
    }
    let mut index = std::collections::HashMap::new();
    for (key, node) in nodes {
        let i = if *key == root {
            member(&mut b, m, folder)
        } else {
            let name = node.get("name").and_then(Value::as_str);
            let reference = node.get("ref").and_then(Value::as_str).unwrap_or("");
            let Some((name, version)) = name
                .map(|n| {
                    (
                        n.to_owned(),
                        node.get("version")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    )
                })
                .or_else(|| conan_ref(reference))
            else {
                continue;
            };
            let remote = node.get("remote").and_then(Value::as_str);
            let origin = match node.get("recipe").and_then(Value::as_str) {
                Some("Editable") => match node.get("recipe_folder").and_then(Value::as_str) {
                    Some(folder) => Origin::Path(folder.to_owned()),
                    None => Origin::Unknown,
                },
                _ => Origin::Registry(Some(remote.unwrap_or("Conan").to_owned())),
            };
            let id = format!("{name}@{}", version.as_deref().unwrap_or("?"));
            let i = b.package(&id, &name, version.as_deref(), origin);
            if let Some(i) = i {
                let text = |k: &str| node.get(k).and_then(Value::as_str).map(str::to_owned);
                b.info(
                    i,
                    PackageInfo {
                        description: text("description"),
                        license: license(node.get("license")),
                        homepage: text("homepage"),
                        repository: text("url"),
                        documentation: None,
                        // Set once the binary is in Conan's cache.
                        files: text("package_folder"),
                    },
                );
            }
            i
        };
        if let Some(i) = i {
            index.insert(key.clone(), i);
        }
    }
    for (key, node) in nodes {
        let Some(&from) = index.get(key) else {
            continue;
        };
        for (to_key, dep) in node
            .get("dependencies")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if dep.get("direct").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let Some(&to) = index.get(to_key) else {
                continue;
            };
            let flag = |k: &str| dep.get(k).and_then(Value::as_bool) == Some(true);
            let kind = if flag("test") {
                DependencyKind::Dev
            } else if flag("build") {
                DependencyKind::Build
            } else {
                DependencyKind::Normal
            };
            let requested = dep
                .get("require")
                .and_then(Value::as_str)
                .and_then(conan_ref)
                .and_then(|(_, r)| r);
            let declared = (*key == root)
                .then(|| {
                    let name = &b.packages()[to].name;
                    m.deps.iter().find(|d| d.conan && &d.name == name)
                })
                .flatten()
                .cloned();
            if let Some(d) = &declared {
                b.locate(to, d.location.clone());
            }
            b.edge(
                from,
                to,
                kind,
                requested.as_deref(),
                declared.map(|d| d.location),
            );
        }
    }
    Ok(b.finish())
}

/// vcpkg's graph: every port with its version, port version and
/// dependencies (`host` ones are build tools). The project's own
/// dependencies come from `vcpkg.json`.
fn vcpkg_graph(
    folder: &str,
    m: &Manifests,
    json: &Value,
) -> Result<DependencyGraph, ProviderError> {
    let ports = json
        .as_object()
        .ok_or_else(|| ProviderError::Invalid("vcpkg's output is not a JSON object".into()))?;
    let mut b = GraphBuilder::new(Facts::Resolved);
    let from = member(&mut b, m, folder);
    // `name` -> package (one per name: the host and target triplets of a
    // port share a version).
    let mut index = std::collections::HashMap::new();
    for port in ports.values() {
        let Some(name) = port.get("name").and_then(Value::as_str) else {
            continue;
        };
        let version = port.get("version").and_then(Value::as_str).map(|v| {
            match port.get("port-version").and_then(Value::as_u64) {
                Some(n) if n > 0 => format!("{v}#{n}"),
                _ => v.to_owned(),
            }
        });
        let id = format!("{name}@{}", version.as_deref().unwrap_or("?"));
        if let Some(i) = b.package(&id, name, version.as_deref(), vcpkg_origin()) {
            b.info(
                i,
                PackageInfo {
                    license: license(port.get("license")),
                    homepage: port
                        .get("homepage")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    ..PackageInfo::default()
                },
            );
            index.insert(name.to_owned(), i);
        }
    }
    for port in ports.values() {
        let Some(&at) = port
            .get("name")
            .and_then(Value::as_str)
            .and_then(|n| index.get(n))
        else {
            continue;
        };
        for dep in port
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(&to) = dep
                .get("name")
                .and_then(Value::as_str)
                .and_then(|n| index.get(n))
            else {
                continue;
            };
            let kind = if dep.get("host").and_then(Value::as_bool) == Some(true) {
                DependencyKind::Build
            } else {
                DependencyKind::Normal
            };
            b.edge(at, to, kind, None, None);
        }
    }
    if let Some(from) = from {
        for d in m.deps.iter().filter(|d| !d.conan) {
            match index.get(&d.name) {
                Some(&to) => {
                    b.locate(to, d.location.clone());
                    b.edge(
                        from,
                        to,
                        d.kind,
                        d.requested.as_deref(),
                        Some(d.location.clone()),
                    );
                }
                // Features not asked for are not resolved.
                None if d.kind == DependencyKind::Optional => {}
                None => b.missing(
                    from,
                    &d.name,
                    d.requested.as_deref(),
                    d.kind,
                    "vcpkg did not resolve it (a platform expression may exclude it)",
                    Some(d.location.clone()),
                ),
            }
        }
    }
    Ok(b.finish())
}

/// A licence as a string, or a list of them (Conan allows a tuple).
fn license(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let names: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            (!names.is_empty()).then(|| names.join(" AND "))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conan_references_keep_ranges_and_drop_revisions() {
        assert_eq!(
            conan_ref("fmt/10.2.1#abc"),
            Some(("fmt".into(), Some("10.2.1".into())))
        );
        assert_eq!(
            conan_ref("boost/[>=1.80 <2]"),
            Some(("boost".into(), Some("[>=1.80 <2]".into())))
        );
        assert_eq!(
            conan_ref("pkg/1.0@me/stable"),
            Some(("pkg".into(), Some("1.0@me/stable".into())))
        );
        assert_eq!(conan_ref("bad name/1"), None);
    }

    #[test]
    fn comments_become_spaces_outside_strings() {
        let text = "a = \"x#y\"  # note\nb = 1";
        let out = strip_comments(text);
        assert_eq!(out.len(), text.len());
        assert!(out.starts_with("a = \"x#y\"  "));
        assert!(!out.contains("note"));
        assert!(out.ends_with("\nb = 1"));
    }
}
