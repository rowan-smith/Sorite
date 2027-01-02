//! Architecture views and boundary rules (P4-031).
//!
//! The **graph** is a view of the project model (P4-007): one unit per
//! project and, inside a project, one per package its targets name (a
//! Cargo workspace member, say), with an edge where a unit references
//! another; packages from resolved dependency graphs (Phase 3 028) can
//! be added. Cycles are the strongly connected components with more than
//! one unit. It is built on demand from data already in memory, bounded
//! by [`MAX_UNITS`] and [`MAX_EDGES`].
//!
//! **Boundary rules** are data in a workspace folder's
//! `.sorite/architecture.toml` (schema `sorite-architecture`): named groups
//! of units, then rules saying which groups a group may not depend on
//! (`forbid`) or may only depend on (`allow`). They are evaluated over the
//! graph's edges on a worker when the rules or the model change; each
//! offending edge becomes a problem at the line of the declaring manifest
//! that names the other unit (the Problems dock, and the editor while that
//! manifest is open). Nothing is evaluated without a rules file, and
//! nothing runs: manifests are only read.
//!
//! Module-level (import) relations are not offered by any language
//! provider yet; the view says so rather than guessing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use globset::{Glob, GlobMatcher};
use ide_architecture::walk::{Neighbours, Way};
use serde::Deserialize;

use crate::Ide;
use crate::documents::Severity;
use crate::invalidations::Invalidation;

/// The rules file, relative to a workspace folder.
pub const RULES_FILE: &str = ".sorite/architecture.toml";
/// Largest rules file read.
pub const MAX_RULES_FILE: u64 = 64 * 1024;
/// Units in one graph; past it the graph is cut and says so.
pub const MAX_UNITS: usize = 5_000;
/// Edges in one graph.
pub const MAX_EDGES: usize = 50_000;
/// Violations kept.
pub const MAX_VIOLATIONS: usize = 2_000;
/// Groups and rules in one file.
pub const MAX_GROUPS: usize = 200;
pub const MAX_RULES: usize = 500;
/// Largest manifest read to place a violation.
const MAX_MANIFEST: u64 = 1024 * 1024;

/// What a unit stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnitKind {
    /// A project of the model.
    Project,
    /// A package a project's targets name (a Cargo workspace member).
    Member,
    /// An external package from a resolved dependency graph.
    Package,
}

impl UnitKind {
    pub fn label(self) -> &'static str {
        match self {
            UnitKind::Project => "project",
            UnitKind::Member => "member",
            UnitKind::Package => "package",
        }
    }
}

/// A node of the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// The name rules and the view use: a member's package name, a
    /// project's folder or project-file name, a package's id.
    pub name: String,
    pub kind: UnitKind,
    /// The model project it belongs to.
    pub project: Option<String>,
    pub root: Option<PathBuf>,
    /// The group the rules put it in.
    pub group: Option<String>,
}

impl Unit {
    /// The file that declares its references. Looks for it on disk, so a
    /// graph is built without one of these for each unit.
    pub fn manifest(&self) -> Option<PathBuf> {
        let root = self.root.as_deref()?;
        match (self.kind, &self.project) {
            (UnitKind::Project, Some(id)) => manifest_of(id, root),
            _ => manifest_in(root),
        }
    }
}

/// The graph of units.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArchGraph {
    /// The project model generation it was built from.
    pub generation: u64,
    pub units: Vec<Unit>,
    /// `(from, to)`: `from` references `to`.
    pub edges: Vec<(usize, usize)>,
    /// Units of each reference cycle (two or more units).
    pub cycles: Vec<Vec<usize>>,
    /// Projects whose packages were not read (no resolved graph).
    pub packages_unread: usize,
    pub truncated: bool,
}

impl ArchGraph {
    /// Whether the edge is part of a cycle.
    pub fn in_cycle(&self, from: usize, to: usize) -> bool {
        self.cycles
            .iter()
            .any(|c| c.contains(&from) && c.contains(&to))
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.units.iter().position(|u| u.name == name)
    }
}

/// One rule of the file, as read.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    from: String,
    #[serde(default)]
    forbid: Vec<String>,
    #[serde(default)]
    allow: Option<Vec<String>>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    severity: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRules {
    /// The severity of each reference cycle; without it they are allowed.
    #[serde(default)]
    cycles: Option<String>,
    #[serde(default)]
    groups: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    rules: Vec<RawRule>,
}

/// A rule, checked.
#[derive(Debug, Clone)]
pub struct Rule {
    pub from: String,
    pub forbid: Vec<String>,
    /// `Some`: only these groups (and the group itself) may be used.
    pub allow: Option<Vec<String>>,
    pub reason: Option<String>,
    pub severity: Severity,
    /// One-based line of the rule's `from` in the file.
    pub line: u32,
}

/// A folder's boundary rules.
#[derive(Debug, Clone)]
pub struct BoundaryRules {
    pub file: PathBuf,
    /// Group name and its unit patterns (`*` and `?` allowed).
    pub groups: Vec<(String, Vec<GlobMatcher>)>,
    pub rules: Vec<Rule>,
    /// How severe a reference cycle is, when none is allowed.
    pub cycles: Option<Severity>,
}

fn severity_of(name: &str) -> Result<Severity, String> {
    match name {
        "warning" => Ok(Severity::Warning),
        "error" => Ok(Severity::Error),
        "info" => Ok(Severity::Information),
        other => Err(format!(
            "{RULES_FILE}: severity {other} is not error, warning or info"
        )),
    }
}

impl BoundaryRules {
    /// Read `root`'s rules file: `Ok(None)` when there is none.
    pub fn load(root: &Path) -> Result<Option<Self>, String> {
        let file = root.join(RULES_FILE);
        let meta = match std::fs::metadata(&file) {
            Ok(m) => m,
            Err(_) => return Ok(None),
        };
        if meta.len() > MAX_RULES_FILE {
            return Err(format!("{RULES_FILE} is over 64 KiB"));
        }
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{RULES_FILE}: {e}"))?;
        Self::parse(&file, &text).map(Some)
    }

    pub fn parse(file: &Path, text: &str) -> Result<Self, String> {
        let raw: RawRules = toml::from_str(text).map_err(|e| format!("{RULES_FILE}: {e}"))?;
        if raw.groups.len() > MAX_GROUPS || raw.rules.len() > MAX_RULES {
            return Err(format!(
                "{RULES_FILE}: at most {MAX_GROUPS} groups and {MAX_RULES} rules"
            ));
        }
        let mut groups = Vec::new();
        for (name, patterns) in raw.groups {
            let mut matchers = Vec::new();
            for p in patterns {
                let glob = Glob::new(&p)
                    .map_err(|e| format!("{RULES_FILE}: group {name}: pattern {p}: {e}"))?;
                matchers.push(glob.compile_matcher());
            }
            groups.push((name, matchers));
        }
        let known: BTreeSet<&str> = groups.iter().map(|(n, _)| n.as_str()).collect();
        // Lines of each `from = "…"`, in order, for the rules' positions.
        let mut from_lines = text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.trim_start().starts_with("from"))
            .map(|(i, _)| i as u32 + 1);
        let mut rules = Vec::new();
        for r in raw.rules {
            for g in std::iter::once(&r.from)
                .chain(&r.forbid)
                .chain(r.allow.iter().flatten())
            {
                if !known.contains(g.as_str()) {
                    return Err(format!("{RULES_FILE}: rule names unknown group {g}"));
                }
            }
            if r.forbid.is_empty() && r.allow.is_none() {
                return Err(format!(
                    "{RULES_FILE}: the rule for {} needs `forbid` or `allow`",
                    r.from
                ));
            }
            let severity = severity_of(r.severity.as_deref().unwrap_or("warning"))?;
            rules.push(Rule {
                line: from_lines.next().unwrap_or(1),
                from: r.from,
                forbid: r.forbid,
                allow: r.allow,
                reason: r.reason,
                severity,
            });
        }
        Ok(BoundaryRules {
            file: file.to_path_buf(),
            groups,
            rules,
            cycles: raw.cycles.as_deref().map(severity_of).transpose()?,
        })
    }

    /// The first group whose patterns match `unit`.
    pub fn group_of(&self, unit: &str) -> Option<&str> {
        self.groups
            .iter()
            .find(|(_, m)| m.iter().any(|g| g.is_match(unit)))
            .map(|(n, _)| n.as_str())
    }
}

/// An edge a rule forbids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub from: String,
    pub to: String,
    /// Both are empty for a reference cycle.
    pub from_group: String,
    pub to_group: String,
    pub message: String,
    pub severity: Severity,
    /// The declaring manifest and the zero-based line naming `to` (0 when
    /// no line names it), else the rules file at the rule's line.
    pub path: PathBuf,
    pub line: u32,
}

impl Violation {
    /// What it is listed under: the two groups, or that it is a cycle.
    pub fn code(&self) -> String {
        match self.from_group.is_empty() {
            true => "cycle".into(),
            false => format!("{}->{}", self.from_group, self.to_group),
        }
    }
}

/// The source of violation problems.
pub const SOURCE: &str = "architecture";

/// The rules check of one evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoundaryReport {
    pub violations: Vec<Violation>,
    /// Rules files that could not be read, with why.
    pub invalid: Vec<(PathBuf, String)>,
    /// Edges checked.
    pub edges: usize,
    pub truncated: bool,
}

/// A finished check: the generation, the report, and the rules it read
/// (kept for the graph's groups, so no view reads the files again).
type Answer = (u64, BoundaryReport, Vec<BoundaryRules>);

/// The subsystem's state.
#[derive(Debug, Default)]
pub(crate) struct ArchitectureState {
    report: Arc<BoundaryReport>,
    /// The rules the last check read, on its worker.
    rules: Arc<Vec<BoundaryRules>>,
    /// The model generation the report describes; `None` never evaluated.
    evaluated: Option<u64>,
    /// The rules changed since the last evaluation.
    dirty: bool,
    job: Option<Receiver<Answer>>,
}

impl ArchitectureState {
    pub(crate) fn report(&self) -> &BoundaryReport {
        &self.report
    }
}

impl Ide {
    /// The graph of the project model, built now from memory (bounded):
    /// with external packages from resolved dependency graphs when
    /// `packages`. Groups come from the rules the last check read on its
    /// worker; nothing here reads a file (P4-034 checkpoint).
    pub fn architecture_graph(&self, packages: bool) -> ArchGraph {
        let rules = Arc::clone(&self.semantic.architecture.rules);
        let mut graph = self.unit_graph(packages);
        for unit in &mut graph.units {
            unit.group = rules
                .iter()
                .find_map(|r| r.group_of(&unit.name))
                .map(str::to_owned);
        }
        graph
    }

    fn unit_graph(&self, packages: bool) -> ArchGraph {
        use ide_languages::provider::TargetKind;
        let model = self.project_model();
        let mut graph = ArchGraph {
            generation: model.generation,
            ..ArchGraph::default()
        };
        // The unit standing for each project (its own, not a member's).
        let mut project_unit: Vec<usize> = Vec::new();
        let mut member_refs: Vec<(usize, String, Vec<String>)> = Vec::new();
        for (index, project) in model.projects.iter().enumerate() {
            if graph.units.len() >= MAX_UNITS {
                graph.truncated = true;
                break;
            }
            project_unit.push(graph.units.len());
            graph.units.push(Unit {
                name: project_name(project.id(), project.root()),
                kind: UnitKind::Project,
                project: Some(project.id().to_owned()),
                root: Some(project.root().to_path_buf()),
                group: None,
            });
            for target in project
                .descriptor
                .targets
                .iter()
                .filter(|t| t.kind == TargetKind::Package)
            {
                let root = project
                    .source_sets
                    .iter()
                    .find(|s| s.target.as_deref() == Some(target.name.as_str()))
                    .and_then(|s| s.path.parent())
                    .filter(|r| r.starts_with(project.root()) && *r != project.root())
                    .map(Path::to_path_buf);
                let Some(root) = root else { continue };
                if graph.units.len() >= MAX_UNITS {
                    graph.truncated = true;
                    break;
                }
                member_refs.push((
                    graph.units.len(),
                    target.name.clone(),
                    target.references.clone(),
                ));
                graph.units.push(Unit {
                    name: target.name.clone(),
                    kind: UnitKind::Member,
                    project: Some(project.id().to_owned()),
                    root: Some(root),
                    group: None,
                });
            }
            let _ = index;
        }
        // Edges between projects.
        let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
        for e in &model.edges {
            if let crate::project_model::EdgeKind::Reference(_) = e.kind
                && let (Some(&a), Some(&b)) = (project_unit.get(e.from), project_unit.get(e.to))
                && a != b
            {
                edges.insert((a, b));
            }
        }
        // Edges between members of one project.
        let by_name: HashMap<(&str, &str), usize> = member_refs
            .iter()
            .map(|(i, name, _)| {
                (
                    (
                        graph.units[*i].project.as_deref().unwrap_or_default(),
                        name.as_str(),
                    ),
                    *i,
                )
            })
            .collect();
        for (i, _, refs) in &member_refs {
            let project = graph.units[*i].project.as_deref().unwrap_or_default();
            for r in refs {
                if let Some(&j) = by_name.get(&(project, r.as_str()))
                    && j != *i
                {
                    edges.insert((*i, j));
                }
            }
        }
        if packages {
            let mut package_unit: HashMap<String, usize> = HashMap::new();
            for (index, project) in model.projects.iter().enumerate() {
                let Some(&from) = project_unit.get(index) else {
                    continue;
                };
                match self.dependency_graph(project.id()) {
                    Some(view) => {
                        for id in view.direct_package_ids() {
                            let to = match package_unit.get(&id) {
                                Some(&u) => u,
                                None => {
                                    if graph.units.len() >= MAX_UNITS {
                                        graph.truncated = true;
                                        continue;
                                    }
                                    graph.units.push(Unit {
                                        name: id.clone(),
                                        kind: UnitKind::Package,
                                        project: None,
                                        root: None,
                                        group: None,
                                    });
                                    package_unit.insert(id, graph.units.len() - 1);
                                    graph.units.len() - 1
                                }
                            };
                            edges.insert((from, to));
                        }
                    }
                    None => graph.packages_unread += 1,
                }
            }
        }
        if edges.len() > MAX_EDGES {
            graph.truncated = true;
        }
        graph.edges = edges.into_iter().take(MAX_EDGES).collect();
        graph.cycles = cycles(graph.units.len(), &graph.edges);
        graph
    }

    /// Whether the architecture views have something to show: more than
    /// one project or workspace member, or a boundary check result.
    /// Cheap; reads the model only.
    pub fn architecture_offered(&self) -> bool {
        use ide_languages::provider::TargetKind;
        let report = &self.semantic.architecture.report;
        if !report.violations.is_empty() || !report.invalid.is_empty() {
            return true;
        }
        let model = self.project_model();
        model.projects.len() > 1
            || model.projects.iter().any(|p| {
                p.descriptor
                    .targets
                    .iter()
                    .filter(|t| t.kind == TargetKind::Package)
                    .nth(1)
                    .is_some()
            })
    }

    /// The latest boundary check.
    pub fn boundary_report(&self) -> Arc<BoundaryReport> {
        Arc::clone(&self.semantic.architecture.report)
    }

    /// Check the rules again now (Check Architecture Boundaries).
    pub fn check_boundaries(&mut self) -> Result<(), String> {
        if self.roots().is_empty() {
            return Err("Open a folder first".into());
        }
        if !self
            .roots()
            .iter()
            .any(|r| r.root().join(RULES_FILE).is_file())
        {
            return Err(format!(
                "No boundary rules: add {RULES_FILE} to a workspace folder"
            ));
        }
        self.start_boundary_check();
        Ok(())
    }

    /// The watcher saw these paths change: a rules file changed.
    pub(crate) fn architecture_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let file = Path::new(RULES_FILE);
        if rescan || paths.iter().any(|p| p.ends_with(file)) {
            self.semantic.architecture.dirty = true;
        }
    }

    /// From [`Ide::poll`]: start a check when the rules or the model
    /// changed and a rules file exists; take a finished one.
    pub(crate) fn architecture_tick(&mut self) {
        if let Some(rx) = &self.semantic.architecture.job {
            match rx.try_recv() {
                Ok((generation, report, rules)) => {
                    self.semantic.architecture.job = None;
                    self.semantic.architecture.rules = Arc::new(rules);
                    self.semantic.architecture.evaluated = Some(generation);
                    let changed = *self.semantic.architecture.report != report;
                    self.semantic.architecture.report = Arc::new(report);
                    if changed {
                        self.boundaries_changed();
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.semantic.architecture.job = None,
            }
        }
        let generation = self.project_model().generation;
        let state = &self.semantic.architecture;
        let stale = state.dirty || state.evaluated.is_some_and(|g| g != generation);
        let first = state.evaluated.is_none();
        if !(stale || first) {
            return;
        }
        // A rules file is looked for once per model generation, and when
        // the watcher reports one.
        let any = self
            .roots()
            .iter()
            .any(|r| r.root().join(RULES_FILE).is_file());
        if !any {
            self.semantic.architecture.dirty = false;
            self.semantic.architecture.evaluated = Some(generation);
            self.semantic.architecture.rules = Arc::new(Vec::new());
            if !self.semantic.architecture.report.violations.is_empty()
                || !self.semantic.architecture.report.invalid.is_empty()
            {
                self.semantic.architecture.report = Arc::new(BoundaryReport::default());
                self.boundaries_changed();
            }
            return;
        }
        self.start_boundary_check();
    }

    fn start_boundary_check(&mut self) {
        let generation = self.project_model().generation;
        let graph = self.unit_graph(false);
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let spawned = std::thread::Builder::new()
            .name("architecture".into())
            .spawn(move || {
                let (report, rules) = evaluate(&graph, &roots);
                let _ = tx.send((generation, report, rules));
                waker();
            });
        self.semantic.architecture.dirty = false;
        match spawned {
            Ok(_) => self.semantic.architecture.job = Some(rx),
            Err(e) => log::warn!("architecture check not started: {e}"),
        }
    }

    fn boundaries_changed(&mut self) {
        self.mark(Invalidation::Diagnostics { doc: None });
        // Open manifests show their violations in the editor.
        let open: Vec<crate::documents::DocumentId> = self
            .documents
            .values()
            .filter(|d| d.structured.is_some())
            .map(|d| d.id)
            .collect();
        for id in open {
            self.post_structured(id);
        }
    }

    /// The violations placed in `path` (for the editor).
    pub(crate) fn boundary_violations_in(&self, path: &Path) -> Vec<Violation> {
        self.semantic
            .architecture
            .report
            .violations
            .iter()
            .filter(|v| v.path == path)
            .cloned()
            .collect()
    }

    /// Where `from` declares its reference to `to`: the manifest and the
    /// zero-based line naming it (reads the manifest).
    pub fn architecture_edge_place(
        &self,
        graph: &ArchGraph,
        from: usize,
        to: usize,
    ) -> Option<(PathBuf, u32)> {
        let manifest = graph.units.get(from)?.manifest()?;
        let name = &graph.units.get(to)?.name;
        Some((manifest.clone(), line_naming(&manifest, name).unwrap_or(0)))
    }
}

/// Check every root's rules over the graph's edges.
fn evaluate(graph: &ArchGraph, roots: &[PathBuf]) -> (BoundaryReport, Vec<BoundaryRules>) {
    let mut report = BoundaryReport {
        edges: graph.edges.len(),
        ..BoundaryReport::default()
    };
    let mut lines: HashMap<(PathBuf, String), Option<u32>> = HashMap::new();
    let mut read = Vec::new();
    let mut near: Option<Neighbours> = None;
    for root in roots {
        let rules = match BoundaryRules::load(root) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                report.invalid.push((root.join(RULES_FILE), e));
                continue;
            }
        };
        let in_root = |u: &Unit| u.root.as_ref().is_some_and(|r| r.starts_with(root));
        for &(a, b) in &graph.edges {
            let (from, to) = (&graph.units[a], &graph.units[b]);
            if !in_root(from) {
                continue;
            }
            let (Some(fg), Some(tg)) = (rules.group_of(&from.name), rules.group_of(&to.name))
            else {
                continue;
            };
            if fg == tg {
                continue;
            }
            for rule in rules.rules.iter().filter(|r| r.from == fg) {
                let forbidden = rule.forbid.iter().any(|g| g == tg)
                    || rule
                        .allow
                        .as_ref()
                        .is_some_and(|allowed| !allowed.iter().any(|g| g == tg));
                if !forbidden {
                    continue;
                }
                if report.violations.len() >= MAX_VIOLATIONS {
                    report.truncated = true;
                    break;
                }
                let why = rule
                    .reason
                    .as_deref()
                    .map(|r| format!(": {r}"))
                    .unwrap_or_default();
                let message = format!(
                    "{} ({fg}) depends on {} ({tg}), which the rules do not allow{why}",
                    from.name, to.name
                );
                let (path, line) = match &from.manifest() {
                    Some(m) => {
                        let line = *lines
                            .entry((m.clone(), to.name.clone()))
                            .or_insert_with(|| line_naming(m, &to.name));
                        (m.clone(), line.unwrap_or(0))
                    }
                    None => (rules.file.clone(), rule.line.saturating_sub(1)),
                };
                report.violations.push(Violation {
                    from: from.name.clone(),
                    to: to.name.clone(),
                    from_group: fg.to_owned(),
                    to_group: tg.to_owned(),
                    message,
                    severity: rule.severity,
                    path,
                    line,
                });
                break;
            }
        }
        if let Some(severity) = rules.cycles {
            for cycle in &graph.cycles {
                let Some(&a) = cycle.iter().find(|u| in_root(&graph.units[**u])) else {
                    continue;
                };
                let near = near.get_or_insert_with(|| {
                    Neighbours::of(graph.units.len(), graph.edges.iter().copied())
                });
                // The shortest way from it back to itself.
                let round = (near.of_node(a, Way::Uses).iter())
                    .filter_map(|b| near.paths(*b, a, 1).0.pop())
                    .min_by_key(Vec::len);
                let Some(round) = round else { continue };
                if report.violations.len() >= MAX_VIOLATIONS {
                    report.truncated = true;
                    break;
                }
                let (from, to) = (&graph.units[a], &graph.units[round[0]]);
                let names: Vec<&str> = std::iter::once(&a)
                    .chain(&round)
                    .map(|u| graph.units[*u].name.as_str())
                    .collect();
                let (path, line) = match from.manifest() {
                    Some(m) => {
                        let line = line_naming(&m, &to.name).unwrap_or(0);
                        (m, line)
                    }
                    None => (rules.file.clone(), 0),
                };
                report.violations.push(Violation {
                    from: from.name.clone(),
                    to: to.name.clone(),
                    from_group: String::new(),
                    to_group: String::new(),
                    message: format!("Reference cycle: {}", names.join(" uses ")),
                    severity,
                    path,
                    line,
                });
            }
        }
        read.push(rules);
    }
    (report, read)
}

/// The zero-based line of `manifest` naming `name` as a whole word (the
/// declaring reference, approximately: the first such line).
fn line_naming(manifest: &Path, name: &str) -> Option<u32> {
    let meta = std::fs::metadata(manifest).ok()?;
    if meta.len() > MAX_MANIFEST {
        return None;
    }
    let text = std::fs::read_to_string(manifest).ok()?;
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.';
    for (n, line) in text.lines().enumerate() {
        let mut from = 0;
        while let Some(at) = line[from..].find(name) {
            let start = from + at;
            let end = start + name.len();
            let before = line[..start].chars().next_back();
            let after = line[end..].chars().next();
            if !before.is_some_and(word) && !after.is_some_and(word) {
                return Some(n as u32);
            }
            from = end;
        }
    }
    None
}

/// A project's name for rules and the view: the project file's stem, or
/// its folder's name.
fn project_name(id: &str, root: &Path) -> String {
    let rel = id.split_once('#').map_or(".", |(_, r)| r);
    let path = Path::new(rel);
    let from_file = path
        .extension()
        .and_then(|_| path.file_stem())
        .and_then(|s| s.to_str());
    from_file
        .map(str::to_owned)
        .or_else(|| root.file_name().and_then(|n| n.to_str()).map(str::to_owned))
        .unwrap_or_else(|| id.to_owned())
}

/// A project's declaring file: the project file its id names, else a
/// known manifest in its folder.
fn manifest_of(id: &str, root: &Path) -> Option<PathBuf> {
    let rel = id.split_once('#').map_or(".", |(_, r)| r);
    let candidate = root.join(Path::new(rel).file_name().unwrap_or_default());
    if Path::new(rel).extension().is_some() && candidate.is_file() {
        return Some(candidate);
    }
    manifest_in(root)
}

const MANIFESTS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "pom.xml",
    "build.gradle.kts",
    "build.gradle",
    "CMakeLists.txt",
    "setup.cfg",
];

fn manifest_in(dir: &Path) -> Option<PathBuf> {
    MANIFESTS.iter().map(|m| dir.join(m)).find(|p| p.is_file())
}

/// The strongly connected components with two or more units (Tarjan,
/// iterative).
pub(crate) fn cycles(nodes: usize, edges: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut adjacent = vec![Vec::new(); nodes];
    for &(a, b) in edges {
        if a < nodes && b < nodes {
            adjacent[a].push(b);
        }
    }
    let mut index = vec![usize::MAX; nodes];
    let mut low = vec![0usize; nodes];
    let mut on_stack = vec![false; nodes];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut out = Vec::new();
    for start in 0..nodes {
        if index[start] != usize::MAX {
            continue;
        }
        // (node, next child position)
        let mut work = vec![(start, 0usize)];
        index[start] = next;
        low[start] = next;
        next += 1;
        stack.push(start);
        on_stack[start] = true;
        while let Some(&mut (v, ref mut child)) = work.last_mut() {
            if let Some(&w) = adjacent[v].get(*child) {
                *child += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                work.pop();
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut component = Vec::new();
                    while let Some(w) = stack.pop() {
                        on_stack[w] = false;
                        component.push(w);
                        if w == v {
                            break;
                        }
                    }
                    if component.len() > 1 {
                        component.sort_unstable();
                        out.push(component);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_are_components_of_two_or_more() {
        let c = cycles(5, &[(0, 1), (1, 2), (2, 0), (3, 4)]);
        assert_eq!(c, vec![vec![0, 1, 2]]);
        assert!(cycles(3, &[(0, 1), (1, 2)]).is_empty());
        // A large chain does not overflow the stack.
        let n = 100_000;
        let chain: Vec<(usize, usize)> = (0..n - 1).map(|i| (i, i + 1)).collect();
        assert!(cycles(n, &chain).is_empty());
    }

    #[test]
    fn rules_are_checked_when_read() {
        let file = Path::new("/w/.sorite/architecture.toml");
        let ok = BoundaryRules::parse(
            file,
            "[groups]\ndomain = [\"core\", \"model-*\"]\nweb = [\"app\"]\n\n[[rules]]\nfrom = \"domain\"\nforbid = [\"web\"]\nreason = \"no UI in the domain\"\n",
        )
        .unwrap();
        assert_eq!(ok.group_of("model-orders"), Some("domain"));
        assert_eq!(ok.group_of("app"), Some("web"));
        assert_eq!(ok.group_of("other"), None);
        assert_eq!(ok.rules[0].line, 6);
        let unknown = BoundaryRules::parse(
            file,
            "[groups]\na = [\"x\"]\n[[rules]]\nfrom = \"a\"\nforbid = [\"b\"]\n",
        )
        .unwrap_err();
        assert!(unknown.contains("unknown group b"), "{unknown}");
        let empty = BoundaryRules::parse(file, "[groups]\na = [\"x\"]\n[[rules]]\nfrom = \"a\"\n")
            .unwrap_err();
        assert!(empty.contains("forbid"), "{empty}");
        assert!(BoundaryRules::parse(file, "[[rules]]\nfrom = 1\n").is_err());
    }

    #[test]
    fn a_line_naming_a_unit_is_a_whole_word() {
        let dir = tempfile::tempdir().unwrap();
        let m = dir.path().join("Cargo.toml");
        std::fs::write(
            &m,
            "[package]\nname = \"core-extra\"\n[dependencies]\ncore = { path = \"../core\" }\n",
        )
        .unwrap();
        assert_eq!(line_naming(&m, "core"), Some(3));
        assert_eq!(line_naming(&m, "missing"), None);
    }
}
