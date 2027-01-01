//! Python dependencies (Phase 3 028): the graph `pyproject.toml` (PEP 621,
//! PEP 735 groups, uv and Poetry tables) and `requirements*.txt` declare,
//! the graph `uv.lock` or `poetry.lock` pins, and, when the person asks,
//! the graph of what is installed in the project's interpreter, read
//! through `importlib.metadata` (no pip needed, nothing installed).
//!
//! Reading is pure: the host passes the files' text. Names are compared
//! normalised (PEP 503).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ide_language_api::dependencies::{
    DependencyFile, DependencyGraph, DependencyKind, DependencySource, Facts, FileRole,
    GraphBuilder, Location, Origin, PackageInfo, ResolveCommand, ResolvedOutput,
};
use ide_language_api::packages::{PackageAnswer, PackageOutput, PackagePlan, PackageRequest};
use ide_language_api::prelude::{
    Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    WorkspaceSnapshot,
};
use serde_json::Value;

/// The lockfiles, preferred first.
const LOCKFILES: &[&str] = &["uv.lock", "poetry.lock"];

/// Prints the interpreter's installed distributions as JSON, isolated
/// from the user's environment variables and site (`-I`); site-packages
/// of the interpreter (its virtual environment) stay visible.
const LIST_INSTALLED: &str = r#"import json, sys
from importlib import metadata
out = []
for d in metadata.distributions():
    m = d.metadata
    name = m.get("Name")
    if not name:
        continue
    urls = {}
    for u in m.get_all("Project-URL") or []:
        label, _, url = u.partition(",")
        urls[label.strip().lower()] = url.strip()
    top = (d.read_text("top_level.txt") or "").split()
    files = None
    for f in d.files or []:
        first = f.parts[0] if f.parts else ""
        if (top and first == top[0]) or (not top and first and "." not in first):
            files = str(d.locate_file(first))
            break
    out.append({"name": name, "version": d.version, "requires": list(d.requires or []),
        "summary": m.get("Summary"), "license": m.get("License-Expression") or m.get("License"),
        "homepage": m.get("Home-page") or urls.get("homepage"),
        "repository": urls.get("source") or urls.get("repository"),
        "documentation": urls.get("documentation"), "files": files})
json.dump({"python": sys.version.split()[0], "installed": out}, sys.stdout)
"#;

#[derive(Debug)]
pub(crate) struct PythonDependencies {
    id: ProviderId,
}

impl PythonDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: crate::providers::id("sorite.python/dependencies"),
        }
    }
}

impl LanguageProvider for PythonDependencies {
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
        _folder: &Path,
    ) -> Result<ResolveCommand, ProviderError> {
        Ok(ResolveCommand {
            invocation: Invocation {
                program: interpreter(project),
                args: vec!["-I".into(), "-c".into(), LIST_INSTALLED.into()],
                cwd: project.root.clone(),
                env: Default::default(),
            },
            output_file: None,
            requires: "the project's interpreter with its packages installed (select one, or create .venv)"
                .into(),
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
        if *request == PackageRequest::Unused {
            return Ok(crate::unused_deps::plan(project, folder));
        }
        crate::packages::plan(project, request, files)
    }
    fn same_package(&self, a: &str, b: &str) -> bool {
        normalise(a) == normalise(b)
    }
    fn read_package_output(
        &self,
        _project: &ProjectDescriptor,
        request: &PackageRequest,
        output: &PackageOutput<'_>,
    ) -> Result<PackageAnswer, ProviderError> {
        if *request == PackageRequest::Unused {
            return crate::unused_deps::read(output.text).map(PackageAnswer::Unused);
        }
        crate::packages::read(request, output)
    }
}

/// The selected interpreter, else the project's own environment's, else
/// `python3`.
pub(crate) fn interpreter(project: &ProjectDescriptor) -> PathBuf {
    environment(project).unwrap_or_else(|| PathBuf::from(crate::providers::default_python()))
}

/// The interpreter that belongs to the project: the selected one, else its
/// first healthy environment's. The one rule every consumer follows (P4-037).
pub(crate) fn environment(project: &ProjectDescriptor) -> Option<PathBuf> {
    project
        .toolchain
        .clone()
        .or_else(|| crate::project_facts::own_environment(&project.root))
}

/// `pyproject.toml`, the project root's `requirements*.txt` and its
/// lockfile. Python projects are one folder each.
pub(crate) fn files(snapshot: &WorkspaceSnapshot) -> Vec<DependencyFile> {
    let mut out = Vec::new();
    let at_root = |p: &str| !p.contains('/');
    if snapshot.files().any(|e| e.path == "pyproject.toml") {
        out.push(DependencyFile {
            path: "pyproject.toml".into(),
            role: FileRole::Manifest,
        });
    }
    let mut requirements: Vec<String> = snapshot
        .files()
        .filter(|e| at_root(&e.path) && is_requirements(&e.path))
        .map(|e| e.path.clone())
        .collect();
    requirements.sort();
    requirements.truncate(16);
    out.extend(requirements.into_iter().map(|path| DependencyFile {
        path,
        role: FileRole::Manifest,
    }));
    if let Some(lock) = LOCKFILES
        .iter()
        .find(|l| snapshot.files().any(|e| e.path == **l))
    {
        out.push(DependencyFile {
            path: (*lock).into(),
            role: FileRole::Lockfile,
        });
    }
    out
}

fn is_requirements(name: &str) -> bool {
    name.ends_with(".txt") && name.contains("requirements")
}

/// PEP 503: lower case, runs of `-`, `_` and `.` as one `-`.
pub(crate) fn normalise(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut dash = false;
    for c in name.trim().chars() {
        if matches!(c, '-' | '_' | '.') {
            dash = true;
        } else {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// A PEP 508 requirement: name, version specifier (extras and marker
/// left out) and marker.
fn requirement(text: &str) -> Option<(String, Option<String>, Option<String>)> {
    let (body, marker) = match text.split_once(';') {
        Some((b, m)) => (b, Some(m.trim().to_owned())),
        None => (text, None),
    };
    let name = ide_language_api::dependencies::name_before(
        body,
        &['[', '<', '>', '=', '!', '~', ' ', '@', '(', '\t'],
    );
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    let mut rest = body[body.find(name)? + name.len()..].trim();
    if rest.starts_with('[') {
        rest = rest.split_once(']').map_or("", |(_, r)| r).trim();
    }
    let rest = rest.trim_start_matches('(').trim_end_matches(')').trim();
    Some((
        name.to_owned(),
        (!rest.is_empty()).then(|| rest.to_owned()),
        marker,
    ))
}

// ---- manifests ----------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Declared {
    /// Normalised name.
    name: String,
    written: String,
    requested: Option<String>,
    kind: DependencyKind,
    origin: Origin,
    location: Location,
}

struct Project {
    name: String,
    version: Option<String>,
    location: Option<Location>,
    deps: Vec<Declared>,
    notes: Vec<String>,
}

fn pep508_origin(requested: Option<&str>) -> Origin {
    match requested.and_then(|r| r.strip_prefix('@')).map(str::trim) {
        Some(url) if url.starts_with("git+") => Origin::Git(url.to_owned()),
        Some(url) if url.starts_with("file:") => Origin::Path(url.to_owned()),
        Some(url) => Origin::Registry(Some(url.to_owned())),
        None => Origin::Registry(Some("PyPI".into())),
    }
}

fn push_pep508(
    out: &mut Vec<Declared>,
    items: &toml::Value,
    file: &str,
    keys: &[&str],
    kind: DependencyKind,
) {
    for (i, item) in items.as_array().into_iter().flatten().enumerate() {
        let Some(text) = item.as_str() else { continue };
        let Some((name, requested, _)) = requirement(text) else {
            continue;
        };
        let index = i.to_string();
        let mut path: Vec<&str> = keys.to_vec();
        path.push(&index);
        out.push(Declared {
            name: normalise(&name),
            written: name,
            origin: pep508_origin(requested.as_deref()),
            requested,
            kind,
            location: Location::key(file, &path),
        });
    }
}

/// `[tool.poetry...dependencies]`: `name = "spec"` or a table.
fn push_poetry(
    out: &mut Vec<Declared>,
    table: Option<&toml::Value>,
    file: &str,
    keys: &[&str],
    kind: DependencyKind,
) {
    for (name, spec) in table.and_then(toml::Value::as_table).into_iter().flatten() {
        if name == "python" {
            continue;
        }
        let (requested, origin, optional) = match spec {
            toml::Value::String(s) => (
                Some(s.clone()),
                Origin::Registry(Some("PyPI".into())),
                false,
            ),
            toml::Value::Table(t) => {
                let get = |k: &str| t.get(k).and_then(toml::Value::as_str).map(str::to_owned);
                let origin = match (get("git"), get("path"), get("url")) {
                    (Some(g), ..) => Origin::Git(g),
                    (_, Some(p), _) => Origin::Path(p),
                    (_, _, Some(u)) => Origin::Registry(Some(u)),
                    _ => Origin::Registry(Some(get("source").unwrap_or_else(|| "PyPI".into()))),
                };
                let optional = t.get("optional").and_then(toml::Value::as_bool) == Some(true);
                (get("version"), origin, optional)
            }
            _ => continue,
        };
        let mut path: Vec<&str> = keys.to_vec();
        path.push(name);
        out.push(Declared {
            name: normalise(name),
            written: name.clone(),
            requested,
            kind: if optional && kind == DependencyKind::Normal {
                DependencyKind::Optional
            } else {
                kind
            },
            origin,
            location: Location::key(file, &path),
        });
    }
}

fn pyproject(text: &str, project: &mut Project) -> Result<(), String> {
    let doc: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        format!("pyproject.toml is not valid TOML: {}", e.message())
    })?;
    let file = "pyproject.toml";
    let deps = &mut project.deps;
    if let Some(p) = doc.get("project") {
        if let Some(name) = p.get("name").and_then(toml::Value::as_str) {
            project.name = name.to_owned();
            project.location = Some(Location::key(file, &["project", "name"]));
        }
        project.version = p
            .get("version")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        if let Some(items) = p.get("dependencies") {
            push_pep508(
                deps,
                items,
                file,
                &["project", "dependencies"],
                DependencyKind::Normal,
            );
        }
        for (extra, items) in p
            .get("optional-dependencies")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            push_pep508(
                deps,
                items,
                file,
                &["project", "optional-dependencies", extra],
                DependencyKind::Optional,
            );
        }
    }
    for (group, items) in doc
        .get("dependency-groups")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        push_pep508(
            deps,
            items,
            file,
            &["dependency-groups", group],
            DependencyKind::Dev,
        );
    }
    let tool = doc.get("tool");
    if let Some(items) = tool
        .and_then(|t| t.get("uv"))
        .and_then(|u| u.get("dev-dependencies"))
    {
        push_pep508(
            deps,
            items,
            file,
            &["tool", "uv", "dev-dependencies"],
            DependencyKind::Dev,
        );
    }
    if let Some(poetry) = tool.and_then(|t| t.get("poetry")) {
        if project.location.is_none()
            && let Some(name) = poetry.get("name").and_then(toml::Value::as_str)
        {
            project.name = name.to_owned();
            project.location = Some(Location::key(file, &["tool", "poetry", "name"]));
            project.version = poetry
                .get("version")
                .and_then(toml::Value::as_str)
                .map(str::to_owned);
        }
        push_poetry(
            deps,
            poetry.get("dependencies"),
            file,
            &["tool", "poetry", "dependencies"],
            DependencyKind::Normal,
        );
        push_poetry(
            deps,
            poetry.get("dev-dependencies"),
            file,
            &["tool", "poetry", "dev-dependencies"],
            DependencyKind::Dev,
        );
        for (group, table) in poetry
            .get("group")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            push_poetry(
                deps,
                table.get("dependencies"),
                file,
                &["tool", "poetry", "group", group, "dependencies"],
                DependencyKind::Dev,
            );
        }
    }
    Ok(())
}

/// A requirements file: one requirement a line; options, includes,
/// editable installs and comments are skipped. Places are byte ranges.
fn requirements_file(path: &str, text: &str, deps: &mut Vec<Declared>) {
    let kind = if ["dev", "test", "lint", "doc"]
        .iter()
        .any(|k| path.contains(k))
    {
        DependencyKind::Dev
    } else {
        DependencyKind::Normal
    };
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let at = start;
        start += line.len();
        let content = line.split(" #").next().unwrap_or(line);
        let trimmed = content.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
            continue;
        }
        let Some((name, requested, _)) = requirement(trimmed) else {
            continue;
        };
        let offset = at + (content.len() - content.trim_start().len());
        deps.push(Declared {
            name: normalise(&name),
            written: name,
            origin: pep508_origin(requested.as_deref()),
            requested,
            kind,
            location: Location::bytes(path, offset..offset + trimmed.len()),
        });
    }
}

fn project_of(files: &[DependencySource<'_>]) -> Result<Project, ProviderError> {
    let mut project = Project {
        name: "(project)".into(),
        version: None,
        location: None,
        deps: Vec::new(),
        notes: Vec::new(),
    };
    let mut any = false;
    for f in files.iter().filter(|f| f.role == FileRole::Manifest) {
        any = true;
        if f.path == "pyproject.toml" {
            pyproject(f.text, &mut project).map_err(ProviderError::Invalid)?;
        } else {
            requirements_file(f.path, f.text, &mut project.deps);
        }
    }
    if !any {
        return Err(ProviderError::Invalid(
            "the project has no pyproject.toml or requirements file".into(),
        ));
    }
    Ok(project)
}

// ---- static graphs ------------------------------------------------------------------

pub(crate) fn read(files: &[DependencySource<'_>]) -> Result<DependencyGraph, ProviderError> {
    let project = project_of(files)?;
    let Some(lock) = files.iter().find(|f| f.role == FileRole::Lockfile) else {
        return Ok(declared_graph(&project));
    };
    let result = lock
        .text
        .parse::<toml::Table>()
        .map_err(|e| format!("{} is not valid TOML ({})", lock.path, e.message()))
        .and_then(|table| match lock.path {
            "uv.lock" => Ok(uv_locked(&project, &table)),
            "poetry.lock" => Ok(poetry_locked(&project, &table)),
            other => Err(format!("{other} is not a lockfile this provider reads")),
        });
    Ok(result.unwrap_or_else(|why| {
        let mut graph = declared_graph(&project);
        graph
            .notes
            .push(format!("{why}: showing what the manifests declare"));
        graph
    }))
}

fn builder(project: &Project, facts: Facts) -> (GraphBuilder, Option<usize>) {
    let mut b = GraphBuilder::new(facts);
    for n in &project.notes {
        b.note(n.clone());
    }
    let id = match &project.version {
        Some(v) => format!("{}@{v}", normalise(&project.name)),
        None => normalise(&project.name),
    };
    let root = b.package(
        &id,
        &project.name,
        project.version.as_deref(),
        Origin::Member,
    );
    if let (Some(i), Some(l)) = (root, &project.location) {
        b.locate(i, l.clone());
    }
    (b, root)
}

fn declared_graph(project: &Project) -> DependencyGraph {
    let (mut b, root) = builder(project, Facts::Declared);
    let Some(root) = root else { return b.finish() };
    for d in &project.deps {
        if let Some(to) = b.package(&d.name, &d.written, None, d.origin.clone()) {
            b.locate(to, d.location.clone());
            b.edge(
                root,
                to,
                d.kind,
                d.requested.as_deref(),
                Some(d.location.clone()),
            );
        }
    }
    b.finish()
}

/// The root's edges to `to` (a package named `name`): one per declaration,
/// else one of `kind`.
fn root_edge(
    b: &mut GraphBuilder,
    project: &Project,
    root: usize,
    to: usize,
    name: &str,
    kind: DependencyKind,
) {
    let mut any = false;
    for d in project.deps.iter().filter(|d| d.name == name) {
        any = true;
        b.locate(to, d.location.clone());
        b.edge(
            root,
            to,
            d.kind,
            d.requested.as_deref(),
            Some(d.location.clone()),
        );
    }
    if !any {
        b.edge(root, to, kind, None, None);
    }
}

fn missing_declared(
    b: &mut GraphBuilder,
    project: &Project,
    root: usize,
    found: &HashSet<String>,
    file: &str,
) {
    for d in &project.deps {
        if !found.contains(&d.name) && d.kind != DependencyKind::Optional {
            b.missing(
                root,
                &d.written,
                d.requested.as_deref(),
                d.kind,
                &format!("declared but not in {file}: lock again to add it"),
                Some(d.location.clone()),
            );
        }
    }
}

/// `uv.lock`: `[[package]]` entries whose dependencies name packages
/// (with a version when the name alone is ambiguous); the project is the
/// entry whose source is `virtual` or `editable` `.`.
fn uv_locked(project: &Project, lock: &toml::Table) -> DependencyGraph {
    let (mut b, root) = builder(project, Facts::Locked);
    let empty = Vec::new();
    let entries = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .unwrap_or(&empty);
    let field =
        |p: &toml::Value, k: &str| p.get(k).and_then(toml::Value::as_str).map(str::to_owned);
    let is_root = |p: &toml::Value| {
        p.get("source")
            .and_then(|s| s.get("virtual").or_else(|| s.get("editable")))
            .and_then(toml::Value::as_str)
            == Some(".")
    };
    let mut at: Vec<Option<usize>> = Vec::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (e, p) in entries.iter().enumerate() {
        let name = field(p, "name").unwrap_or_default();
        by_name.entry(normalise(&name)).or_default().push(e);
        if is_root(p) {
            at.push(root);
            continue;
        }
        let version = field(p, "version");
        let source = p.get("source");
        let origin = match source {
            Some(s) if s.get("git").is_some() => Origin::Git(field(s, "git").unwrap_or_default()),
            Some(s)
                if s.get("path").is_some()
                    || s.get("editable").is_some()
                    || s.get("directory").is_some() =>
            {
                Origin::Path(
                    field(s, "path")
                        .or_else(|| field(s, "editable"))
                        .or_else(|| field(s, "directory"))
                        .unwrap_or_default(),
                )
            }
            Some(s) => Origin::Registry(field(s, "registry").or_else(|| field(s, "url"))),
            None => Origin::Unknown,
        };
        let id = match &version {
            Some(v) => format!("{}@{v}", normalise(&name)),
            None => normalise(&name),
        };
        at.push(b.package(&id, &name, version.as_deref(), origin));
    }
    let find = |dep: &toml::Value| -> Option<usize> {
        let name = normalise(dep.get("name")?.as_str()?);
        let candidates = by_name.get(&name)?;
        let version = dep.get("version").and_then(toml::Value::as_str);
        candidates.iter().copied().find(|&e| {
            version
                .is_none_or(|v| entries[e].get("version").and_then(toml::Value::as_str) == Some(v))
        })
    };
    let mut found: HashSet<String> = HashSet::new();
    for (e, p) in entries.iter().enumerate() {
        let Some(from) = at[e] else { continue };
        let root_entry = is_root(p);
        let mut sections: Vec<(&toml::Value, DependencyKind)> = Vec::new();
        if let Some(d) = p.get("dependencies") {
            sections.push((d, DependencyKind::Normal));
        }
        for (key, kind) in [
            ("optional-dependencies", DependencyKind::Optional),
            ("dev-dependencies", DependencyKind::Dev),
        ] {
            for (_, d) in p
                .get(key)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
            {
                sections.push((d, kind));
            }
        }
        for (deps, kind) in sections {
            for dep in deps.as_array().into_iter().flatten() {
                let Some(t) = find(dep) else { continue };
                let Some(to) = at[t] else { continue };
                let name = normalise(dep.get("name").and_then(toml::Value::as_str).unwrap_or(""));
                if root_entry {
                    found.insert(name.clone());
                    root_edge(&mut b, project, from, to, &name, kind);
                } else {
                    b.edge(from, to, kind, None, None);
                }
            }
        }
    }
    if let Some(root) = root
        && entries.iter().any(is_root)
    {
        missing_declared(&mut b, project, root, &found, "uv.lock");
    }
    b.finish()
}

/// `poetry.lock`: packages with `[package.dependencies]`; the project is
/// not listed, so its edges come from what it declares.
fn poetry_locked(project: &Project, lock: &toml::Table) -> DependencyGraph {
    let (mut b, root) = builder(project, Facts::Locked);
    let empty = Vec::new();
    let entries = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .unwrap_or(&empty);
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut at = Vec::new();
    for p in entries {
        let name = p
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        let version = p.get("version").and_then(toml::Value::as_str);
        let origin = match p.get("source") {
            Some(s) if s.get("type").and_then(toml::Value::as_str) == Some("git") => Origin::Git(
                s.get("url")
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            ),
            Some(s)
                if matches!(
                    s.get("type").and_then(toml::Value::as_str),
                    Some("directory" | "file")
                ) =>
            {
                Origin::Path(
                    s.get("url")
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                )
            }
            Some(s) => Origin::Registry(
                s.get("url")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned),
            ),
            None => Origin::Registry(Some("PyPI".into())),
        };
        let id = match version {
            Some(v) => format!("{}@{v}", normalise(name)),
            None => normalise(name),
        };
        let i = b.package(&id, name, version, origin);
        if let Some(i) = i {
            by_name.insert(normalise(name), i);
        }
        at.push(i);
    }
    for (e, p) in entries.iter().enumerate() {
        let Some(from) = at[e] else { continue };
        for (name, spec) in p
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            let optional = spec.get("optional").and_then(toml::Value::as_bool) == Some(true);
            let requested = spec
                .as_str()
                .or_else(|| spec.get("version").and_then(toml::Value::as_str));
            // A package the lock leaves out (by marker for this platform,
            // or an optional one no extra asks for) has no edge.
            if let Some(&to) = by_name.get(&normalise(name)) {
                let kind = if optional {
                    DependencyKind::Optional
                } else {
                    DependencyKind::Normal
                };
                b.edge(from, to, kind, requested, None);
            }
        }
    }
    if let Some(root) = root {
        let mut found = HashSet::new();
        for d in &project.deps {
            if let Some(&to) = by_name.get(&d.name) {
                found.insert(d.name.clone());
                b.locate(to, d.location.clone());
                b.edge(
                    root,
                    to,
                    d.kind,
                    d.requested.as_deref(),
                    Some(d.location.clone()),
                );
            }
        }
        missing_declared(&mut b, project, root, &found, "poetry.lock");
    }
    b.finish()
}

// ---- resolved graph -----------------------------------------------------------------

/// What `importlib.metadata` lists: the packages the project's
/// declarations reach in that interpreter, through each installed
/// package's `Requires-Dist` (requirements for extras left out; one with
/// a marker counts only when that package is installed).
pub(crate) fn resolved(
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let json: Value = serde_json::from_str(text).map_err(|e| {
        ProviderError::Invalid(format!("the interpreter printed no package list: {e}"))
    })?;
    let project = project_of(files)?;
    let installed = json
        .get("installed")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Invalid("the interpreter printed no package list".into()))?;
    let mut by_name: HashMap<String, &Value> = HashMap::new();
    for d in installed {
        if let Some(name) = d.get("name").and_then(Value::as_str) {
            by_name.entry(normalise(name)).or_insert(d);
        }
    }
    let (mut b, root) = builder(&project, Facts::Resolved);
    let Some(root) = root else {
        return Ok(b.finish());
    };
    if let Some(python) = json.get("python").and_then(Value::as_str) {
        b.note(format!("installed in Python {python}"));
    }
    let add = |b: &mut GraphBuilder, name: &str| -> Option<usize> {
        let d = by_name.get(name)?;
        let written = d.get("name").and_then(Value::as_str).unwrap_or(name);
        let version = d.get("version").and_then(Value::as_str);
        let id = match version {
            Some(v) => format!("{name}@{v}"),
            None => name.to_owned(),
        };
        let i = b.package(
            &id,
            written,
            version,
            Origin::Registry(Some("installed".into())),
        )?;
        let text = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_owned);
        b.info(
            i,
            PackageInfo {
                description: text("summary"),
                // Old metadata puts the whole licence text here: keep a
                // first line only.
                license: text("license").map(|l| l.lines().next().unwrap_or("").to_owned()),
                homepage: text("homepage"),
                repository: text("repository"),
                documentation: text("documentation"),
                files: text("files"),
            },
        );
        Some(i)
    };
    let mut queue: Vec<(usize, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for d in &project.deps {
        match add(&mut b, &d.name) {
            Some(to) => {
                b.locate(to, d.location.clone());
                b.edge(
                    root,
                    to,
                    d.kind,
                    d.requested.as_deref(),
                    Some(d.location.clone()),
                );
                if seen.insert(d.name.clone()) {
                    queue.push((to, d.name.clone()));
                }
            }
            None if d.kind == DependencyKind::Optional => {}
            None => b.missing(
                root,
                &d.written,
                d.requested.as_deref(),
                d.kind,
                "not installed in this interpreter",
                Some(d.location.clone()),
            ),
        }
    }
    while let Some((from, name)) = queue.pop() {
        let requires = by_name
            .get(&name)
            .and_then(|d| d.get("requires"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for r in requires {
            let Some((dep, requested, marker)) = r.as_str().and_then(requirement) else {
                continue;
            };
            if marker.as_deref().is_some_and(|m| m.contains("extra")) {
                continue;
            }
            let dep = normalise(&dep);
            match add(&mut b, &dep) {
                Some(to) => {
                    b.edge(from, to, DependencyKind::Normal, requested.as_deref(), None);
                    if seen.insert(dep.clone()) {
                        queue.push((to, dep));
                    }
                }
                None if marker.is_some() => {}
                None => b.missing(
                    from,
                    &dep,
                    requested.as_deref(),
                    DependencyKind::Normal,
                    "not installed in this interpreter",
                    None,
                ),
            }
        }
    }
    Ok(b.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_normalise_and_requirements_split() {
        assert_eq!(normalise("Python_Dateutil"), "python-dateutil");
        assert_eq!(normalise("zope.interface"), "zope-interface");
        assert_eq!(
            requirement("requests[socks] (>=2.0) ; python_version < '3.8'"),
            Some((
                "requests".into(),
                Some(">=2.0".into()),
                Some("python_version < '3.8'".into())
            ))
        );
        assert_eq!(requirement("six"), Some(("six".into(), None, None)));
        assert_eq!(
            requirement("pkg @ git+https://x/y.git").map(|r| r.1),
            Some(Some("@ git+https://x/y.git".into()))
        );
        assert_eq!(requirement("-r other.txt"), None);
    }

    #[test]
    fn requirements_files_place_each_line_by_bytes() {
        let mut deps = Vec::new();
        let text = "# pinned\nflask==3.0  # web\n-r base.txt\n  attrs>=23\n";
        requirements_file("requirements-dev.txt", text, &mut deps);
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[0].kind, DependencyKind::Dev);
        let ide_language_api::dependencies::Place::Bytes(r) = &deps[1].location.place else {
            panic!()
        };
        assert_eq!(&text[r.clone()], "attrs>=23");
    }
}
