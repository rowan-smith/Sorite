//! npm, pnpm and Yarn dependencies (Phase 3 028): the graph the
//! workspace's `package.json` files declare, the graph its lockfile pins
//! (`package-lock.json` v2/v3, `pnpm-lock.yaml` v6 to v9, `yarn.lock` of
//! Yarn 1 and of Yarn 2+), and, when the person asks, the graph the
//! package manager lists from what is installed (`npm ls`, `pnpm list`,
//! `yarn list` / `yarn info`).
//!
//! Reading is pure: the host passes the files' text. Listing reads
//! `node_modules` only; it never installs or rewrites the lockfile.

use std::collections::HashMap;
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
use serde_json::{Map, Value};

use crate::model::{Manager, parse_pnpm_workspace, workspace_includes};

/// The lockfiles, in the order a package manager prefers them.
const LOCKFILES: &[&str] = &[
    "pnpm-lock.yaml",
    "yarn.lock",
    "package-lock.json",
    "npm-shrinkwrap.json",
];

/// `package.json` keys and the kind of dependency each declares.
const KINDS: &[(&str, DependencyKind)] = &[
    ("dependencies", DependencyKind::Normal),
    ("devDependencies", DependencyKind::Dev),
    ("optionalDependencies", DependencyKind::Optional),
    ("peerDependencies", DependencyKind::Peer),
];

#[derive(Debug)]
pub(crate) struct NodeDependencies {
    id: ProviderId,
}

impl NodeDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: crate::providers::id("sorite.javascript/dependencies"),
        }
    }
}

impl LanguageProvider for NodeDependencies {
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
        let manager = crate::tasks::manager(project);
        // Yarn 2 and later name their format above the packages.
        let berry = manager == Manager::Yarn
            && ide_language_api::support::read_file_start(&project.root.join("yarn.lock"), 4096)
                .is_some_and(|t| t.contains("__metadata:"));
        let args: &[&str] = match manager {
            Manager::Npm => &["ls", "--all", "--json"],
            Manager::Pnpm => &["list", "--recursive", "--depth", "Infinity", "--json"],
            Manager::Yarn if berry => &["info", "--all", "--recursive", "--json"],
            Manager::Yarn => &["list", "--json", "--no-progress"],
        };
        Ok(ResolveCommand {
            invocation: Invocation {
                program: PathBuf::from(manager.program()),
                args: args.iter().map(|a| (*a).to_owned()).collect(),
                cwd: project.root.clone(),
                env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
            },
            output_file: None,
            requires: format!(
                "{} and installed packages (run its install task first); listing reads node_modules and never installs",
                manager.program()
            ),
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
        _folder: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        if *request == PackageRequest::Unused {
            return Ok(crate::unused_deps::plan(&project.root));
        }
        crate::packages::plan(crate::tasks::manager(project), request, files)
    }
    fn read_package_output(
        &self,
        project: &ProjectDescriptor,
        request: &PackageRequest,
        output: &PackageOutput<'_>,
    ) -> Result<PackageAnswer, ProviderError> {
        if *request == PackageRequest::Unused {
            return crate::unused_deps::read(output.text).map(PackageAnswer::Unused);
        }
        crate::packages::read(crate::tasks::manager(project), request, output)
    }
}

/// Every `package.json` of the snapshot (members are chosen when read),
/// the root `pnpm-workspace.yaml` and the root lockfile.
pub(crate) fn files(snapshot: &WorkspaceSnapshot) -> Vec<DependencyFile> {
    let mut out: Vec<DependencyFile> = snapshot
        .files()
        .filter(|e| e.file_name() == "package.json")
        .map(|e| DependencyFile {
            path: e.path.clone(),
            role: FileRole::Manifest,
        })
        .collect();
    out.sort_by_key(|f| (f.path.matches('/').count(), f.path.clone()));
    out.truncate(ide_language_api::dependencies::MAX_DEPENDENCY_FILES - 2);
    let has = |name: &str| snapshot.files().any(|e| e.path == name);
    if has("pnpm-workspace.yaml") {
        out.push(DependencyFile {
            path: "pnpm-workspace.yaml".into(),
            role: FileRole::Manifest,
        });
    }
    if let Some(lock) = LOCKFILES.iter().find(|l| has(l)) {
        out.push(DependencyFile {
            path: (*lock).into(),
            role: FileRole::Lockfile,
        });
    }
    out
}

// ---- manifests ----------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Declared {
    /// The key it is written under (an alias for `npm:` specs).
    key: String,
    /// The package's own name.
    package: String,
    requested: String,
    kind: DependencyKind,
    origin: Origin,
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

/// What a spec (`^1.2`, `npm:other@2`, `workspace:*`, `file:../x`,
/// `github:a/b`) asks for: the package name and where it comes from.
fn spec_origin(key: &str, spec: &str) -> (String, Origin) {
    if let Some(alias) = spec.strip_prefix("npm:") {
        // `npm:name@range`, the name possibly scoped.
        let at = alias[1..].find('@').map(|i| i + 1);
        let name = at.map_or(alias, |i| &alias[..i]);
        return (name.to_owned(), Origin::Registry(Some("npm".into())));
    }
    if spec.starts_with("workspace:") {
        return (key.to_owned(), Origin::Member);
    }
    for prefix in ["file:", "link:", "portal:"] {
        if let Some(path) = spec.strip_prefix(prefix) {
            return (key.to_owned(), Origin::Path(path.to_owned()));
        }
    }
    let git = [
        "git+",
        "git:",
        "github:",
        "gitlab:",
        "bitbucket:",
        "http:",
        "https:",
    ];
    if git.iter().any(|p| spec.starts_with(p))
        || (spec.contains('/') && !spec.starts_with('.') && !spec.contains(' '))
    {
        return (key.to_owned(), Origin::Git(spec.to_owned()));
    }
    (key.to_owned(), Origin::Registry(Some("npm".into())))
}

fn declared(manifest: &str, json: &Map<String, Value>) -> Vec<Declared> {
    let mut out = Vec::new();
    for (section, kind) in KINDS {
        let Some(deps) = json.get(*section).and_then(Value::as_object) else {
            continue;
        };
        for (key, spec) in deps {
            let spec = spec.as_str().unwrap_or("");
            // An optional peer is optional.
            let optional_peer = *kind == DependencyKind::Peer
                && json
                    .get("peerDependenciesMeta")
                    .and_then(|m| m.get(key))
                    .and_then(|m| m.get("optional"))
                    .and_then(Value::as_bool)
                    == Some(true);
            let (package, origin) = spec_origin(key, spec);
            out.push(Declared {
                key: key.clone(),
                package,
                requested: spec.to_owned(),
                kind: if optional_peer {
                    DependencyKind::Optional
                } else {
                    *kind
                },
                origin,
                location: Location::key(manifest, &[section, key]),
            });
        }
    }
    out
}

struct Workspace {
    members: Vec<Member>,
    notes: Vec<String>,
}

impl Workspace {
    fn member_named(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|m| m.name == name)
    }

    fn member_at(&self, dir: &str) -> Option<usize> {
        self.members.iter().position(|m| m.dir == dir)
    }
}

/// The workspace the root `package.json` describes: its root package and
/// the members its `workspaces` (or `pnpm-workspace.yaml`) patterns match.
fn workspace(files: &[DependencySource<'_>]) -> Result<Workspace, ProviderError> {
    let mut notes = Vec::new();
    let parse = |f: &DependencySource<'_>| -> Result<Map<String, Value>, String> {
        match serde_json::from_str::<Value>(f.text) {
            Ok(Value::Object(o)) => Ok(o),
            Ok(_) => Err(format!("{} is not an object", f.path)),
            Err(e) => Err(format!("{} is not valid JSON: {e}", f.path)),
        }
    };
    let root_file = files
        .iter()
        .find(|f| f.path == "package.json")
        .ok_or_else(|| ProviderError::Invalid("the project has no package.json".into()))?;
    let root = parse(root_file).map_err(ProviderError::Invalid)?;
    let mut patterns: Vec<String> = match root.get("workspaces") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Some(Value::Object(o)) => o
            .get("packages")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    if let Some(pnpm) = files.iter().find(|f| f.path == "pnpm-workspace.yaml") {
        patterns.extend(parse_pnpm_workspace(pnpm.text));
    }
    let mut members = Vec::new();
    for f in files
        .iter()
        .filter(|f| f.role == FileRole::Manifest && f.path.ends_with("package.json"))
    {
        let dir = f.path.strip_suffix("package.json").unwrap_or("");
        let dir = dir.trim_end_matches('/');
        // Installed packages are never members.
        if dir.split('/').any(|p| p == "node_modules") {
            continue;
        }
        if !(dir.is_empty() || workspace_includes(&patterns, dir)) {
            continue;
        }
        let json = if dir.is_empty() {
            root.clone()
        } else {
            match parse(f) {
                Ok(j) => j,
                Err(why) => {
                    notes.push(why);
                    continue;
                }
            }
        };
        let name = json
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if dir.is_empty() {
                    "(root)".into()
                } else {
                    dir.to_owned()
                }
            });
        members.push(Member {
            name,
            version: json
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            dir: dir.to_owned(),
            manifest: f.path.to_owned(),
            deps: declared(f.path, &json),
        });
    }
    Ok(Workspace { members, notes })
}

// ---- static graphs ------------------------------------------------------------------

/// The declared graph, or the locked one when a lockfile is present.
pub(crate) fn read(files: &[DependencySource<'_>]) -> Result<DependencyGraph, ProviderError> {
    let ws = workspace(files)?;
    let Some(lock) = files.iter().find(|f| f.role == FileRole::Lockfile) else {
        return Ok(declared_graph(&ws));
    };
    let result = match lock.path {
        "package-lock.json" | "npm-shrinkwrap.json" => npm_locked(&ws, lock),
        "pnpm-lock.yaml" => pnpm_locked(&ws, lock),
        "yarn.lock" => yarn_locked(&ws, lock),
        other => Err(format!("{other} is not a lockfile this provider reads")),
    };
    Ok(result.unwrap_or_else(|why| {
        let mut graph = declared_graph(&ws);
        graph
            .notes
            .push(format!("{why}: showing what the manifests declare"));
        graph
    }))
}

fn builder(ws: &Workspace, facts: Facts) -> (GraphBuilder, Vec<Option<usize>>) {
    let mut b = GraphBuilder::new(facts);
    for n in &ws.notes {
        b.note(n.clone());
    }
    let index = ws
        .members
        .iter()
        .map(|m| {
            let i = b.package(&m.id(), &m.name, m.version.as_deref(), Origin::Member)?;
            b.locate(i, Location::key(&m.manifest, &["name"]));
            Some(i)
        })
        .collect();
    (b, index)
}

fn declared_graph(ws: &Workspace) -> DependencyGraph {
    let (mut b, index) = builder(ws, Facts::Declared);
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for d in &member.deps {
            let to = match ws.member_named(&d.package) {
                Some(j)
                    if matches!(
                        d.origin,
                        Origin::Member | Origin::Path(_) | Origin::Registry(_)
                    ) =>
                {
                    index[j]
                }
                _ => {
                    let id = match &d.origin {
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
                    Some(&d.requested),
                    Some(d.location.clone()),
                );
            }
        }
    }
    b.finish()
}

/// Add the member edges for `member` given how each dependency `name`
/// resolved (`find`); dependencies that did not resolve are missing.
fn member_edges(
    b: &mut GraphBuilder,
    from: usize,
    member: &Member,
    lockfile: &str,
    mut find: impl FnMut(&mut GraphBuilder, &Declared) -> Option<usize>,
) {
    for d in &member.deps {
        match find(b, d) {
            Some(to) => {
                b.locate(to, d.location.clone());
                b.edge(
                    from,
                    to,
                    d.kind,
                    Some(&d.requested),
                    Some(d.location.clone()),
                );
            }
            // A peer or optional dependency may be left out on purpose.
            None if matches!(d.kind, DependencyKind::Peer | DependencyKind::Optional) => {}
            None => b.missing(
                from,
                &d.package,
                Some(&d.requested),
                d.kind,
                &format!("declared but not in {lockfile}: the next install updates it"),
                Some(d.location.clone()),
            ),
        }
    }
}

fn npm_origin(resolved: Option<&str>, link: bool) -> Origin {
    match resolved {
        _ if link => Origin::Member,
        Some(r) if r.starts_with("git+") || r.starts_with("git:") => Origin::Git(r.to_owned()),
        Some(r) if r.starts_with("file:") => Origin::Path(r.to_owned()),
        Some(r) if r.starts_with("https://registry.npmjs.org/") => {
            Origin::Registry(Some("npm".into()))
        }
        Some(r) => Origin::Registry(Some(r.split("/-/").next().unwrap_or(r).to_owned())),
        None => Origin::Unknown,
    }
}

/// `package-lock.json` v2/v3: `packages` keyed by install folder; a
/// dependency resolves like Node does, from the nearest `node_modules` up.
fn npm_locked(ws: &Workspace, lock: &DependencySource<'_>) -> Result<DependencyGraph, String> {
    let json: Value = serde_json::from_str(lock.text)
        .map_err(|e| format!("{} is not valid JSON ({e})", lock.path))?;
    let packages = json
        .get("packages")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            format!(
                "{} has no `packages` (lockfile version {} is read from npm 7 on)",
                lock.path,
                json.get("lockfileVersion").unwrap_or(&Value::Null)
            )
        })?;
    let (mut b, members) = builder(ws, Facts::Locked);
    // Folder key -> graph index.
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (m, member) in ws.members.iter().enumerate() {
        if let Some(i) = members[m] {
            at.insert(member.dir.as_str(), i);
        }
    }
    for (key, entry) in packages {
        if key.is_empty() || at.contains_key(key.as_str()) {
            continue;
        }
        let link = entry.get("link").and_then(Value::as_bool) == Some(true);
        if link {
            // `node_modules/x` -> the member folder it links.
            if let Some(target) = entry.get("resolved").and_then(Value::as_str)
                && let Some(m) = ws.member_at(target)
                && let Some(i) = members[m]
            {
                at.insert(key.as_str(), i);
            }
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_else(|| key.rsplit_once("node_modules/").map_or(key, |(_, n)| n));
        let version = entry.get("version").and_then(Value::as_str);
        let origin = npm_origin(entry.get("resolved").and_then(Value::as_str), false);
        if let Some(i) = b.package(&package_id(name, version), name, version, origin) {
            b.info(
                i,
                PackageInfo {
                    license: entry
                        .get("license")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    // Its install folder, relative to the project root.
                    files: Some(key.clone()),
                    ..PackageInfo::default()
                },
            );
            at.insert(key.as_str(), i);
        }
    }
    // Where `name` is installed for the package at `folder`.
    let find = |folder: &str, name: &str| -> Option<usize> {
        let mut base = folder.to_owned();
        loop {
            let key = if base.is_empty() {
                format!("node_modules/{name}")
            } else {
                format!("{base}/node_modules/{name}")
            };
            if let Some(&i) = at.get(key.as_str()) {
                return Some(i);
            }
            if base.is_empty() {
                return None;
            }
            // Up one package folder: strip `/node_modules/<name>` or a folder.
            base = match base.rfind("/node_modules/") {
                Some(i) => base[..i].to_owned(),
                None if base.starts_with("node_modules/") => String::new(),
                None => base
                    .rsplit_once('/')
                    .map_or(String::new(), |(p, _)| p.to_owned()),
            };
        }
    };
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = members[m] else { continue };
        member_edges(&mut b, from, member, lock.path, |_, d| {
            find(&member.dir, &d.key)
        });
    }
    for (key, entry) in packages {
        if key.is_empty() || ws.member_at(key).is_some() {
            continue;
        }
        let Some(&from) = at.get(key.as_str()) else {
            continue;
        };
        if entry.get("link").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        for (section, kind) in KINDS {
            // Installed packages' dev dependencies are never installed.
            if *kind == DependencyKind::Dev {
                continue;
            }
            for (name, spec) in entry
                .get(*section)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                match find(key, name) {
                    Some(to) => b.edge(from, to, *kind, spec.as_str(), None),
                    None if *kind == DependencyKind::Normal => b.missing(
                        from,
                        name,
                        spec.as_str(),
                        *kind,
                        "not installed according to the lockfile",
                        None,
                    ),
                    None => {}
                }
            }
        }
    }
    Ok(b.finish())
}

/// `name@version(peer@x)` or `/name@version` -> (`name`, `version`).
fn pnpm_key(key: &str) -> Option<(&str, &str)> {
    let key = key.trim_start_matches('/');
    let key = key.split('(').next().unwrap_or(key);
    let at = key[1..].find('@')? + 1;
    Some((&key[..at], &key[at + 1..]))
}

/// A pnpm version reference (`1.2.3(peer@1)`, `link:../x`, or in v6 a
/// path `/name@1.2.3`) -> the version or link.
fn pnpm_version(reference: &str) -> &str {
    reference.split('(').next().unwrap_or(reference)
}

/// `pnpm-lock.yaml`: `importers` (the members) and `packages`/`snapshots`.
fn pnpm_locked(ws: &Workspace, lock: &DependencySource<'_>) -> Result<DependencyGraph, String> {
    let json =
        yaml_value(lock.text).map_err(|e| format!("{} is not valid YAML ({e})", lock.path))?;
    let (mut b, members) = builder(ws, Facts::Locked);
    let packages = json.get("packages").and_then(Value::as_object);
    // v9 keeps each package's dependencies in `snapshots`, v6 in `packages`.
    let snapshots = json
        .get("snapshots")
        .and_then(Value::as_object)
        .or(packages);
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut add = |b: &mut GraphBuilder, name: &str, version: &str| -> Option<usize> {
        let id = format!("{name}@{version}");
        if let Some(&i) = at.get(&id) {
            return Some(i);
        }
        let entry = packages.and_then(|p| p.get(&id).or_else(|| p.get(&format!("/{id}"))));
        let origin = match entry
            .and_then(|e| e.get("resolution"))
            .and_then(|r| r.get("tarball").or_else(|| r.get("repo")))
            .and_then(Value::as_str)
        {
            Some(url) if url.contains("git") => Origin::Git(url.to_owned()),
            Some(url) => Origin::Registry(Some(url.to_owned())),
            None => Origin::Registry(Some("npm".into())),
        };
        let i = b.package(&id, name, Some(version), origin)?;
        at.insert(id, i);
        Some(i)
    };
    let importers = json.get("importers").and_then(Value::as_object);
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = members[m] else { continue };
        let key = if member.dir.is_empty() {
            "."
        } else {
            member.dir.as_str()
        };
        // Lockfiles of single projects (v5/v6) list the root's
        // dependencies at the top level.
        let importer = importers
            .and_then(|i| i.get(key))
            .or_else(|| (member.dir.is_empty() && importers.is_none()).then_some(&json));
        member_edges(&mut b, from, member, lock.path, |b, d| {
            let section = KINDS.iter().find(|(_, k)| *k == d.kind).map(|(s, _)| *s)?;
            let entry = importer?
                .get(section)
                .or_else(|| importer?.get("dependencies"))?
                .get(&d.key)?;
            let version = entry
                .get("version")
                .or(Some(entry))
                .and_then(Value::as_str)?;
            let version = pnpm_version(version);
            if let Some(path) = version.strip_prefix("link:") {
                let dir = join(&member.dir, path);
                return ws.member_at(&dir).and_then(|j| members[j]);
            }
            let (name, version) = match pnpm_key(version) {
                // v6 importers may name `/other@1.0.0` for aliases.
                Some((n, v)) if version.contains('@') => (n.to_owned(), v.to_owned()),
                _ => (d.package.clone(), version.to_owned()),
            };
            add(b, &name, &version)
        });
    }
    if let Some(snapshots) = snapshots {
        for (key, entry) in snapshots {
            let Some((name, version)) = pnpm_key(key) else {
                continue;
            };
            let Some(from) = add(&mut b, name, pnpm_version(version)) else {
                continue;
            };
            for (section, kind) in [
                ("dependencies", DependencyKind::Normal),
                ("optionalDependencies", DependencyKind::Optional),
            ] {
                for (dep, reference) in entry
                    .get(section)
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    let Some(reference) = reference.as_str() else {
                        continue;
                    };
                    let reference = pnpm_version(reference);
                    let (name, version) = match pnpm_key(reference) {
                        Some((n, v)) if reference.contains('@') => (n.to_owned(), v.to_owned()),
                        _ => (dep.clone(), reference.to_owned()),
                    };
                    if let Some(to) = add(&mut b, &name, &version) {
                        b.edge(from, to, kind, None, None);
                    }
                }
            }
        }
    }
    Ok(b.finish())
}

fn join(dir: &str, path: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// A Yarn lockfile entry.
#[derive(Debug, Default)]
struct YarnEntry {
    /// The descriptors it satisfies (`a@^1.0.0`, `a@npm:^1.0.0`).
    descriptors: Vec<String>,
    name: String,
    version: Option<String>,
    resolved: Option<String>,
    deps: Vec<(String, String)>,
}

/// The name of a descriptor `name@range` (the name may be scoped).
fn descriptor_name(descriptor: &str) -> &str {
    match descriptor.get(1..).and_then(|s| s.find('@')) {
        Some(i) => &descriptor[..i + 1],
        None => descriptor,
    }
}

/// Yarn 1's own format: blocks of `descriptors:` with indented fields.
fn yarn_v1(text: &str) -> Vec<YarnEntry> {
    let unquote = |s: &str| s.trim().trim_matches('"').to_owned();
    let mut out: Vec<YarnEntry> = Vec::new();
    let mut in_deps = false;
    for line in text.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        if indent == 0 {
            let descriptors: Vec<String> = body
                .trim_end_matches(':')
                .split(", ")
                .map(unquote)
                .collect();
            let name = descriptors
                .first()
                .map(|d| descriptor_name(d).to_owned())
                .unwrap_or_default();
            out.push(YarnEntry {
                descriptors,
                name,
                ..YarnEntry::default()
            });
            in_deps = false;
            continue;
        }
        let Some(entry) = out.last_mut() else {
            continue;
        };
        if indent <= 2 {
            in_deps = body == "dependencies:" || body == "optionalDependencies:";
            if let Some((k, v)) = body.split_once(' ') {
                match k {
                    "version" => entry.version = Some(unquote(v)),
                    "resolved" => entry.resolved = Some(unquote(v)),
                    _ => {}
                }
            }
        } else if in_deps && let Some((k, v)) = body.split_once(' ') {
            entry.deps.push((unquote(k), unquote(v)));
        }
    }
    out
}

/// Yarn 2+: YAML whose keys are comma-separated descriptors.
fn yarn_berry(json: &Value) -> Vec<YarnEntry> {
    let mut out = Vec::new();
    for (key, entry) in json.as_object().into_iter().flatten() {
        if key == "__metadata" {
            continue;
        }
        let descriptors: Vec<String> = key.split(", ").map(|d| d.trim().to_owned()).collect();
        let name = descriptors
            .first()
            .map(|d| descriptor_name(d).to_owned())
            .unwrap_or_default();
        let mut deps = Vec::new();
        for section in ["dependencies", "optionalDependencies"] {
            for (k, v) in entry
                .get(section)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                deps.push((k.clone(), v.as_str().unwrap_or("").to_owned()));
            }
        }
        out.push(YarnEntry {
            descriptors,
            name,
            version: entry
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            resolved: entry
                .get("resolution")
                .and_then(Value::as_str)
                .map(str::to_owned),
            deps,
        });
    }
    out
}

fn yarn_locked(ws: &Workspace, lock: &DependencySource<'_>) -> Result<DependencyGraph, String> {
    let berry = lock.text.contains("__metadata:");
    let entries = if berry {
        yarn_berry(
            &yaml_value(lock.text).map_err(|e| format!("{} is not valid YAML ({e})", lock.path))?,
        )
    } else {
        yarn_v1(lock.text)
    };
    let (mut b, members) = builder(ws, Facts::Locked);
    let mut by_descriptor: HashMap<&str, usize> = HashMap::new();
    let mut at: Vec<Option<usize>> = Vec::with_capacity(entries.len());
    for (e, entry) in entries.iter().enumerate() {
        for d in &entry.descriptors {
            by_descriptor.insert(d.as_str(), e);
        }
        let workspace = entry.descriptors.iter().any(|d| d.contains("@workspace:"));
        let i = if workspace {
            ws.member_named(&entry.name).and_then(|m| members[m])
        } else {
            let origin = match entry.resolved.as_deref() {
                Some(r) if r.contains("git") => Origin::Git(r.to_owned()),
                Some(r)
                    if r.contains("registry.yarnpkg.com")
                        || r.contains("registry.npmjs.org")
                        || r.contains("@npm:") =>
                {
                    Origin::Registry(Some("npm".into()))
                }
                Some(r) => Origin::Registry(Some(r.split('#').next().unwrap_or(r).to_owned())),
                None => Origin::Unknown,
            };
            b.package(
                &package_id(&entry.name, entry.version.as_deref()),
                &entry.name,
                entry.version.as_deref(),
                origin,
            )
        };
        at.push(i);
    }
    // `name@range`: Yarn 2+ writes `npm:` before plain ranges.
    let lookup = |name: &str, range: &str| -> Option<usize> {
        let plain = format!("{name}@{range}");
        let npm = format!("{name}@npm:{range}");
        by_descriptor
            .get(plain.as_str())
            .or_else(|| by_descriptor.get(npm.as_str()))
            .copied()
    };
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = members[m] else { continue };
        member_edges(&mut b, from, member, lock.path, |_, d| {
            if d.origin == Origin::Member || d.requested.starts_with("workspace:") {
                return ws.member_named(&d.package).and_then(|j| members[j]);
            }
            // Yarn 1 links a workspace member without a lockfile entry.
            lookup(&d.key, &d.requested)
                .and_then(|e| at[e])
                .or_else(|| ws.member_named(&d.package).and_then(|j| members[j]))
        });
    }
    for (e, entry) in entries.iter().enumerate() {
        let Some(from) = at[e] else { continue };
        if entry.descriptors.iter().any(|d| d.contains("@workspace:")) {
            continue;
        }
        for (name, range) in &entry.deps {
            match lookup(name, range).and_then(|t| at[t]) {
                Some(to) => b.edge(from, to, DependencyKind::Normal, Some(range), None),
                None => b.missing(
                    from,
                    name,
                    Some(range),
                    DependencyKind::Normal,
                    "yarn.lock has no entry for it",
                    None,
                ),
            }
        }
    }
    Ok(b.finish())
}

// ---- YAML ---------------------------------------------------------------------------

/// Deepest YAML nesting read.
const MAX_YAML_DEPTH: usize = 64;

/// A YAML document as JSON values, through the same `saphyr-parser` event
/// stream the IDE's structured reader uses. Aliases are never expanded
/// (they read as null), so a document costs what it says; tags are
/// ignored and every scalar is a string.
pub(crate) fn yaml_value(text: &str) -> Result<Value, String> {
    use saphyr_parser::{Event, Parser};
    enum Frame {
        Map(Map<String, Value>, Option<String>),
        Seq(Vec<Value>),
    }
    let mut stack: Vec<Frame> = Vec::new();
    let mut done: Option<Value> = None;
    let push =
        |stack: &mut Vec<Frame>, done: &mut Option<Value>, value: Value| match stack.last_mut() {
            Some(Frame::Map(map, key)) => match key.take() {
                Some(k) => {
                    map.insert(k, value);
                }
                None => {
                    *key = Some(match value {
                        Value::String(s) => s,
                        other => other.to_string(),
                    })
                }
            },
            Some(Frame::Seq(items)) => items.push(value),
            None => {
                if done.is_none() {
                    *done = Some(value);
                }
            }
        };
    for item in Parser::new_from_str(text) {
        let (event, _) = item.map_err(|e| e.info().to_owned())?;
        match event {
            Event::Scalar(value, ..) => {
                push(&mut stack, &mut done, Value::String(value.into_owned()))
            }
            Event::Alias(_) => push(&mut stack, &mut done, Value::Null),
            Event::MappingStart(..) | Event::SequenceStart(..) if stack.len() >= MAX_YAML_DEPTH => {
                return Err(format!("nested deeper than {MAX_YAML_DEPTH}"));
            }
            Event::MappingStart(..) => stack.push(Frame::Map(Map::new(), None)),
            Event::SequenceStart(..) => stack.push(Frame::Seq(Vec::new())),
            Event::MappingEnd | Event::SequenceEnd => {
                let value = match stack.pop() {
                    Some(Frame::Map(map, _)) => Value::Object(map),
                    Some(Frame::Seq(items)) => Value::Array(items),
                    None => continue,
                };
                push(&mut stack, &mut done, value);
            }
            _ => {}
        }
    }
    Ok(done.unwrap_or(Value::Null))
}

// ---- resolved graphs ----------------------------------------------------------------

/// What the package manager listed: `npm ls --json` and `yarn list --json`
/// trees, `pnpm list --json` importers, or `yarn info --json` lines.
pub(crate) fn resolved(
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let ws = workspace(files).unwrap_or(Workspace {
        members: Vec::new(),
        notes: Vec::new(),
    });
    let trimmed = text.trim_start();
    let first: Option<Value> = serde_json::from_str(trimmed).ok();
    let graph = match first {
        Some(Value::Array(importers)) => pnpm_list(&ws, &importers),
        Some(v) if v.get("type").and_then(Value::as_str) == Some("tree") => yarn_list(&ws, &v),
        Some(v) if v.get("dependencies").is_some() || v.get("name").is_some() => npm_ls(&ws, &v),
        _ if trimmed.starts_with('{') => yarn_info(&ws, trimmed)?,
        _ => {
            return Err(ProviderError::Invalid(
                "the package manager printed no dependency list".into(),
            ));
        }
    };
    Ok(graph)
}

/// The member edge's kind and place, when a member declares `name`.
fn member_declares<'a>(
    ws: &'a Workspace,
    member: Option<usize>,
    name: &str,
) -> Option<&'a Declared> {
    ws.members
        .get(member?)?
        .deps
        .iter()
        .find(|d| d.key == name || d.package == name)
}

fn add_edge(
    b: &mut GraphBuilder,
    ws: &Workspace,
    member: Option<usize>,
    from: usize,
    to: usize,
    name: &str,
    kind: DependencyKind,
) {
    match member_declares(ws, member, name) {
        Some(d) => {
            b.locate(to, d.location.clone());
            b.edge(
                from,
                to,
                d.kind,
                Some(&d.requested),
                Some(d.location.clone()),
            );
        }
        None => b.edge(from, to, kind, None, None),
    }
}

/// `npm ls --all --json`: a tree from the root; repeated subtrees are the
/// same packages, added once.
fn npm_ls(ws: &Workspace, root: &Value) -> DependencyGraph {
    let (mut b, members) = builder(ws, Facts::Resolved);
    let root_member = ws.member_at("");
    let root_index = root_member.and_then(|m| members[m]).or_else(|| {
        let name = root.get("name").and_then(Value::as_str).unwrap_or("(root)");
        let version = root.get("version").and_then(Value::as_str);
        b.package(&package_id(name, version), name, version, Origin::Member)
    });
    for problem in root
        .get("problems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(8)
    {
        if let Some(p) = problem.as_str() {
            b.note(format!("npm: {p}"));
        }
    }
    let Some(root_index) = root_index else {
        return b.finish();
    };
    // (node, graph index, member index)
    let mut stack: Vec<(&Value, usize, Option<usize>)> = vec![(root, root_index, root_member)];
    let mut expanded: std::collections::HashSet<usize> = std::collections::HashSet::new();
    while let Some((node, from, member)) = stack.pop() {
        if !expanded.insert(from) {
            continue;
        }
        for (name, child) in node
            .get("dependencies")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let version = child.get("version").and_then(Value::as_str);
            if child.get("missing").and_then(Value::as_bool) == Some(true) || version.is_none() {
                let optional = member_declares(ws, member, name).is_some_and(|d| {
                    matches!(d.kind, DependencyKind::Peer | DependencyKind::Optional)
                });
                if !optional {
                    b.missing(
                        from,
                        name,
                        child.get("required").and_then(Value::as_str),
                        DependencyKind::Normal,
                        "not installed",
                        member_declares(ws, member, name).map(|d| d.location.clone()),
                    );
                }
                continue;
            }
            let resolved = child.get("resolved").and_then(Value::as_str);
            let link =
                resolved.is_some_and(|r| r.starts_with("file:")) && ws.member_named(name).is_some();
            let child_member = link.then(|| ws.member_named(name)).flatten();
            let to = match child_member {
                Some(m) => members[m],
                None => b.package(
                    &package_id(name, version),
                    name,
                    version,
                    npm_origin(resolved, false),
                ),
            };
            let Some(to) = to else { continue };
            add_edge(&mut b, ws, member, from, to, name, DependencyKind::Normal);
            stack.push((child, to, child_member));
        }
    }
    b.finish()
}

/// `pnpm list --recursive --depth Infinity --json`: one entry per member.
fn pnpm_list(ws: &Workspace, importers: &[Value]) -> DependencyGraph {
    let (mut b, members) = builder(ws, Facts::Resolved);
    for importer in importers {
        let name = importer
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("(root)");
        let member = ws.member_named(name);
        let Some(from) = member.and_then(|m| members[m]).or_else(|| {
            let version = importer.get("version").and_then(Value::as_str);
            b.package(&package_id(name, version), name, version, Origin::Member)
        }) else {
            continue;
        };
        let mut stack: Vec<(&Value, usize, Option<usize>)> = vec![(importer, from, member)];
        let mut expanded = std::collections::HashSet::new();
        while let Some((node, from, member)) = stack.pop() {
            if !expanded.insert(from) {
                continue;
            }
            for (section, kind) in KINDS {
                for (dep, child) in node
                    .get(*section)
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    let name = child.get("from").and_then(Value::as_str).unwrap_or(dep);
                    let version = child.get("version").and_then(Value::as_str).unwrap_or("");
                    let (to, child_member) = if version.starts_with("link:") {
                        let m = ws.member_named(name);
                        (m.and_then(|m| members[m]), m)
                    } else {
                        let origin = match child.get("resolved").and_then(Value::as_str) {
                            Some(r) => npm_origin(Some(r), false),
                            None => Origin::Registry(Some("npm".into())),
                        };
                        let i = b.package(
                            &package_id(name, Some(version)),
                            name,
                            Some(version),
                            origin,
                        );
                        if let Some(i) = i {
                            let text =
                                |k: &str| child.get(k).and_then(Value::as_str).map(str::to_owned);
                            b.info(
                                i,
                                PackageInfo {
                                    description: text("description"),
                                    license: text("license"),
                                    homepage: text("homepage"),
                                    repository: text("repository"),
                                    files: text("path"),
                                    ..PackageInfo::default()
                                },
                            );
                        }
                        (i, None)
                    };
                    let Some(to) = to else { continue };
                    add_edge(&mut b, ws, member, from, to, dep, *kind);
                    if child_member.is_none() {
                        stack.push((child, to, None));
                    }
                }
            }
        }
    }
    b.finish()
}

/// `name@version` of a Yarn tree or info entry; the name may be scoped and
/// the version may carry a protocol (`npm:1.0.0`, `workspace:.`).
fn split_locator(locator: &str) -> (&str, &str) {
    let name = descriptor_name(locator);
    let rest = locator.get(name.len() + 1..).unwrap_or("");
    (name, rest.strip_prefix("npm:").unwrap_or(rest))
}

/// Yarn 1 `yarn list --json`: the install tree. Top-level entries are
/// installed at the root; a node's plain children are installed inside
/// it; its `shadow` children (`name@range`) are what it depends on, found
/// the way Node finds them: inside it, then in each enclosing package,
/// then at the top level.
fn yarn_list(ws: &Workspace, tree: &Value) -> DependencyGraph {
    let (mut b, members) = builder(ws, Facts::Resolved);
    let empty = Vec::new();
    let trees = tree
        .get("data")
        .and_then(|d| d.get("trees"))
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let add = |b: &mut GraphBuilder, locator: &str| -> (Option<usize>, Option<usize>) {
        let (name, version) = split_locator(locator);
        match ws.member_named(name) {
            Some(m) if ws.members[m].version.as_deref() == Some(version) => (members[m], Some(m)),
            _ => (
                b.package(
                    &package_id(name, Some(version)),
                    name,
                    Some(version),
                    Origin::Registry(Some("npm".into())),
                ),
                None,
            ),
        }
    };
    let installed = |nodes: &[Value], name: &str| -> Option<String> {
        nodes
            .iter()
            .filter(|n| n.get("shadow").and_then(Value::as_bool) != Some(true))
            .filter_map(|n| n.get("name").and_then(Value::as_str))
            .find(|l| split_locator(l).0 == name)
            .map(str::to_owned)
    };
    // The workspace's own dependencies: installed inside the member's own
    // entry (a member other than the root is listed like a package), else
    // at the top level.
    for (m, member) in ws.members.iter().enumerate() {
        let Some(from) = members[m] else { continue };
        let own = format!(
            "{}@{}",
            member.name,
            member.version.as_deref().unwrap_or("")
        );
        let own: &[Value] = trees
            .iter()
            .find(|t| t.get("name").and_then(Value::as_str) == Some(own.as_str()))
            .and_then(|t| t.get("children"))
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        for d in &member.deps {
            let to = match ws.member_named(&d.package) {
                Some(j) => members[j],
                None => installed(own, &d.key)
                    .or_else(|| installed(trees, &d.key))
                    .and_then(|l| add(&mut b, &l).0),
            };
            match to {
                Some(to) if to != from => add_edge(&mut b, ws, Some(m), from, to, &d.key, d.kind),
                Some(_) => {}
                None if matches!(d.kind, DependencyKind::Peer | DependencyKind::Optional) => {}
                None => b.missing(
                    from,
                    &d.package,
                    Some(&d.requested),
                    d.kind,
                    "not installed",
                    Some(d.location.clone()),
                ),
            }
        }
    }
    // (node, the children of each enclosing package, innermost last)
    let mut stack: Vec<(&Value, Vec<&[Value]>)> = trees.iter().map(|t| (t, Vec::new())).collect();
    while let Some((node, enclosing)) = stack.pop() {
        let Some(locator) = node.get("name").and_then(Value::as_str) else {
            continue;
        };
        let (Some(from), member) = add(&mut b, locator) else {
            continue;
        };
        let children: &[Value] = node
            .get("children")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        // Members' own dependencies were added above.
        if member.is_none() {
            for child in children {
                if child.get("shadow").and_then(Value::as_bool) != Some(true) {
                    continue;
                }
                let Some(c) = child.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let (name, range) = split_locator(c);
                let found = std::iter::once(children)
                    .chain(enclosing.iter().rev().copied())
                    .chain(std::iter::once(trees.as_slice()))
                    .find_map(|nodes| installed(nodes, name));
                match found.and_then(|l| add(&mut b, &l).0) {
                    Some(to) => b.edge(from, to, DependencyKind::Normal, Some(range), None),
                    None => b.missing(
                        from,
                        name,
                        Some(range),
                        DependencyKind::Normal,
                        "not installed",
                        None,
                    ),
                }
            }
        }
        let mut inner = enclosing.clone();
        inner.push(children);
        for child in children {
            if child.get("shadow").and_then(Value::as_bool) != Some(true) {
                stack.push((child, inner.clone()));
            }
        }
    }
    b.finish()
}

/// Yarn 2+ `yarn info --all --recursive --json`: one JSON object a line.
fn yarn_info(ws: &Workspace, text: &str) -> Result<DependencyGraph, ProviderError> {
    let (mut b, members) = builder(ws, Facts::Resolved);
    let mut at: HashMap<String, usize> = HashMap::new();
    let lines: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|e| ProviderError::Invalid(format!("yarn info printed no JSON lines: {e}")))?;
    for line in &lines {
        let Some(locator) = line.get("value").and_then(Value::as_str) else {
            continue;
        };
        let (name, version) = split_locator(locator);
        let i = if version.starts_with("workspace:") {
            ws.member_named(name).and_then(|m| members[m])
        } else {
            let v = line
                .get("children")
                .and_then(|c| c.get("Version"))
                .and_then(Value::as_str)
                .unwrap_or(version);
            b.package(
                &package_id(name, Some(v)),
                name,
                Some(v),
                Origin::Registry(Some("npm".into())),
            )
        };
        if let Some(i) = i {
            at.insert(locator.to_owned(), i);
        }
    }
    for line in &lines {
        let Some(locator) = line.get("value").and_then(Value::as_str) else {
            continue;
        };
        let Some(&from) = at.get(locator) else {
            continue;
        };
        let (name, _) = split_locator(locator);
        let member = ws.member_named(name).filter(|m| members[*m] == Some(from));
        let deps = line
            .get("children")
            .and_then(|c| c.get("Dependencies"))
            .and_then(Value::as_array);
        for dep in deps.into_iter().flatten() {
            let Some(to_locator) = dep.get("locator").and_then(Value::as_str) else {
                continue;
            };
            let Some(&to) = at.get(to_locator) else {
                continue;
            };
            let descriptor = dep
                .get("descriptor")
                .and_then(Value::as_str)
                .unwrap_or(to_locator);
            add_edge(
                &mut b,
                ws,
                member,
                from,
                to,
                descriptor_name(descriptor),
                DependencyKind::Normal,
            );
        }
    }
    Ok(b.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_name_their_package_and_origin() {
        assert_eq!(
            spec_origin("a", "^1.0.0"),
            ("a".into(), Origin::Registry(Some("npm".into())))
        );
        assert_eq!(spec_origin("x", "npm:@s/y@2").0, "@s/y");
        assert_eq!(spec_origin("x", "npm:y@2").0, "y");
        assert_eq!(spec_origin("w", "workspace:*").1, Origin::Member);
        assert_eq!(spec_origin("f", "file:../f").1, Origin::Path("../f".into()));
        assert!(matches!(spec_origin("g", "github:a/b").1, Origin::Git(_)));
        assert!(matches!(spec_origin("g", "a/b#main").1, Origin::Git(_)));
    }

    #[test]
    fn pnpm_keys_and_yarn_descriptors_split() {
        assert_eq!(pnpm_key("/@s/a@1.0.0"), Some(("@s/a", "1.0.0")));
        assert_eq!(pnpm_key("a@1.0.0(react@18.0.0)"), Some(("a", "1.0.0")));
        assert_eq!(descriptor_name("@s/a@npm:^1"), "@s/a");
        assert_eq!(split_locator("@s/a@npm:1.2.3"), ("@s/a", "1.2.3"));
    }

    #[test]
    fn yaml_reads_as_json_without_expanding_aliases() {
        let v = yaml_value("a: &x\n  b: [1, 2]\nc: *x\n'd e': \"f\"\n").unwrap();
        assert_eq!(v["a"]["b"][1], "2");
        assert_eq!(v["c"], Value::Null);
        assert_eq!(v["d e"], "f");
        assert!(yaml_value("a: [").is_err());
    }
}
