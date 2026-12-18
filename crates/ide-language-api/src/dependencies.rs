//! Dependency discovery (Phase 3 028, proposed ADR 0085).
//!
//! A dependencies provider is a [`crate::provider::LanguageProvider`] with
//! the [`crate::provider::ProviderRole::Dependencies`] role. It describes;
//! the host reads files and runs tools. Two kinds of facts, never mixed
//! without saying so ([`Facts`]):
//!
//! 1. **Static** ([`crate::provider::LanguageProvider::read_dependencies`]):
//!    a pure function of the project's manifests and lockfiles, read by the
//!    host within fixed bounds. No process, no network, no trust needed.
//!    What a manifest requests is [`Facts::Declared`]; what a lockfile pins
//!    is [`Facts::Locked`].
//! 2. **Resolved** ([`crate::provider::LanguageProvider::resolve_dependencies`]
//!    and [`crate::provider::LanguageProvider::read_resolved`]): the
//!    ecosystem's own tool prints the graph it resolved (`cargo metadata`,
//!    `npm ls`, …). It runs workspace code and may use the network, so the
//!    host runs it only when the user asks, in a trusted folder.
//!
//! The provider never invents a version, an edge or a resolution: what it
//! cannot read stays unknown ([`Package::version`] `None`, an edge marked
//! [`Edge::indirect`], or a [`Missing`] entry with the reason).

use std::ops::Range;
use std::path::Path;

use crate::provider::Invocation;

/// Most manifest and lockfiles one project reads.
pub const MAX_DEPENDENCY_FILES: usize = 64;
/// Largest manifest or lockfile read (large `package-lock.json` files run
/// to tens of MiB).
pub const MAX_DEPENDENCY_FILE: usize = 32 * 1024 * 1024;
/// Most packages in one graph; more are dropped and the graph is marked
/// truncated.
pub const MAX_PACKAGES: usize = 50_000;
/// Most edges in one graph.
pub const MAX_EDGES: usize = 500_000;
/// Most missing entries kept.
pub const MAX_MISSING: usize = 10_000;
/// Longest package name, id, version, requirement or origin kept.
pub const MAX_TEXT: usize = 1_024;
/// Most bytes of a resolving tool's output read.
pub const MAX_RESOLVE_OUTPUT: usize = 64 * 1024 * 1024;

/// What a dependency file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileRole {
    /// Written by people: what the project asks for (`Cargo.toml`,
    /// `package.json`, `pom.xml`).
    Manifest,
    /// Written by a tool: what the last resolution pinned (`Cargo.lock`).
    Lockfile,
}

/// A file of the project the provider reads, relative to the project root
/// with `/` separators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyFile {
    pub path: String,
    pub role: FileRole,
}

/// A file the host read, for [`crate::provider::LanguageProvider::read_dependencies`].
#[derive(Debug, Clone, Copy)]
pub struct DependencySource<'a> {
    pub path: &'a str,
    pub role: FileRole,
    pub text: &'a str,
}

/// One step of a key path into a structured file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum KeySegment {
    Name(String),
    Index(usize),
}

/// Where in a file something is written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// A key path in a JSON, TOML or YAML file (`dependencies.serde`); the
    /// host finds its range with its own reader of the format.
    Key(Vec<KeySegment>),
    /// Byte range in the file (XML, line formats).
    Bytes(Range<usize>),
}

/// A place in one of the project's dependency files.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    /// Relative to the project root, as in [`DependencyFile::path`].
    pub file: String,
    pub place: Place,
}

impl Location {
    /// The value at `keys` (names; numbers are indexes) in `file`.
    pub fn key(file: &str, keys: &[&str]) -> Self {
        Location {
            file: file.to_owned(),
            place: Place::Key(
                keys.iter()
                    .map(|k| match k.parse::<usize>() {
                        Ok(i) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) => {
                            KeySegment::Index(i)
                        }
                        _ => KeySegment::Name((*k).to_owned()),
                    })
                    .collect(),
            ),
        }
    }

    pub fn bytes(file: &str, range: Range<usize>) -> Self {
        Location {
            file: file.to_owned(),
            place: Place::Bytes(range),
        }
    }
}

/// Where a package comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Origin {
    /// One of the project's own packages or modules.
    Member,
    /// A package registry; the URL or name when the file says it.
    Registry(Option<String>),
    /// A local folder, as written.
    Path(String),
    /// A Git repository, as written (URL and revision).
    Git(String),
    /// Not said.
    Unknown,
}

/// How one package depends on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DependencyKind {
    Normal,
    /// Development and test only.
    Dev,
    /// Build scripts and tools.
    Build,
    /// Optional, or an extra/feature.
    Optional,
    /// Supplied by the consumer (npm peer dependencies, Maven `provided`).
    Peer,
}

impl DependencyKind {
    pub fn label(self) -> &'static str {
        match self {
            DependencyKind::Normal => "normal",
            DependencyKind::Dev => "dev",
            DependencyKind::Build => "build",
            DependencyKind::Optional => "optional",
            DependencyKind::Peer => "peer",
        }
    }
}

/// One package in a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// Unique within the graph (the ecosystem's own id where it has one,
    /// such as `name version (source)`).
    pub id: String,
    pub name: String,
    /// The resolved or pinned version; `None` when no file or tool said.
    pub version: Option<String>,
    pub origin: Origin,
    /// Where the package itself is declared or pinned (a member's
    /// manifest, a lockfile entry).
    pub locations: Vec<Location>,
    /// What a file or the tool said about the package; empty when nothing
    /// did.
    pub info: PackageInfo,
}

/// What is known about a package besides its name and version, each part
/// only when a file or the tool states it (never looked up).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageInfo {
    /// One line.
    pub description: Option<String>,
    /// As stated (an SPDX expression or a name).
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub repository: Option<String>,
    pub documentation: Option<String>,
    /// Where the package's files are on this machine, as the tool or
    /// lockfile says: a folder or an archive, absolute or relative to the
    /// project root. The host checks it exists before using it.
    pub files: Option<String>,
}

impl PackageInfo {
    pub fn is_empty(&self) -> bool {
        *self == PackageInfo::default()
    }
}

/// `from` depends on `to` (indexes into [`DependencyGraph::packages`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// The requirement as written (`^1.2`, `>=2,<3`, `[1.0,2.0)`).
    pub requested: Option<String>,
    pub kind: DependencyKind,
    /// The path from `from` to `to` is not known: the tool reports `to`
    /// as a transitive dependency of `from` without saying through what.
    pub indirect: bool,
    /// Where the requirement is written.
    pub location: Option<Location>,
}

/// A dependency that could not be matched to a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub from: usize,
    pub name: String,
    pub requested: Option<String>,
    pub kind: DependencyKind,
    /// Why, in a sentence (not in the lockfile, not installed, …).
    pub reason: String,
    pub location: Option<Location>,
}

/// What a graph's facts come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facts {
    /// Manifests only: requirements, no resolved versions.
    Declared,
    /// Manifests and a lockfile: pinned versions, as the last resolution
    /// left them.
    Locked,
    /// The ecosystem tool's resolution, run on request.
    Resolved,
}

impl Facts {
    pub fn label(self) -> &'static str {
        match self {
            Facts::Declared => "declared",
            Facts::Locked => "locked",
            Facts::Resolved => "resolved",
        }
    }
}

/// A project's dependencies. Packages with [`Origin::Member`] are the
/// project's own; the graph's roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyGraph {
    pub facts: Facts,
    pub packages: Vec<Package>,
    pub edges: Vec<Edge>,
    pub missing: Vec<Missing>,
    /// What the provider wants the user to know (a lockfile it could not
    /// read, a workspace it did not follow), as sentences.
    pub notes: Vec<String>,
    /// A bound was reached: some packages or edges are not listed.
    pub truncated: bool,
}

impl DependencyGraph {
    pub fn new(facts: Facts) -> Self {
        DependencyGraph {
            facts,
            packages: Vec::new(),
            edges: Vec::new(),
            missing: Vec::new(),
            notes: Vec::new(),
            truncated: false,
        }
    }

    /// The index of the package with `id`.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.packages.iter().position(|p| p.id == id)
    }

    /// Check the bounds and that every edge names packages of the graph.
    pub fn check(&self) -> Result<(), String> {
        if self.packages.len() > MAX_PACKAGES
            || self.edges.len() > MAX_EDGES
            || self.missing.len() > MAX_MISSING
        {
            return Err("the dependency graph is larger than its bounds".into());
        }
        let n = self.packages.len();
        if let Some(e) = self.edges.iter().find(|e| e.from >= n || e.to >= n) {
            return Err(format!("an edge names package {} of {n}", e.from.max(e.to)));
        }
        if self.missing.iter().any(|m| m.from >= n) {
            return Err("a missing dependency names no package".into());
        }
        let long = |t: &str| t.len() > MAX_TEXT;
        if self
            .packages
            .iter()
            .any(|p| long(&p.id) || long(&p.name) || p.version.as_deref().is_some_and(long))
        {
            return Err("a package name, id or version is too long".into());
        }
        let mut ids = std::collections::HashSet::with_capacity(n);
        if let Some(p) = self.packages.iter().find(|p| !ids.insert(p.id.as_str())) {
            return Err(format!("the package id `{}` is used twice", p.id));
        }
        Ok(())
    }
}

/// Builds a graph within the bounds: packages by id (added once), edges
/// once each, text shortened to [`MAX_TEXT`].
#[derive(Debug)]
pub struct GraphBuilder {
    graph: DependencyGraph,
    index: std::collections::HashMap<String, usize>,
    edges: std::collections::HashSet<(usize, usize, DependencyKind)>,
}

impl GraphBuilder {
    pub fn new(facts: Facts) -> Self {
        GraphBuilder {
            graph: DependencyGraph::new(facts),
            index: std::collections::HashMap::new(),
            edges: std::collections::HashSet::new(),
        }
    }

    pub fn facts(&mut self, facts: Facts) {
        self.graph.facts = facts;
    }

    /// The package with `id`, added when new. `None` past [`MAX_PACKAGES`].
    pub fn package(
        &mut self,
        id: &str,
        name: &str,
        version: Option<&str>,
        origin: Origin,
    ) -> Option<usize> {
        let id = short(id);
        if let Some(&i) = self.index.get(&id) {
            let p = &mut self.graph.packages[i];
            if p.version.is_none() {
                p.version = version.map(short);
            }
            if p.origin == Origin::Unknown {
                p.origin = origin;
            }
            return Some(i);
        }
        if self.graph.packages.len() >= MAX_PACKAGES {
            self.graph.truncated = true;
            return None;
        }
        let i = self.graph.packages.len();
        self.graph.packages.push(Package {
            id: id.clone(),
            name: short(name),
            version: version.map(short),
            origin,
            locations: Vec::new(),
            info: PackageInfo::default(),
        });
        self.index.insert(id, i);
        Some(i)
    }

    /// What is known about package `i`: parts already set stay, the
    /// others are filled in, each bounded to [`MAX_TEXT`] bytes.
    pub fn info(&mut self, i: usize, info: PackageInfo) {
        let Some(p) = self.graph.packages.get_mut(i) else {
            return;
        };
        let fill = |have: &mut Option<String>, new: Option<String>| {
            if have.is_none() {
                *have = new
                    .filter(|t| !t.trim().is_empty())
                    .map(|t| short(t.trim()));
            }
        };
        fill(&mut p.info.description, info.description);
        fill(&mut p.info.license, info.license);
        fill(&mut p.info.homepage, info.homepage);
        fill(&mut p.info.repository, info.repository);
        fill(&mut p.info.documentation, info.documentation);
        fill(&mut p.info.files, info.files);
    }

    /// The index of the package with `id`, if added.
    pub fn get(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn packages(&self) -> &[Package] {
        &self.graph.packages
    }

    /// Where package `i` is written (kept once).
    pub fn locate(&mut self, i: usize, location: Location) {
        if let Some(p) = self.graph.packages.get_mut(i)
            && !p.locations.contains(&location)
            && p.locations.len() < 16
        {
            p.locations.push(location);
        }
    }

    /// `from` depends on `to`; an edge of the same kind is added once (the
    /// first requirement and location stay).
    pub fn edge(
        &mut self,
        from: usize,
        to: usize,
        kind: DependencyKind,
        requested: Option<&str>,
        location: Option<Location>,
    ) {
        self.edge_with(from, to, kind, requested, location, false);
    }

    /// An edge whose path is not known ([`Edge::indirect`]).
    pub fn indirect(&mut self, from: usize, to: usize, kind: DependencyKind) {
        self.edge_with(from, to, kind, None, None, true);
    }

    fn edge_with(
        &mut self,
        from: usize,
        to: usize,
        kind: DependencyKind,
        requested: Option<&str>,
        location: Option<Location>,
        indirect: bool,
    ) {
        if !self.edges.insert((from, to, kind)) {
            if let Some(e) = self
                .graph
                .edges
                .iter_mut()
                .find(|e| e.from == from && e.to == to && e.kind == kind)
            {
                if e.requested.is_none() {
                    e.requested = requested.map(short);
                }
                if e.location.is_none() {
                    e.location = location;
                }
            }
            return;
        }
        if self.graph.edges.len() >= MAX_EDGES {
            self.graph.truncated = true;
            return;
        }
        self.graph.edges.push(Edge {
            from,
            to,
            requested: requested.map(short),
            kind,
            indirect,
            location,
        });
    }

    pub fn missing(
        &mut self,
        from: usize,
        name: &str,
        requested: Option<&str>,
        kind: DependencyKind,
        reason: &str,
        location: Option<Location>,
    ) {
        if self.graph.missing.len() >= MAX_MISSING {
            self.graph.truncated = true;
            return;
        }
        self.graph.missing.push(Missing {
            from,
            name: short(name),
            requested: requested.map(short),
            kind,
            reason: reason.to_owned(),
            location,
        });
    }

    pub fn note(&mut self, note: impl Into<String>) {
        if self.graph.notes.len() < 32 {
            self.graph.notes.push(note.into());
        }
    }

    pub fn finish(self) -> DependencyGraph {
        self.graph
    }
}

fn short(text: &str) -> String {
    if text.len() <= MAX_TEXT {
        return text.to_owned();
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// How the host gets a resolved graph: run `invocation` (in a trusted
/// folder, supervised, with a time limit) and pass what it printed, or the
/// file it wrote, to [`crate::provider::LanguageProvider::read_resolved`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveCommand {
    pub invocation: Invocation,
    /// The tool writes its graph to this file in the host's folder instead
    /// of standard output.
    pub output_file: Option<String>,
    /// What resolving needs here, for the message when it fails.
    pub requires: String,
}

/// What the host passes to [`crate::provider::LanguageProvider::read_resolved`].
#[derive(Debug, Clone, Copy)]
pub struct ResolvedOutput<'a> {
    /// Standard output, or the output file's text.
    pub text: &'a str,
    /// The project's dependency files, for locations.
    pub files: &'a [DependencySource<'a>],
    /// The host's folder the tool ran with.
    pub folder: &'a Path,
}

/// The `name` part of a requirement string such as `requests>=2.0` or
/// `fmt/10.2.1` up to the first of `stops`, trimmed.
pub fn name_before<'a>(requirement: &'a str, stops: &[char]) -> &'a str {
    let end = requirement
        .find(|c| stops.contains(&c))
        .unwrap_or(requirement.len());
    requirement[..end].trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builder_adds_packages_and_edges_once_and_checks() {
        let mut b = GraphBuilder::new(Facts::Locked);
        let app = b
            .package("app", "app", Some("0.1.0"), Origin::Member)
            .unwrap();
        let serde = b
            .package("serde 1", "serde", None, Origin::Unknown)
            .unwrap();
        assert_eq!(
            b.package("serde 1", "serde", Some("1.0.1"), Origin::Registry(None)),
            Some(serde)
        );
        b.edge(app, serde, DependencyKind::Normal, None, None);
        b.edge(
            app,
            serde,
            DependencyKind::Normal,
            Some("1"),
            Some(Location::key("Cargo.toml", &["dependencies", "serde"])),
        );
        b.edge(app, serde, DependencyKind::Dev, Some("1"), None);
        let g = b.finish();
        assert_eq!(g.packages[serde].version.as_deref(), Some("1.0.1"));
        assert_eq!(g.packages[serde].origin, Origin::Registry(None));
        assert_eq!(g.edges.len(), 2);
        assert_eq!(g.edges[0].requested.as_deref(), Some("1"));
        assert!(g.edges[0].location.is_some());
        g.check().unwrap();

        let mut bad = g.clone();
        bad.edges[0].to = 9;
        assert!(bad.check().is_err());
        let mut twice = g;
        twice.packages[1].id = "app".into();
        assert!(twice.check().unwrap_err().contains("twice"));
    }

    #[test]
    fn keys_split_names_and_indexes() {
        let l = Location::key("pyproject.toml", &["project", "dependencies", "2"]);
        assert_eq!(
            l.place,
            Place::Key(vec![
                KeySegment::Name("project".into()),
                KeySegment::Name("dependencies".into()),
                KeySegment::Index(2)
            ])
        );
        assert_eq!(
            name_before("requests >=2.0", &['<', '>', '=', '!', '~', ' ', '[', ';']),
            "requests"
        );
        assert_eq!(name_before("fmt/10.2.1", &['/']), "fmt");
    }
}
