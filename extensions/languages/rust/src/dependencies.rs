//! Cargo dependencies (Phase 3 028): the graph `Cargo.toml` files declare,
//! the graph `Cargo.lock` pins, and, when the person asks, the graph
//! `cargo metadata --locked` resolves.
//!
//! Reading is pure: the host passes the files' text. Resolution never
//! writes the lockfile (`--locked` fails instead of updating it).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ide_language_api::dependencies::{
    DependencyFile, DependencyGraph, DependencyKind, DependencySource, Facts, FileRole,
    GraphBuilder, Location, Origin, PackageInfo, ResolveCommand, ResolvedOutput,
};
use ide_language_api::prelude::{
    Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    WorkspaceSnapshot,
};
use serde_json::Value;

use ide_language_api::packages::{PackageAnswer, PackageOutput, PackagePlan, PackageRequest};

use crate::providers::{cargo_env, member_matches};

#[derive(Debug)]
pub(crate) struct CargoDependencies {
    id: ProviderId,
}

impl CargoDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.rust/dependencies").expect("valid id"),
        }
    }
}

impl LanguageProvider for CargoDependencies {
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
                program: PathBuf::from("cargo"),
                args: ["metadata", "--format-version", "1", "--locked"]
                    .map(String::from)
                    .to_vec(),
                cwd: project.root.clone(),
                env: cargo_env(),
            },
            output_file: None,
            requires: "Cargo, and a Cargo.lock that is up to date (`--locked` never rewrites it)"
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
        _project: &ProjectDescriptor,
        request: &PackageRequest,
        files: &[DependencySource<'_>],
        folder: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        crate::packages::plan(request, files, folder)
    }
    fn read_package_output(
        &self,
        _project: &ProjectDescriptor,
        request: &PackageRequest,
        output: &PackageOutput<'_>,
    ) -> Result<PackageAnswer, ProviderError> {
        if *request == PackageRequest::Unused {
            return crate::unused_deps::read(output.text, output.success)
                .map(PackageAnswer::Unused);
        }
        crate::packages::read(request, output)
    }
}

/// Every `Cargo.toml` of the snapshot (members are chosen when read) and
/// the root `Cargo.lock`.
pub(crate) fn files(snapshot: &WorkspaceSnapshot) -> Vec<DependencyFile> {
    let mut out: Vec<DependencyFile> = snapshot
        .files()
        .filter(|e| e.file_name() == "Cargo.toml")
        .map(|e| DependencyFile {
            path: e.path.clone(),
            role: FileRole::Manifest,
        })
        .collect();
    // The root first; the bound keeps the nearest manifests.
    out.sort_by_key(|f| (f.path.matches('/').count(), f.path.clone()));
    out.truncate(ide_language_api::dependencies::MAX_DEPENDENCY_FILES - 1);
    if snapshot.files().any(|e| e.path == "Cargo.lock") {
        out.push(DependencyFile {
            path: "Cargo.lock".into(),
            role: FileRole::Lockfile,
        });
    }
    out
}

// ---- manifests ----------------------------------------------------------------------

/// A dependency as one member's manifest declares it.
#[derive(Debug, Clone)]
struct Declared {
    /// The package's own name.
    package: String,
    requested: Option<String>,
    kind: DependencyKind,
    origin: Origin,
    /// A path dependency's folder, relative to the workspace root.
    path: Option<String>,
    location: Location,
}

#[derive(Debug)]
struct Member {
    name: String,
    version: Option<String>,
    /// Folder relative to the workspace root (`""` for the root).
    dir: String,
    manifest: String,
    deps: Vec<Declared>,
}

impl Member {
    fn id(&self) -> String {
        package_id(&self.name, self.version.as_deref())
    }
}

fn package_id(name: &str, version: Option<&str>) -> String {
    match version {
        Some(v) => format!("{name}@{v}"),
        None => name.to_owned(),
    }
}

/// `folder` joined with a relative `path`, `..` and `.` folded; `None` when
/// it leaves the workspace root.
fn join_relative(folder: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    let path = path.replace('\\', "/");
    for part in path.split('/') {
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

fn origin_of(spec: &toml::Table, dir: &str) -> (Origin, Option<String>) {
    if let Some(path) = spec.get("path").and_then(toml::Value::as_str) {
        let rel = join_relative(dir, path);
        return (Origin::Path(path.to_owned()), rel);
    }
    if let Some(git) = spec.get("git").and_then(toml::Value::as_str) {
        let rev = ["rev", "tag", "branch"]
            .iter()
            .find_map(|k| spec.get(*k).and_then(toml::Value::as_str));
        return (
            Origin::Git(match rev {
                Some(r) => format!("{git}#{r}"),
                None => git.to_owned(),
            }),
            None,
        );
    }
    let registry = spec
        .get("registry")
        .and_then(toml::Value::as_str)
        .unwrap_or("crates.io");
    (Origin::Registry(Some(registry.to_owned())), None)
}

/// The dependency tables of one manifest table (`[dependencies]` and
/// friends), each with its key path.
fn dependency_tables(table: &toml::Table) -> Vec<(Vec<String>, DependencyKind, &toml::Table)> {
    let mut out = Vec::new();
    let kinds = [
        ("dependencies", DependencyKind::Normal),
        ("dev-dependencies", DependencyKind::Dev),
        ("dev_dependencies", DependencyKind::Dev),
        ("build-dependencies", DependencyKind::Build),
        ("build_dependencies", DependencyKind::Build),
    ];
    for (key, kind) in kinds {
        if let Some(t) = table.get(key).and_then(toml::Value::as_table) {
            out.push((vec![key.to_owned()], kind, t));
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for (cfg, t) in targets {
            let Some(t) = t.as_table() else { continue };
            for (key, kind) in kinds {
                if let Some(deps) = t.get(key).and_then(toml::Value::as_table) {
                    out.push((
                        vec!["target".into(), cfg.clone(), key.to_owned()],
                        kind,
                        deps,
                    ));
                }
            }
        }
    }
    out
}

fn declared(
    manifest: &str,
    dir: &str,
    table: &toml::Table,
    shared: Option<&toml::Table>,
) -> Vec<Declared> {
    let mut out = Vec::new();
    for (path, kind, deps) in dependency_tables(table) {
        for (key, value) in deps {
            let mut spec = match value {
                toml::Value::String(v) => {
                    toml::Table::from_iter([("version".to_owned(), toml::Value::String(v.clone()))])
                }
                toml::Value::Table(t) => t.clone(),
                _ => continue,
            };
            // `{ workspace = true }`: the workspace's entry, the member's
            // own `optional` and `features` kept.
            let mut spec_dir = dir.to_owned();
            if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true)
                && let Some(entry) = shared.and_then(|s| s.get(key))
            {
                let mut base = match entry {
                    toml::Value::String(v) => toml::Table::from_iter([(
                        "version".to_owned(),
                        toml::Value::String(v.clone()),
                    )]),
                    toml::Value::Table(t) => t.clone(),
                    _ => toml::Table::new(),
                };
                for (k, v) in spec {
                    if k != "workspace" {
                        base.insert(k, v);
                    }
                }
                spec = base;
                spec_dir = String::new();
            }
            let package = spec
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key)
                .to_owned();
            let optional = spec.get("optional").and_then(toml::Value::as_bool) == Some(true);
            let (origin, path_dir) = origin_of(&spec, &spec_dir);
            let mut keys: Vec<&str> = path.iter().map(String::as_str).collect();
            keys.push(key);
            out.push(Declared {
                package,
                requested: spec
                    .get("version")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned),
                kind: if optional && kind == DependencyKind::Normal {
                    DependencyKind::Optional
                } else {
                    kind
                },
                origin,
                path: path_dir,
                location: Location::key(manifest, &keys),
            });
        }
    }
    out
}

struct Workspace {
    members: Vec<Member>,
    notes: Vec<String>,
}

/// The workspace the root manifest describes: its members (the root
/// package and the manifests its `members` patterns match) and what each
/// declares.
fn workspace(files: &[DependencySource<'_>]) -> Result<Workspace, ProviderError> {
    let mut notes = Vec::new();
    let parse = |f: &DependencySource<'_>| -> Result<toml::Table, String> {
        f.text
            .parse::<toml::Table>()
            .map_err(|e| format!("{} is not valid TOML: {}", f.path, e.message()))
    };
    let root_file = files
        .iter()
        .find(|f| f.path == "Cargo.toml")
        .ok_or_else(|| ProviderError::Invalid("the project has no Cargo.toml".into()))?;
    let root = parse(root_file).map_err(ProviderError::Invalid)?;
    let ws = root.get("workspace").and_then(toml::Value::as_table);
    let patterns = |key: &str| -> Vec<String> {
        ws.and_then(|w| w.get(key))
            .and_then(toml::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let (members, exclude) = (patterns("members"), patterns("exclude"));
    let shared_deps = ws
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);
    let shared_version = ws
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str);
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.role == FileRole::Manifest) {
        let dir = f.path.strip_suffix("Cargo.toml").unwrap_or("");
        let dir = dir.trim_end_matches('/');
        let is_member = f.path == "Cargo.toml"
            || (ws.is_some()
                && members.iter().any(|m| member_matches(m, dir))
                && !exclude.iter().any(|e| member_matches(e, dir)));
        if !is_member {
            continue;
        }
        let table = if f.path == "Cargo.toml" {
            root.clone()
        } else {
            match parse(f) {
                Ok(t) => t,
                Err(why) => {
                    notes.push(why);
                    continue;
                }
            }
        };
        let Some(package) = table.get("package").and_then(toml::Value::as_table) else {
            continue;
        };
        let Some(name) = package.get("name").and_then(toml::Value::as_str) else {
            continue;
        };
        let version = match package.get("version") {
            Some(toml::Value::String(v)) => Some(v.clone()),
            Some(toml::Value::Table(t))
                if t.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
            {
                shared_version.map(str::to_owned)
            }
            // Cargo's default for a package without a version.
            None => Some("0.0.0".into()),
            _ => None,
        };
        out.push(Member {
            name: name.to_owned(),
            version,
            dir: dir.to_owned(),
            manifest: f.path.to_owned(),
            deps: declared(f.path, dir, &table, shared_deps),
        });
    }
    if out.is_empty() {
        notes.push("the workspace has no member packages".into());
    }
    Ok(Workspace {
        members: out,
        notes,
    })
}

// ---- static graphs ------------------------------------------------------------------

/// The declared graph, or the locked one when `Cargo.lock` is present.
pub(crate) fn read(files: &[DependencySource<'_>]) -> Result<DependencyGraph, ProviderError> {
    let ws = workspace(files)?;
    match files.iter().find(|f| f.role == FileRole::Lockfile) {
        Some(lock) => match lock.text.parse::<toml::Table>() {
            Ok(table) => Ok(locked(&ws, &table)),
            Err(e) => {
                let mut graph = declared_graph(&ws);
                graph.notes.push(format!(
                    "Cargo.lock is not valid TOML ({}): showing what the manifests declare",
                    e.message()
                ));
                Ok(graph)
            }
        },
        None => Ok(declared_graph(&ws)),
    }
}

fn add_members(b: &mut GraphBuilder, ws: &Workspace) -> Vec<Option<usize>> {
    ws.members
        .iter()
        .map(|m| {
            let i = b.package(&m.id(), &m.name, m.version.as_deref(), Origin::Member)?;
            b.locate(i, Location::key(&m.manifest, &["package", "name"]));
            Some(i)
        })
        .collect()
}

fn member_at<'a>(ws: &'a Workspace, dir: &str) -> Option<(usize, &'a Member)> {
    ws.members.iter().enumerate().find(|(_, m)| m.dir == dir)
}

fn declared_graph(ws: &Workspace) -> DependencyGraph {
    let mut b = GraphBuilder::new(Facts::Declared);
    for n in &ws.notes {
        b.note(n.clone());
    }
    let index = add_members(&mut b, ws);
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for d in &member.deps {
            let to = match d.path.as_deref().and_then(|p| member_at(ws, p)) {
                Some((j, _)) => index[j],
                None => {
                    let id = match &d.origin {
                        Origin::Registry(Some(r)) if r == "crates.io" => d.package.clone(),
                        Origin::Registry(Some(r)) => format!("{} ({r})", d.package),
                        Origin::Path(p) | Origin::Git(p) => format!("{} ({p})", d.package),
                        _ => d.package.clone(),
                    };
                    b.package(&id, &d.package, None, d.origin.clone())
                }
            };
            if let Some(to) = to {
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
    b.finish()
}

fn source_origin(source: Option<&str>) -> Origin {
    let Some(source) = source else {
        return Origin::Path(String::new());
    };
    if let Some(git) = source.strip_prefix("git+") {
        return Origin::Git(git.to_owned());
    }
    let url = source
        .strip_prefix("registry+")
        .or_else(|| source.strip_prefix("sparse+"))
        .unwrap_or(source);
    if url == "https://github.com/rust-lang/crates.io-index" || url == "https://index.crates.io/" {
        Origin::Registry(Some("crates.io".into()))
    } else {
        Origin::Registry(Some(url.to_owned()))
    }
}

struct LockPackage<'a> {
    name: &'a str,
    version: Option<&'a str>,
    source: Option<&'a str>,
    deps: Vec<&'a str>,
}

/// The member a lock entry is: no source, same name and version.
fn lock_member(ws: &Workspace, p: &LockPackage<'_>) -> Option<usize> {
    if p.source.is_some() {
        return None;
    }
    ws.members
        .iter()
        .position(|m| m.name == p.name && m.version.as_deref() == p.version)
}

/// The graph `Cargo.lock` pins: every locked package and its edges; the
/// members' edges carry what their manifests ask for.
fn locked(ws: &Workspace, lock: &toml::Table) -> DependencyGraph {
    let mut b = GraphBuilder::new(Facts::Locked);
    for n in &ws.notes {
        b.note(n.clone());
    }
    let entries: Vec<LockPackage<'_>> = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let p = p.as_table()?;
                    Some(LockPackage {
                        name: p.get("name")?.as_str()?,
                        version: p.get("version").and_then(toml::Value::as_str),
                        source: p.get("source").and_then(toml::Value::as_str),
                        deps: p
                            .get("dependencies")
                            .and_then(toml::Value::as_array)
                            .map(|d| d.iter().filter_map(toml::Value::as_str).collect())
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let member_index = add_members(&mut b, ws);
    // Lock entry -> graph index.
    let mut at: Vec<Option<usize>> = Vec::with_capacity(entries.len());
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut ids: HashMap<String, Option<&str>> = HashMap::new();
    for (e, p) in entries.iter().enumerate() {
        by_name.entry(p.name).or_default().push(e);
        if let Some(m) = lock_member(ws, p) {
            at.push(member_index[m]);
            continue;
        }
        let mut id = package_id(p.name, p.version);
        if ids.get(&id).is_some_and(|s| *s != p.source) {
            id = format!("{id} ({})", p.source.unwrap_or("local"));
        }
        ids.insert(id.clone(), p.source);
        at.push(b.package(&id, p.name, p.version, source_origin(p.source)));
    }
    // "name", "name version" or "name version (source)".
    let find = |spec: &str| -> Option<usize> {
        let mut parts = spec.splitn(3, ' ');
        let name = parts.next()?;
        let version = parts.next();
        let source = parts
            .next()
            .map(|s| s.trim_start_matches('(').trim_end_matches(')'));
        let candidates = by_name.get(name)?;
        candidates.iter().copied().find(|&e| {
            version.is_none_or(|v| entries[e].version == Some(v))
                && source.is_none_or(|s| entries[e].source == Some(s))
        })
    };
    for (e, p) in entries.iter().enumerate() {
        let Some(from) = at[e] else { continue };
        let member = lock_member(ws, p);
        let mut seen: Vec<&str> = Vec::new();
        for spec in &p.deps {
            let Some(t) = find(spec) else {
                b.missing(
                    from,
                    spec.split(' ').next().unwrap_or(spec),
                    None,
                    DependencyKind::Normal,
                    "Cargo.lock names a package it does not list",
                    None,
                );
                continue;
            };
            let Some(to) = at[t] else { continue };
            let name = entries[t].name;
            seen.push(name);
            let declared: Vec<&Declared> = member
                .map(|m| {
                    ws.members[m]
                        .deps
                        .iter()
                        .filter(|d| d.package == name)
                        .collect()
                })
                .unwrap_or_default();
            if declared.is_empty() {
                b.edge(from, to, DependencyKind::Normal, None, None);
            }
            for d in declared {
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
        if let Some(m) = member {
            for d in &ws.members[m].deps {
                if !seen.contains(&d.package.as_str()) {
                    b.missing(
                        from,
                        &d.package,
                        d.requested.as_deref(),
                        d.kind,
                        "declared but not in Cargo.lock: Cargo updates the lockfile on the next build",
                        Some(d.location.clone()),
                    );
                }
            }
        }
    }
    for (m, member) in ws.members.iter().enumerate() {
        let listed = entries
            .iter()
            .any(|p| p.source.is_none() && p.name == member.name);
        if !listed && let Some(i) = member_index[m] {
            b.missing(
                i,
                &member.name,
                None,
                DependencyKind::Normal,
                "this member is not in Cargo.lock: Cargo updates the lockfile on the next build",
                None,
            );
        }
    }
    b.finish()
}

// ---- resolved graph -----------------------------------------------------------------

/// The graph `cargo metadata` printed.
pub(crate) fn resolved(
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let json: Value = serde_json::from_str(text)
        .map_err(|e| ProviderError::Invalid(format!("cargo metadata printed no JSON: {e}")))?;
    let ws = workspace(files).ok();
    let members: Vec<&str> = json
        .get("workspace_members")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let packages = json
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Invalid("cargo metadata printed no packages".into()))?;
    let mut b = GraphBuilder::new(Facts::Resolved);
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut ids: HashMap<String, Option<&str>> = HashMap::new();
    let mut requirements: HashMap<&str, &Value> = HashMap::new();
    for p in packages {
        let (Some(meta_id), Some(name)) = (
            p.get("id").and_then(Value::as_str),
            p.get("name").and_then(Value::as_str),
        ) else {
            continue;
        };
        let version = p.get("version").and_then(Value::as_str);
        let source = p.get("source").and_then(Value::as_str);
        let member = members.contains(&meta_id);
        let mut id = package_id(name, version);
        if ids.get(&id).is_some_and(|s| *s != source) {
            id = format!("{id} ({})", source.unwrap_or(meta_id));
        }
        ids.insert(id.clone(), source);
        let origin = if member {
            Origin::Member
        } else {
            source_origin(source)
        };
        let Some(i) = b.package(&id, name, version, origin) else {
            continue;
        };
        let text = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_owned);
        b.info(
            i,
            PackageInfo {
                description: text("description"),
                license: text("license"),
                homepage: text("homepage"),
                repository: text("repository"),
                documentation: text("documentation"),
                // The package's own folder (its sources, in Cargo's cache
                // for registry packages).
                files: text("manifest_path")
                    .and_then(|m| m.rsplit_once(['/', '\\']).map(|(d, _)| d.to_owned())),
            },
        );
        if member
            && let Some(m) = ws
                .as_ref()
                .and_then(|w| w.members.iter().find(|m| m.name == name))
        {
            b.locate(i, Location::key(&m.manifest, &["package", "name"]));
        }
        index.insert(meta_id, i);
        if let Some(deps) = p.get("dependencies") {
            requirements.insert(meta_id, deps);
        }
    }
    let nodes = json
        .get("resolve")
        .and_then(|r| r.get("nodes"))
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Invalid("cargo metadata printed no resolve graph".into()))?;
    for node in nodes {
        let Some(from_id) = node.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(&from) = index.get(from_id) else {
            continue;
        };
        let from_name = b.packages()[from].name.clone();
        let member = ws
            .as_ref()
            .and_then(|w| w.members.iter().find(|m| m.name == from_name));
        for dep in node
            .get("deps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(&to) = dep
                .get("pkg")
                .and_then(Value::as_str)
                .and_then(|p| index.get(p))
            else {
                continue;
            };
            let to_name = b.packages()[to].name.clone();
            let kinds: Vec<DependencyKind> = dep
                .get("dep_kinds")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|k| match k.get("kind").and_then(Value::as_str) {
                            Some("dev") => DependencyKind::Dev,
                            Some("build") => DependencyKind::Build,
                            _ => DependencyKind::Normal,
                        })
                        .collect()
                })
                .unwrap_or_else(|| vec![DependencyKind::Normal]);
            let requested = |kind: DependencyKind| -> Option<String> {
                requirements
                    .get(from_id)?
                    .as_array()?
                    .iter()
                    .find(|d| {
                        d.get("name").and_then(Value::as_str) == Some(to_name.as_str())
                            && match d.get("kind").and_then(Value::as_str) {
                                Some("dev") => kind == DependencyKind::Dev,
                                Some("build") => kind == DependencyKind::Build,
                                _ => kind == DependencyKind::Normal,
                            }
                    })?
                    .get("req")?
                    .as_str()
                    .map(str::to_owned)
            };
            for kind in kinds {
                let declared = member.and_then(|m| {
                    m.deps.iter().find(|d| {
                        d.package == to_name
                            && (d.kind == kind
                                || (d.kind == DependencyKind::Optional
                                    && kind == DependencyKind::Normal))
                    })
                });
                let location = declared.map(|d| d.location.clone());
                if let Some(l) = &location {
                    b.locate(to, l.clone());
                }
                let kind = declared.map_or(kind, |d| d.kind);
                b.edge(from, to, kind, requested(kind).as_deref(), location);
            }
        }
    }
    Ok(b.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src<'a>(path: &'a str, text: &'a str) -> DependencySource<'a> {
        DependencySource {
            path,
            role: if path.ends_with(".lock") {
                FileRole::Lockfile
            } else {
                FileRole::Manifest
            },
            text,
        }
    }

    #[test]
    fn relative_paths_fold_and_stay_inside() {
        assert_eq!(
            join_relative("crates/a", "../b").as_deref(),
            Some("crates/b")
        );
        assert_eq!(join_relative("", "./x/").as_deref(), Some("x"));
        assert_eq!(join_relative("a", "../../x"), None);
    }

    #[test]
    fn a_lone_manifest_declares_its_dependencies() {
        let toml = r#"
[package]
name = "app"
version = "0.1.0"
[dependencies]
serde = "1"
json = { package = "serde_json", version = "1.0", optional = true }
local = { path = "../local" }
[dev-dependencies]
tempfile = "3"
[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;
        let g = read(&[src("Cargo.toml", toml)]).unwrap();
        assert_eq!(g.facts, Facts::Declared);
        g.check().unwrap();
        let app = g.find("app@0.1.0").unwrap();
        let edge = |name: &str| {
            g.edges
                .iter()
                .find(|e| e.from == app && g.packages[e.to].name == name)
                .unwrap()
        };
        assert_eq!(edge("serde").requested.as_deref(), Some("1"));
        assert_eq!(edge("serde_json").kind, DependencyKind::Optional);
        assert_eq!(
            edge("serde_json").location,
            Some(Location::key("Cargo.toml", &["dependencies", "json"]))
        );
        assert_eq!(edge("tempfile").kind, DependencyKind::Dev);
        assert_eq!(
            edge("libc").location,
            Some(Location::key(
                "Cargo.toml",
                &["target", "cfg(unix)", "dependencies", "libc"]
            ))
        );
        assert!(matches!(
            g.packages[edge("local").to].origin,
            Origin::Path(_)
        ));
    }
}
