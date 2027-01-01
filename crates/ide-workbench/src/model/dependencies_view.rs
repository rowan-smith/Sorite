//! The Dependencies tool window (Phase 3 028 and 029): a project's
//! dependency graph as a tree from its own packages, what is known about a
//! package and where it is written, and the package operations (outdated,
//! audit, restore, search, add, update, remove) as plans the person reviews
//! before anything runs.
//!
//! The core reads graphs (and resolves them only when asked), plans and
//! runs operations; this model asks for the selected project's graph, reads
//! it after an `Invalidation::Dependencies`, and holds the person's choices.
//! A change never applies by itself: its result is an edit proposal that
//! the host opens for review.

use std::collections::BTreeSet;
use std::sync::Arc;

use ide_core::Ide;
use ide_core::dependencies::{
    DependencyKind, DependencyProject, DependencyView, Origin, ReadState, ResolveState,
};
use ide_core::languages::packages::{PackageAnswer, PackageRequest, Preview, Severity};
use ide_core::package_ops::{
    AuditStatus, PackageConsent, PackagePlanView, PackageRun, PackageRunState,
};

/// Rows of the tree drawn at most (a graph has up to tens of thousands of
/// packages; folding keeps the visible part small).
pub const MAX_ROWS: usize = 5_000;

/// Package runs listed, newest first.
pub const MAX_RUNS_SHOWN: usize = 6;

/// One row of the tree: a package reached through `path` (indexes of
/// packages from a root), by edge `edge` from its parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: Vec<usize>,
    pub edge: Option<usize>,
    pub has_children: bool,
    pub expanded: bool,
    /// Already shown higher on this path: a cycle, not expanded again.
    pub cycle: bool,
}

impl Row {
    pub fn package(&self) -> usize {
        *self.path.last().expect("a row has a package")
    }
}

/// The window's state over the core's dependency graphs and operations.
#[derive(Debug, Default)]
pub struct DependenciesView {
    pub projects: Vec<DependencyProject>,
    /// The project shown (its id).
    pub project: Option<String>,
    pub graph: Option<Arc<DependencyView>>,
    /// Unfolded rows, by path.
    pub expanded: BTreeSet<Vec<usize>>,
    /// The selected row, by path.
    pub selected: Option<Vec<usize>>,
    /// Plans waiting for review, and recent runs (newest first).
    pub plans: Vec<PackagePlanView>,
    pub runs: Vec<PackageRun>,
    /// The person's consent for the plan under review.
    pub consent: PackageConsent,
    /// Search field and the add form.
    pub search: String,
    pub add_version: String,
    pub add_kind: Option<DependencyKind>,
    pub error: Option<String>,
    stale: bool,
    visible: bool,
    asked: BTreeSet<String>,
    pub reads: u64,
}

impl DependenciesView {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Once per frame: read the core when shown and something changed.
    pub fn follow(&mut self, ide: &mut Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &mut Ide) {
        self.projects = ide.dependency_projects();
        self.projects.sort_by(|a, b| a.id.cmp(&b.id));
        if self
            .project
            .as_ref()
            .is_none_or(|p| !self.projects.iter().any(|q| &q.id == p))
        {
            self.project = self.projects.first().map(|p| p.id.clone());
        }
        if let Some(p) = self.project.clone() {
            // The graph is read from the files on first sight (no process
            // runs); after that the core reads it again on file changes.
            if self.asked.insert(p.clone())
                && self
                    .projects
                    .iter()
                    .any(|q| q.id == p && q.state == ReadState::NotRead)
                && let Err(e) = ide.request_dependencies(&p)
            {
                self.error = Some(e);
            }
            let graph = ide.dependency_graph(&p);
            if graph.as_ref().map(Arc::as_ptr) != self.graph.as_ref().map(Arc::as_ptr) {
                let n = graph.as_ref().map_or(0, |g| g.graph.packages.len());
                self.expanded.retain(|path| path.iter().all(|&i| i < n));
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|s| s.iter().any(|&i| i >= n))
                {
                    self.selected = None;
                }
            }
            self.graph = graph;
        } else {
            self.graph = None;
        }
        self.plans = ide.package_plans();
        let mut runs = ide.package_runs();
        runs.reverse();
        runs.truncate(MAX_RUNS_SHOWN);
        self.runs = runs;
        self.reads += 1;
    }

    pub fn current(&self) -> Option<&DependencyProject> {
        let p = self.project.as_ref()?;
        self.projects.iter().find(|q| &q.id == p)
    }

    pub fn choose_project(&mut self, id: String) {
        if self.project.as_ref() != Some(&id) {
            self.project = Some(id);
            self.graph = None;
            self.expanded.clear();
            self.selected = None;
            self.stale = true;
        }
    }

    /// The rows shown: each of the project's own packages, and what they
    /// depend on where unfolded. At most [`MAX_ROWS`].
    pub fn rows(&self) -> Vec<Row> {
        let Some(view) = &self.graph else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut stack: Vec<(Vec<usize>, Option<usize>)> = view
            .analysis
            .roots
            .iter()
            .rev()
            .map(|&r| (vec![r], None))
            .collect();
        while let Some((path, edge)) = stack.pop() {
            if out.len() >= MAX_ROWS {
                break;
            }
            let at = *path.last().expect("non-empty");
            let cycle = path[..path.len() - 1].contains(&at);
            let kids = if cycle {
                Vec::new()
            } else {
                view.dependencies_of(at)
            };
            let expanded = !cycle && self.expanded.contains(&path);
            if expanded {
                for &(e, to) in kids.iter().rev() {
                    let mut p = path.clone();
                    p.push(to);
                    stack.push((p, Some(e)));
                }
            }
            out.push(Row {
                path,
                edge,
                has_children: !kids.is_empty(),
                expanded,
                cycle,
            });
        }
        out
    }

    pub fn toggle(&mut self, path: Vec<usize>) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
    }

    /// The selected package's index.
    pub fn selected_package(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|p| p.last().copied())
    }

    /// Ask the project's tool for its resolution (runs workspace code;
    /// the core checks trust).
    pub fn resolve(&mut self, ide: &mut Ide) {
        if let Some(p) = self.project.clone() {
            self.done(ide.resolve_dependencies(&p));
        }
    }

    pub fn cancel_resolve(&mut self, ide: &mut Ide) {
        if let Some(p) = self.project.clone() {
            ide.cancel_dependency_resolution(&p);
            self.done(Ok(()));
        }
    }

    /// Plan an operation for the current project: nothing runs until the
    /// person reviews the plan and runs it.
    pub fn plan(&mut self, ide: &mut Ide, request: PackageRequest) {
        let Some(p) = self.project.clone() else {
            return;
        };
        self.consent = PackageConsent::default();
        self.done(ide.plan_package_operation(&p, request).map(drop));
    }

    /// Plan an update or the removal of the selected package, by the name
    /// its package manager uses (Maven needs the group as well).
    pub fn plan_selected(&mut self, ide: &mut Ide, remove: bool) {
        let name = (self.project.as_deref().zip(self.selected_package()))
            .and_then(|(project, i)| ide.managed_package_name(project, i));
        let Some(name) = name else {
            return;
        };
        let request = if remove {
            PackageRequest::Remove { name, member: None }
        } else {
            PackageRequest::Update {
                name,
                version: None,
            }
        };
        self.plan(ide, request);
    }

    pub fn run_plan(&mut self, ide: &mut Ide, plan: u64) {
        let consent = self.consent;
        self.done(ide.run_package_operation(plan, consent).map(drop));
        self.consent = PackageConsent::default();
    }

    pub fn discard_plan(&mut self, ide: &mut Ide, plan: u64) {
        ide.discard_package_plan(plan);
        self.done(Ok(()));
    }

    pub fn cancel_run(&mut self, ide: &mut Ide, run: u64) {
        ide.cancel_package_operation(run);
        self.done(Ok(()));
    }

    /// The add request from the form: the search text as the name.
    pub fn add_request(&self) -> Option<PackageRequest> {
        let name = self.search.trim();
        (!name.is_empty()).then(|| PackageRequest::Add {
            name: name.to_owned(),
            version: Some(self.add_version.trim().to_owned()).filter(|v| !v.is_empty()),
            kind: self.add_kind.unwrap_or(DependencyKind::Normal),
            member: None,
        })
    }

    fn done(&mut self, result: Result<(), String>) {
        self.error = result.err();
        self.stale = true;
    }
}

/// A package's row text: name, version, and how it is required.
pub fn row_text(view: &DependencyView, row: &Row) -> String {
    let p = &view.graph.packages[row.package()];
    let mut s = p.name.clone();
    if let Some(v) = &p.version {
        s.push(' ');
        s.push_str(v);
    }
    if let Some(e) = row.edge.and_then(|e| view.graph.edges.get(e)) {
        if let Some(r) = &e.requested {
            s.push_str(&format!(" (requires {r})"));
        }
        if e.kind != DependencyKind::Normal {
            s.push_str(&format!(" · {}", e.kind.label()));
        }
        if e.indirect {
            s.push_str(" · indirect");
        }
    }
    if row.cycle {
        s.push_str(" · cycle");
    }
    s
}

pub fn origin_text(o: &Origin) -> String {
    match o {
        Origin::Member => "this project".into(),
        Origin::Registry(Some(r)) => format!("registry {r}"),
        Origin::Registry(None) => "registry".into(),
        Origin::Path(p) => format!("folder {p}"),
        Origin::Git(g) => format!("Git {g}"),
        Origin::Unknown => "not stated".into(),
    }
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The project's state in one line.
pub fn project_text(p: &DependencyProject) -> String {
    let mut s = match &p.state {
        ReadState::NotRead => "not read yet".to_owned(),
        ReadState::Reading => "reading the files".to_owned(),
        ReadState::Failed(why) => format!("could not be read: {why}"),
        ReadState::Ready => format!(
            "{}, {}{}",
            counted(p.packages, "package", "packages"),
            counted(p.edges, "dependency", "dependencies"),
            p.facts
                .map_or(String::new(), |f| format!(" ({})", f.label()))
        ),
    };
    match &p.resolve {
        ResolveState::Running => s.push_str(" · resolving"),
        ResolveState::Failed(why) => s.push_str(&format!(" · resolution failed: {why}")),
        ResolveState::Cancelled => s.push_str(" · resolution cancelled"),
        ResolveState::None | ResolveState::Done => {}
    }
    if p.stale {
        s.push_str(" · files changed since");
    }
    s
}

/// What a plan needs from the person before it may run.
pub fn needs(plan: &PackagePlanView) -> (bool, bool) {
    (plan.network, plan.hooks.is_some())
}

/// Whether `consent` covers what `plan` needs.
pub fn consented(plan: &PackagePlanView, consent: PackageConsent) -> bool {
    let (net, code) = needs(plan);
    (!net || consent.network) && (!code || consent.code)
}

pub fn preview_text(p: &Preview) -> String {
    match p {
        Preview::Files => "The change is previewed on a copy and opens for review.".into(),
        Preview::None(why) => format!("No preview: {why}"),
    }
}

/// A run's state in one line.
pub fn run_text(r: &PackageRun) -> String {
    let state = match &r.state {
        PackageRunState::Running => "running".to_owned(),
        PackageRunState::Answered(a) => answer_text(a, r),
        PackageRunState::Proposed(_) => "a change to review".to_owned(),
        PackageRunState::Unchanged => "changed nothing".to_owned(),
        PackageRunState::Done => "done".to_owned(),
        PackageRunState::Unavailable(why) => format!("unavailable: {why}"),
        PackageRunState::Failed(why) => format!("failed: {why}"),
        PackageRunState::Cancelled => "cancelled".to_owned(),
    };
    format!("{}: {state}", r.label)
}

fn answer_text(a: &PackageAnswer, r: &PackageRun) -> String {
    match a {
        PackageAnswer::Found(v) => format!("{} found", v.len()),
        PackageAnswer::Versions(v) => format!("{} versions", v.len()),
        PackageAnswer::Outdated(v) if v.is_empty() => "everything is up to date".into(),
        PackageAnswer::Outdated(v) => format!("{} outdated", v.len()),
        PackageAnswer::Audit(report) => {
            let status = match r.audit_status() {
                Some(AuditStatus::Successful) => "checked",
                Some(AuditStatus::Incomplete) => "incomplete",
                Some(AuditStatus::Unavailable) => "unavailable",
                Some(AuditStatus::Failed) | None => "failed",
            };
            format!(
                "audit {status} ({}): {} advisories, {} packages not checked",
                report.source,
                report.findings.len(),
                report.unchecked.len()
            )
        }
        PackageAnswer::Unused(report) if report.findings.is_empty() => {
            format!("no unused dependency found ({}; heuristic)", report.tool)
        }
        PackageAnswer::Unused(report) => format!(
            "{} dependency findings ({}; heuristic)",
            report.findings.len(),
            report.tool
        ),
        PackageAnswer::Done => "done".into(),
    }
}

/// The lines of a query's answer, for the list under its run.
pub fn answer_lines(a: &PackageAnswer) -> Vec<String> {
    match a {
        PackageAnswer::Found(v) => v
            .iter()
            .map(|p| {
                let mut s = p.name.clone();
                if let Some(ver) = &p.version {
                    s.push_str(&format!(" {ver}"));
                }
                if let Some(d) = &p.description {
                    s.push_str(&format!(": {d}"));
                }
                s
            })
            .collect(),
        PackageAnswer::Versions(v) => v.clone(),
        PackageAnswer::Outdated(v) => v
            .iter()
            .map(|o| {
                format!(
                    "{}: {} → wanted {}, latest {}",
                    o.name,
                    o.current.as_deref().unwrap_or("?"),
                    o.wanted.as_deref().unwrap_or("?"),
                    o.latest.as_deref().unwrap_or("?")
                )
            })
            .collect(),
        PackageAnswer::Audit(r) => r
            .findings
            .iter()
            .map(|f| {
                format!(
                    "{} {}: {} ({}){}",
                    f.package,
                    f.version.as_deref().unwrap_or(""),
                    f.title,
                    severity_text(f.severity),
                    f.fixed
                        .as_deref()
                        .map_or(String::new(), |v| format!(", fixed in {v}"))
                )
            })
            .chain(
                r.unchecked
                    .iter()
                    .map(|u| format!("{}: not checked, {}", u.package, u.reason)),
            )
            .collect(),
        PackageAnswer::Unused(r) => r
            .findings
            .iter()
            .map(|f| {
                format!(
                    "Heuristic · {}: {} ({})",
                    f.name,
                    f.issue.label(),
                    f.message
                )
            })
            .chain(r.limits.iter().map(|l| format!("Limit: {l}")))
            .collect(),
        PackageAnswer::Done => Vec::new(),
    }
}

fn severity_text(s: Severity) -> &'static str {
    s.label()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::dependencies::{Facts, GraphAnalysis};
    use ide_core::languages::dependencies::{DependencyGraph, Edge, Package, PackageInfo};

    fn pkg(name: &str, origin: Origin) -> Package {
        Package {
            id: name.into(),
            name: name.into(),
            version: Some("1.0.0".into()),
            origin,
            locations: Vec::new(),
            info: PackageInfo::default(),
        }
    }

    #[test]
    fn counts_read_as_english() {
        assert_eq!(counted(1, "package", "packages"), "1 package");
        assert_eq!(counted(0, "dependency", "dependencies"), "0 dependencies");
        assert_eq!(counted(5, "package", "packages"), "5 packages");
    }

    fn edge(from: usize, to: usize) -> Edge {
        Edge {
            from,
            to,
            requested: Some("^1".into()),
            kind: DependencyKind::Normal,
            indirect: false,
            location: None,
        }
    }

    /// app -> lib -> util -> lib (a cycle), app -> util.
    fn graph() -> Arc<DependencyView> {
        let mut g = DependencyGraph::new(Facts::Locked);
        g.packages = vec![
            pkg("app", Origin::Member),
            pkg("lib", Origin::Registry(None)),
            pkg("util", Origin::Registry(None)),
        ];
        g.edges = vec![edge(0, 1), edge(1, 2), edge(2, 1), edge(0, 2)];
        let analysis = GraphAnalysis {
            roots: vec![0],
            ..ide_core::dependencies::analyze(&g)
        };
        Arc::new(DependencyView {
            project: "p".into(),
            graph: g,
            analysis,
            package_spots: Vec::new(),
            edge_spots: Vec::new(),
            files: Vec::new(),
            written: Default::default(),
        })
    }

    #[test]
    fn the_tree_unfolds_on_request_and_stops_at_cycles() {
        let mut v = DependenciesView {
            graph: Some(graph()),
            ..DependenciesView::default()
        };
        assert_eq!(v.rows().len(), 1, "folded: only the project's own package");
        v.toggle(vec![0]);
        let rows = v.rows();
        assert_eq!(
            rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>(),
            [vec![0], vec![0, 1], vec![0, 2]]
        );
        v.toggle(vec![0, 1]);
        v.toggle(vec![0, 1, 2]);
        let rows = v.rows();
        let last = rows.iter().find(|r| r.path == [0, 1, 2, 1]).unwrap();
        assert!(last.cycle && !last.has_children);
        assert!(row_text(v.graph.as_ref().unwrap(), last).ends_with("· cycle"));
    }

    #[test]
    fn a_plan_runs_only_with_the_consent_it_needs() {
        let mut plan = PackagePlanView {
            id: 1,
            project: "p".into(),
            request: PackageRequest::Restore,
            label: "Restore".into(),
            commands: vec!["cargo fetch".into()],
            edits: Vec::new(),
            network: true,
            hooks: None,
            preview: Preview::None("installs packages".into()),
            requires: "a trusted folder".into(),
            notes: Vec::new(),
        };
        assert!(!consented(&plan, PackageConsent::default()));
        let net = PackageConsent {
            network: true,
            code: false,
        };
        assert!(consented(&plan, net));
        plan.hooks = Some("build scripts".into());
        assert!(!consented(&plan, net), "code needs its own consent");
    }

    #[test]
    fn the_add_form_needs_a_name() {
        let mut v = DependenciesView::default();
        assert_eq!(v.add_request(), None);
        v.search = " serde ".into();
        v.add_version = "1.0".into();
        assert_eq!(
            v.add_request(),
            Some(PackageRequest::Add {
                name: "serde".into(),
                version: Some("1.0".into()),
                kind: DependencyKind::Normal,
                member: None,
            })
        );
    }
}
