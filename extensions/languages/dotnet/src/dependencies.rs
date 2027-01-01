//! NuGet dependencies (Phase 3 028): the graph the project files declare
//! (`PackageReference`, `ProjectReference`, central versions from
//! `Directory.Packages.props`), the graph each project's
//! `packages.lock.json` pins, and, when the person asks, what
//! `dotnet list package --include-transitive --format json` reports from
//! the last restore.
//!
//! Reading is pure: the host passes the files' text. Listing reads the
//! restore's output; it never restores. NuGet ids compare without case.

use std::collections::{BTreeMap, HashMap, HashSet};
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

use crate::providers::{dotnet_env, parse_xml};

const LOCKFILE: &str = "packages.lock.json";
const CENTRAL: &str = "Directory.Packages.props";

#[derive(Debug)]
pub(crate) struct NuGetDependencies {
    id: ProviderId,
}

impl NuGetDependencies {
    pub(crate) fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.csharp/dependencies").expect("valid id"),
        }
    }
}

impl LanguageProvider for NuGetDependencies {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Dependencies]
    }
    fn dependency_files(
        &self,
        project: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<DependencyFile> {
        files(project, snapshot)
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
        let target = list_target(&project.root);
        let mut args = vec!["list".to_owned()];
        args.extend(target);
        // Since the .NET 10 SDK, `dotnet list package` restores first (running
        // MSBuild) unless told not to; listing must never restore.
        args.extend(
            [
                "package",
                "--include-transitive",
                "--no-restore",
                "--format",
                "json",
            ]
            .map(String::from),
        );
        Ok(ResolveCommand {
            invocation: Invocation {
                program: PathBuf::from("dotnet"),
                args,
                cwd: project.root.clone(),
                env: dotnet_env(),
            },
            output_file: None,
            requires: "the .NET SDK 10 or newer (--no-restore) and a restore of the projects (run the restore task first); listing never restores"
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
        _folder: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        crate::packages::plan(list_target(&project.root), request, files)
    }
    fn same_package(&self, a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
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

fn stem(rel: &str) -> &str {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// The project's `.csproj` files (its targets), each one's
/// `packages.lock.json`, and the `Directory.Packages.props` files above
/// them.
/// The solution (or the one project) of the folder, by file name:
/// `dotnet list` and `dotnet restore` refuse a folder holding several.
pub(crate) fn list_target(root: &Path) -> Option<String> {
    let mut entries: Vec<String> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    let lower = |s: &String| s.to_ascii_lowercase();
    entries
        .iter()
        .find(|e| lower(e).ends_with(".sln") || lower(e).ends_with(".slnx"))
        .or_else(|| entries.iter().find(|e| lower(e).ends_with(".csproj")))
        .cloned()
}

pub(crate) fn files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<DependencyFile> {
    let present: HashSet<&str> = snapshot.files().map(|e| e.path.as_str()).collect();
    let mut csprojs: Vec<String> = project
        .targets
        .iter()
        .filter_map(|t| t.package.clone())
        .filter(|p| p.to_ascii_lowercase().ends_with(".csproj") && present.contains(p.as_str()))
        .collect();
    if csprojs.is_empty() {
        csprojs = snapshot
            .files()
            .filter(|e| e.path.to_ascii_lowercase().ends_with(".csproj"))
            .map(|e| e.path.clone())
            .collect();
    }
    csprojs.sort();
    csprojs.dedup();
    csprojs.truncate(ide_language_api::dependencies::MAX_DEPENDENCY_FILES / 2 - 1);
    let mut out = Vec::new();
    let mut central = std::collections::BTreeSet::new();
    for p in &csprojs {
        out.push(DependencyFile {
            path: p.clone(),
            role: FileRole::Manifest,
        });
        let mut dir = folder_of(p);
        loop {
            let props = if dir.is_empty() {
                CENTRAL.to_owned()
            } else {
                format!("{dir}/{CENTRAL}")
            };
            if present.contains(props.as_str()) {
                central.insert(props);
                break;
            }
            if dir.is_empty() {
                break;
            }
            dir = folder_of(dir);
        }
    }
    out.extend(central.into_iter().map(|path| DependencyFile {
        path,
        role: FileRole::Manifest,
    }));
    for p in &csprojs {
        let dir = folder_of(p);
        let lock = if dir.is_empty() {
            LOCKFILE.to_owned()
        } else {
            format!("{dir}/{LOCKFILE}")
        };
        if present.contains(lock.as_str()) {
            out.push(DependencyFile {
                path: lock,
                role: FileRole::Lockfile,
            });
        }
    }
    out
}

// ---- project files ------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Declared {
    id: String,
    requested: Option<String>,
    kind: DependencyKind,
    location: Location,
}

#[derive(Debug)]
struct Member {
    name: String,
    version: Option<String>,
    path: String,
    packages: Vec<Declared>,
    /// Referenced project files, relative to the project root.
    projects: Vec<(String, Location)>,
}

fn join_relative(dir: &str, rel: &str) -> Option<String> {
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

/// `PackageVersion` items of a central package file: id (lower case) ->
/// version.
fn central_versions(text: &str) -> HashMap<String, String> {
    let Ok(doc) = parse_xml(text) else {
        return HashMap::new();
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("PackageVersion"))
        .filter_map(|n| {
            Some((
                n.attribute("Include")?.to_ascii_lowercase(),
                n.attribute("Version")?.to_owned(),
            ))
        })
        .collect()
}

fn member(path: &str, text: &str, central: &HashMap<String, String>) -> Result<Member, String> {
    let doc = parse_xml(text).map_err(|e| format!("{path} is not valid XML: {e}"))?;
    let property = |name: &str| {
        doc.descendants()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_owned())
    };
    let mut m = Member {
        name: property("AssemblyName").unwrap_or_else(|| stem(path).to_owned()),
        version: property("Version"),
        path: path.to_owned(),
        packages: Vec::new(),
        projects: Vec::new(),
    };
    for node in doc.descendants() {
        let location = Location::bytes(path, node.range());
        if node.has_tag_name("PackageReference") {
            let Some(id) = node
                .attribute("Include")
                .or_else(|| node.attribute("Update"))
            else {
                continue;
            };
            let child = |name: &str| {
                node.children()
                    .find(|c| c.has_tag_name(name))
                    .and_then(|c| c.text())
                    .map(|t| t.trim().to_owned())
            };
            let attr = |name: &str| {
                node.attribute(name)
                    .map(str::to_owned)
                    .or_else(|| child(name))
            };
            let requested = attr("VersionOverride")
                .or_else(|| attr("Version"))
                .or_else(|| central.get(&id.to_ascii_lowercase()).cloned());
            let private = attr("PrivateAssets").is_some_and(|p| p.eq_ignore_ascii_case("all"));
            m.packages.push(Declared {
                id: id.to_owned(),
                requested,
                kind: if private {
                    DependencyKind::Build
                } else {
                    DependencyKind::Normal
                },
                location,
            });
        } else if node.has_tag_name("ProjectReference")
            && let Some(include) = node.attribute("Include")
            && let Some(target) = join_relative(folder_of(path), include)
        {
            m.projects.push((target, location));
        }
    }
    Ok(m)
}

struct Solution {
    members: Vec<Member>,
    notes: Vec<String>,
}

impl Solution {
    fn member_at(&self, path: &str) -> Option<usize> {
        self.members.iter().position(|m| m.path == path)
    }

    fn member_named(&self, name: &str) -> Option<usize> {
        self.members
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(name))
    }
}

fn solution(files: &[DependencySource<'_>]) -> Result<Solution, ProviderError> {
    let centrals: Vec<(&str, HashMap<String, String>)> = files
        .iter()
        .filter(|f| f.path.ends_with(CENTRAL))
        .map(|f| (folder_of(f.path), central_versions(f.text)))
        .collect();
    let mut members = Vec::new();
    let mut notes = Vec::new();
    let empty = HashMap::new();
    for f in files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().ends_with(".csproj"))
    {
        // The nearest central package file above the project.
        let central = centrals
            .iter()
            .filter(|(dir, _)| dir.is_empty() || f.path.starts_with(&format!("{dir}/")))
            .max_by_key(|(dir, _)| dir.len())
            .map_or(&empty, |(_, c)| c);
        match member(f.path, f.text, central) {
            Ok(m) => members.push(m),
            Err(why) => notes.push(why),
        }
    }
    if members.is_empty() {
        return Err(ProviderError::Invalid(
            notes
                .pop()
                .unwrap_or_else(|| "the project has no project files".into()),
        ));
    }
    Ok(Solution { members, notes })
}

fn builder(s: &Solution, facts: Facts) -> (GraphBuilder, Vec<Option<usize>>) {
    let mut b = GraphBuilder::new(facts);
    for n in &s.notes {
        b.note(n.clone());
    }
    let index = s
        .members
        .iter()
        .map(|m| {
            let id = match &m.version {
                Some(v) => format!("{}@{v}", m.name),
                None => m.name.clone(),
            };
            let i = b.package(&id, &m.name, m.version.as_deref(), Origin::Member)?;
            b.locate(i, Location::bytes(&m.path, 0..0));
            Some(i)
        })
        .collect();
    (b, index)
}

fn project_edges(b: &mut GraphBuilder, s: &Solution, index: &[Option<usize>]) {
    for (m, member) in s.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for (target, location) in &member.projects {
            match s.member_at(target).and_then(|j| index[j]) {
                Some(to) => b.edge(
                    from,
                    to,
                    DependencyKind::Normal,
                    None,
                    Some(location.clone()),
                ),
                None => b.missing(
                    from,
                    stem(target),
                    None,
                    DependencyKind::Normal,
                    "the referenced project is not part of this project",
                    Some(location.clone()),
                ),
            }
        }
    }
}

// ---- static graphs ------------------------------------------------------------------

/// The locked graph when every project that references packages has a
/// lockfile; else the declared graph, saying which lack one.
pub(crate) fn read(files: &[DependencySource<'_>]) -> Result<DependencyGraph, ProviderError> {
    let s = solution(files)?;
    let locks: HashMap<&str, &DependencySource<'_>> = files
        .iter()
        .filter(|f| f.role == FileRole::Lockfile)
        .map(|f| (folder_of(f.path), f))
        .collect();
    let unlocked: Vec<&str> = s
        .members
        .iter()
        .filter(|m| !m.packages.is_empty() && !locks.contains_key(folder_of(&m.path)))
        .map(|m| m.name.as_str())
        .collect();
    if locks.is_empty() || !unlocked.is_empty() {
        let mut graph = declared_graph(&s);
        if !locks.is_empty() {
            graph.notes.push(format!(
                "{} has no packages.lock.json: showing what the project files declare",
                unlocked.join(", ")
            ));
        }
        return Ok(graph);
    }
    match locked(&s, &locks) {
        Ok(graph) => Ok(graph),
        Err(why) => {
            let mut graph = declared_graph(&s);
            graph
                .notes
                .push(format!("{why}: showing what the project files declare"));
            Ok(graph)
        }
    }
}

fn nuget() -> Origin {
    Origin::Registry(Some("NuGet".into()))
}

fn declared_graph(s: &Solution) -> DependencyGraph {
    let (mut b, index) = builder(s, Facts::Declared);
    project_edges(&mut b, s, &index);
    for (m, member) in s.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        for d in &member.packages {
            if let Some(to) = b.package(&d.id.to_ascii_lowercase(), &d.id, None, nuget()) {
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

/// Each project's lockfile, every target framework: `Direct` and
/// `Transitive` packages with their `dependencies`, `Project` entries for
/// referenced projects.
fn locked(
    s: &Solution,
    locks: &HashMap<&str, &DependencySource<'_>>,
) -> Result<DependencyGraph, String> {
    let (mut b, index) = builder(s, Facts::Locked);
    project_edges(&mut b, s, &index);
    for (m, member) in s.members.iter().enumerate() {
        let Some(from) = index[m] else { continue };
        let Some(lock) = locks.get(folder_of(&member.path)) else {
            continue;
        };
        let json: Value = serde_json::from_str(lock.text)
            .map_err(|e| format!("{} is not valid JSON ({e})", lock.path))?;
        let frameworks = json
            .get("dependencies")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{} has no dependencies", lock.path))?;
        let mut found: HashSet<String> = HashSet::new();
        for (_, packages) in frameworks {
            let Some(packages) = packages.as_object() else {
                continue;
            };
            // id (lower case) -> (written id, resolved version)
            let versions: BTreeMap<String, (&str, Option<&str>)> = packages
                .iter()
                .map(|(id, p)| {
                    (
                        id.to_ascii_lowercase(),
                        (id.as_str(), p.get("resolved").and_then(Value::as_str)),
                    )
                })
                .collect();
            let node = |b: &mut GraphBuilder, id: &str| -> Option<usize> {
                let (written, version) = *versions.get(&id.to_ascii_lowercase())?;
                if packages
                    .get(written)
                    .and_then(|p| p.get("type"))
                    .and_then(Value::as_str)
                    == Some("Project")
                {
                    return s.member_named(written).and_then(|j| index[j]);
                }
                b.package(
                    &format!("{written}@{}", version.unwrap_or("?")),
                    written,
                    version,
                    nuget(),
                )
            };
            for (id, p) in packages {
                let Some(at) = node(&mut b, id) else { continue };
                let kind = p.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "Direct" {
                    found.insert(id.to_ascii_lowercase());
                    let d = member
                        .packages
                        .iter()
                        .find(|d| d.id.eq_ignore_ascii_case(id));
                    match d {
                        Some(d) => {
                            b.locate(at, d.location.clone());
                            b.edge(
                                from,
                                at,
                                d.kind,
                                p.get("requested").and_then(Value::as_str),
                                Some(d.location.clone()),
                            );
                        }
                        None => b.edge(
                            from,
                            at,
                            DependencyKind::Normal,
                            p.get("requested").and_then(Value::as_str),
                            None,
                        ),
                    }
                }
                // Referenced projects' own edges come from their files.
                if kind == "Project" {
                    continue;
                }
                for (dep, range) in p
                    .get("dependencies")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    match node(&mut b, dep) {
                        Some(to) => b.edge(at, to, DependencyKind::Normal, range.as_str(), None),
                        None => b.missing(
                            at,
                            dep,
                            range.as_str(),
                            DependencyKind::Normal,
                            "packages.lock.json does not list it",
                            None,
                        ),
                    }
                }
            }
        }
        for d in &member.packages {
            if !found.contains(&d.id.to_ascii_lowercase()) {
                b.missing(
                    from,
                    &d.id,
                    d.requested.as_deref(),
                    d.kind,
                    "declared but not in packages.lock.json: the next restore updates it",
                    Some(d.location.clone()),
                );
            }
        }
    }
    restored_folders(&mut b);
    Ok(b.finish())
}

// ---- resolved graph -----------------------------------------------------------------

/// `dotnet list package --include-transitive --format json`: per project
/// and framework, the top-level packages (edges) and the transitive ones
/// (edges whose path the tool does not say, [`Edge::indirect`]).
///
/// [`Edge::indirect`]: ide_language_api::dependencies::Edge::indirect
pub(crate) fn resolved(
    text: &str,
    files: &[DependencySource<'_>],
) -> Result<DependencyGraph, ProviderError> {
    let json: Value = serde_json::from_str(text)
        .map_err(|e| ProviderError::Invalid(format!("dotnet list printed no JSON: {e}")))?;
    let s = solution(files)?;
    let (mut b, index) = builder(&s, Facts::Resolved);
    project_edges(&mut b, &s, &index);
    for problem in json
        .get("problems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(8)
    {
        if let Some(text) = problem.get("text").and_then(Value::as_str) {
            b.note(format!("dotnet: {text}"));
        }
    }
    let projects = json
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Invalid("dotnet list printed no projects".into()))?;
    for project in projects {
        let Some(path) = project.get("path").and_then(Value::as_str) else {
            continue;
        };
        let path = path.replace('\\', "/");
        let Some(m) = s
            .members
            .iter()
            .position(|m| path.ends_with(&format!("/{}", m.path)) || path == m.path)
        else {
            continue;
        };
        let Some(from) = index[m] else { continue };
        for framework in project
            .get("frameworks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for (key, direct) in [("topLevelPackages", true), ("transitivePackages", false)] {
                for p in framework
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(id) = p.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let version = p.get("resolvedVersion").and_then(Value::as_str);
                    let Some(to) = b.package(
                        &format!("{id}@{}", version.unwrap_or("?")),
                        id,
                        version,
                        nuget(),
                    ) else {
                        continue;
                    };
                    if !direct {
                        b.indirect(from, to, DependencyKind::Normal);
                        continue;
                    }
                    let d = s.members[m]
                        .packages
                        .iter()
                        .find(|d| d.id.eq_ignore_ascii_case(id));
                    if let Some(d) = d {
                        b.locate(to, d.location.clone());
                    }
                    b.edge(
                        from,
                        to,
                        d.map_or(DependencyKind::Normal, |d| d.kind),
                        p.get("requestedVersion").and_then(Value::as_str),
                        d.map(|d| d.location.clone()),
                    );
                }
            }
        }
    }
    restored_folders(&mut b);
    Ok(b.finish())
}

/// Where a restore puts each NuGet package: `NUGET_PACKAGES`, else
/// `~/.nuget/packages`, then the lower-case id and version. The host
/// checks the folder exists (a `nuget.config` can move it).
fn restored_folders(b: &mut GraphBuilder) {
    let Some(root) = std::env::var_os("NUGET_PACKAGES")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".nuget").join("packages"))
        })
    else {
        return;
    };
    let folders: Vec<(usize, String)> = b
        .packages()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.origin == nuget())
        .filter_map(|(i, p)| {
            let folder = root
                .join(p.name.to_ascii_lowercase())
                .join(p.version.as_deref()?.to_ascii_lowercase());
            Some((i, folder.to_str()?.to_owned()))
        })
        .collect();
    for (i, files) in folders {
        b.info(
            i,
            PackageInfo {
                files: Some(files),
                ..PackageInfo::default()
            },
        );
    }
}
