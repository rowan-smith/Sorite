//! The Architecture tool window and diagram tab (P4-031): the core's unit
//! graph ([`ide_core::architecture::ArchGraph`]) and boundary report as
//! a keyboard-accessible list (the tool window) and a layered diagram
//! (an editor-area tab).
//!
//! Nothing here asks the core for work: the host builds the graph from
//! memory only while one of the two views is shown, and keeps it until
//! the project model or the rules change ([`GraphKey`]). The diagram is
//! laid out once per graph and filter ([`Layout`]); each frame paints
//! only the nodes and edges inside the viewport ([`Layout::visible`]).

use std::collections::{HashMap, HashSet};

use ide_core::architecture::{ArchGraph, BoundaryReport, UnitKind};

/// The tool window's id in the shell's layout.
pub const ARCHITECTURE_VIEW: &str = "architecture";

/// Node size and spacing in the diagram, in points.
pub const NODE_W: f32 = 168.0;
pub const NODE_H: f32 = 26.0;
pub const GAP_X: f32 = 24.0;
pub const GAP_Y: f32 = 64.0;
/// Nodes in one diagram row; a wider layer wraps onto more rows.
pub const MAX_PER_ROW: usize = 40;
/// Edges painted per frame; the rest of the visible ones are counted.
pub const MAX_PAINTED_EDGES: usize = 4_000;
/// Units listed in the tool window per group; the rest are counted.
pub const MAX_LISTED: usize = 500;

/// When the host must build the graph again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphKey {
    pub generation: u64,
    pub packages: bool,
    /// Identity of the boundary report the groups were read with.
    pub report: usize,
}

/// The person's choices, shared by the window and the tab.
#[derive(Debug, Clone, Default)]
pub struct ArchitectureView {
    /// Only units whose name, group or kind contains this (case ignored).
    pub filter: String,
    /// Show external packages from resolved dependency graphs.
    pub packages: bool,
    /// Only units in a reference cycle, or with a violation.
    pub problems_only: bool,
    /// Groups the person folded in the list.
    pub collapsed: HashSet<String>,
    /// The selected unit (an index into the graph's units).
    pub selected: Option<usize>,
}

/// What the host should do after an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Open the unit's manifest.
    OpenUnit(usize),
    /// Open the manifest line declaring the edge.
    OpenEdge(usize, usize),
    /// Open the diagram tab.
    OpenDiagram,
    /// Run the boundary check now.
    Check,
}

/// Facts about the graph the views need per unit, computed once.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The cycle each unit is in.
    pub cycle: Vec<Option<u32>>,
    /// Edges a rule forbids, by unit index.
    pub violating: HashSet<(usize, usize)>,
    /// Units with an outgoing violation.
    pub offending: HashSet<usize>,
    /// Outgoing and incoming edges per unit.
    pub out: Vec<Vec<usize>>,
    pub incoming: Vec<usize>,
}

impl Facts {
    pub fn new(graph: &ArchGraph, report: &BoundaryReport) -> Self {
        let n = graph.units.len();
        let mut cycle = vec![None; n];
        for (i, c) in graph.cycles.iter().enumerate() {
            for &u in c {
                if u < n {
                    cycle[u] = Some(i as u32);
                }
            }
        }
        let index: HashMap<&str, usize> = graph
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| (u.name.as_str(), i))
            .collect();
        let mut violating = HashSet::new();
        let mut offending = HashSet::new();
        for v in &report.violations {
            if let (Some(&a), Some(&b)) = (index.get(v.from.as_str()), index.get(v.to.as_str())) {
                violating.insert((a, b));
                offending.insert(a);
            }
        }
        let mut out = vec![Vec::new(); n];
        let mut incoming = vec![0; n];
        for &(a, b) in &graph.edges {
            if a < n && b < n {
                out[a].push(b);
                incoming[b] += 1;
            }
        }
        Self {
            cycle,
            violating,
            offending,
            out,
            incoming,
        }
    }

    pub fn edge_in_cycle(&self, a: usize, b: usize) -> bool {
        matches!((self.cycle[a], self.cycle[b]), (Some(x), Some(y)) if x == y)
    }
}

/// Whether the view shows unit `i`.
pub fn shown(graph: &ArchGraph, facts: &Facts, view: &ArchitectureView, i: usize) -> bool {
    let u = &graph.units[i];
    if !view.packages && u.kind == UnitKind::Package {
        return false;
    }
    if view.problems_only && facts.cycle[i].is_none() && !facts.offending.contains(&i) {
        return false;
    }
    let f = view.filter.trim().to_lowercase();
    f.is_empty()
        || u.name.to_lowercase().contains(&f)
        || u.group
            .as_deref()
            .is_some_and(|g| g.to_lowercase().contains(&f))
        || u.kind.label().contains(&f)
}

/// A line of the summary above the list and the diagram.
pub fn summary(graph: &ArchGraph, report: &BoundaryReport) -> String {
    let mut parts = vec![
        plural(graph.units.len(), "unit"),
        plural(graph.edges.len(), "reference"),
    ];
    if !graph.cycles.is_empty() {
        parts.push(plural(graph.cycles.len(), "cycle"));
    }
    if !report.violations.is_empty() {
        parts.push(plural(report.violations.len(), "boundary violation"));
    }
    if graph.truncated {
        parts.push("graph truncated at its bounds".into());
    }
    parts.join(", ")
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// Warnings for the person: invalid rules files, unread packages.
pub fn notes(graph: &ArchGraph, report: &BoundaryReport, view: &ArchitectureView) -> Vec<String> {
    let mut notes: Vec<String> = report
        .invalid
        .iter()
        .map(|(path, why)| format!("{}: {why}", path.display()))
        .collect();
    if view.packages && graph.packages_unread > 0 {
        notes.push(format!(
            "{} projects have no resolved dependency graph; run Resolve Dependency Graph to show their packages",
            graph.packages_unread
        ));
    }
    notes
}

/// One edge in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeRow {
    pub to: usize,
    pub name: String,
    pub cycle: bool,
    pub violation: bool,
}

/// One unit in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRow {
    pub unit: usize,
    pub name: String,
    /// "member, used by 3"
    pub detail: String,
    pub cycle: bool,
    pub violation: bool,
    pub uses: Vec<EdgeRow>,
}

/// The units of one group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSection {
    /// The group name, or "Ungrouped".
    pub title: String,
    pub rows: Vec<UnitRow>,
    pub more: usize,
}

/// The list alternative: units by group, each with what it uses.
pub fn list(graph: &ArchGraph, facts: &Facts, view: &ArchitectureView) -> Vec<GroupSection> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for i in 0..graph.units.len() {
        if !shown(graph, facts, view, i) {
            continue;
        }
        let title = graph.units[i]
            .group
            .clone()
            .unwrap_or_else(|| "Ungrouped".into());
        let slot = *at.entry(title.clone()).or_insert_with(|| {
            groups.push((title, Vec::new()));
            groups.len() - 1
        });
        groups[slot].1.push(i);
    }
    groups.sort_by(|a, b| (a.0 == "Ungrouped", &a.0).cmp(&(b.0 == "Ungrouped", &b.0)));
    groups
        .into_iter()
        .map(|(title, mut units)| {
            units.sort_by(|&a, &b| graph.units[a].name.cmp(&graph.units[b].name));
            let more = units.len().saturating_sub(MAX_LISTED);
            let rows = units
                .into_iter()
                .take(MAX_LISTED)
                .map(|i| unit_row(graph, facts, view, i))
                .collect();
            GroupSection { title, rows, more }
        })
        .collect()
}

fn unit_row(graph: &ArchGraph, facts: &Facts, view: &ArchitectureView, i: usize) -> UnitRow {
    let u = &graph.units[i];
    let mut uses: Vec<EdgeRow> = facts.out[i]
        .iter()
        .filter(|&&b| view.packages || graph.units[b].kind != UnitKind::Package)
        .map(|&b| EdgeRow {
            to: b,
            name: graph.units[b].name.clone(),
            cycle: facts.edge_in_cycle(i, b),
            violation: facts.violating.contains(&(i, b)),
        })
        .collect();
    uses.sort_by(|a, b| (!a.violation, !a.cycle, &a.name).cmp(&(!b.violation, !b.cycle, &b.name)));
    UnitRow {
        unit: i,
        name: u.name.clone(),
        detail: format!("{}, used by {}", u.kind.label(), facts.incoming[i]),
        cycle: facts.cycle[i].is_some(),
        violation: facts.offending.contains(&i),
        uses,
    }
}

/// A node's place in the diagram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    pub unit: usize,
    pub x: f32,
    pub y: f32,
    /// The diagram row it is drawn in.
    pub row: usize,
}

/// The diagram of the shown units: dependents above what they use.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub nodes: Vec<NodeBox>,
    /// Node index by unit index.
    pub at: HashMap<usize, usize>,
    /// Edges between shown units, as node indices.
    pub edges: Vec<(usize, usize)>,
    pub width: f32,
    pub height: f32,
    /// Node indices of each diagram row, left to right.
    pub rows: Vec<Vec<usize>>,
}

/// What a frame paints.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visible {
    pub nodes: Vec<usize>,
    pub edges: Vec<(usize, usize)>,
    /// Visible edges past [`MAX_PAINTED_EDGES`].
    pub edges_left_out: usize,
}

impl Layout {
    /// Lay the shown units out in layers: a unit's layer is one more than
    /// the highest layer it uses, so leaves are at the bottom. A cycle's
    /// units share a layer. Linear in units plus edges.
    pub fn new(graph: &ArchGraph, facts: &Facts, view: &ArchitectureView) -> Self {
        let shown: Vec<usize> = (0..graph.units.len())
            .filter(|&i| shown(graph, facts, view, i))
            .collect();
        let shown_set: HashSet<usize> = shown.iter().copied().collect();
        // Components: a cycle is one component, every other unit its own.
        let n = graph.units.len();
        let cycles = graph.cycles.len();
        let comp = |u: usize| facts.cycle[u].map_or(cycles + u, |c| c as usize);
        let comps = cycles + n;
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); comps];
        let mut indegree = vec![0usize; comps];
        let mut present = vec![false; comps];
        for &u in &shown {
            present[comp(u)] = true;
        }
        let mut edges = Vec::new();
        for &(a, b) in &graph.edges {
            if !(shown_set.contains(&a) && shown_set.contains(&b)) {
                continue;
            }
            edges.push((a, b));
            let (ca, cb) = (comp(a), comp(b));
            if ca != cb {
                succ[ca].push(cb);
                indegree[cb] += 1;
            }
        }
        // Topological order from the top (units nothing uses), then the
        // layer of each component from the bottom.
        let mut order = Vec::with_capacity(comps);
        let mut queue: Vec<usize> = (0..comps)
            .filter(|&c| present[c] && indegree[c] == 0)
            .collect();
        while let Some(c) = queue.pop() {
            order.push(c);
            for &d in &succ[c] {
                indegree[d] -= 1;
                if indegree[d] == 0 {
                    queue.push(d);
                }
            }
        }
        let mut layer = vec![0usize; comps];
        for &c in order.iter().rev() {
            layer[c] = succ[c].iter().map(|&d| layer[d] + 1).max().unwrap_or(0);
        }
        let top = layer.iter().copied().max().unwrap_or(0);
        let mut by_layer: Vec<Vec<usize>> = vec![Vec::new(); top + 1];
        for &u in &shown {
            by_layer[top - layer[comp(u)]].push(u);
        }
        let mut layout = Layout::default();
        let mut y = 0.0;
        for units in &mut by_layer {
            units.sort_by(|&a, &b| {
                let (ua, ub) = (&graph.units[a], &graph.units[b]);
                (&ua.group, &ua.name).cmp(&(&ub.group, &ub.name))
            });
            for chunk in units.chunks(MAX_PER_ROW) {
                let row = layout.rows.len();
                let mut ids = Vec::with_capacity(chunk.len());
                for (k, &u) in chunk.iter().enumerate() {
                    let x = k as f32 * (NODE_W + GAP_X);
                    layout.at.insert(u, layout.nodes.len());
                    ids.push(layout.nodes.len());
                    layout.nodes.push(NodeBox { unit: u, x, y, row });
                    layout.width = layout.width.max(x + NODE_W);
                }
                layout.rows.push(ids);
                y += NODE_H + GAP_Y;
            }
        }
        layout.height = (y - GAP_Y).max(0.0);
        layout.edges = edges
            .into_iter()
            .filter_map(|(a, b)| Some((*layout.at.get(&a)?, *layout.at.get(&b)?)))
            .collect();
        layout
    }

    /// The nodes and edges inside `min..max` (diagram coordinates).
    pub fn visible(&self, min: (f32, f32), max: (f32, f32)) -> Visible {
        let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
            x1 >= min.0 && x0 <= max.0 && y1 >= min.1 && y0 <= max.1
        };
        let mut v = Visible {
            nodes: self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, b)| inside(b.x, b.y, b.x + NODE_W, b.y + NODE_H))
                .map(|(i, _)| i)
                .collect(),
            ..Visible::default()
        };
        for &(a, b) in &self.edges {
            let (p, q) = (self.anchor_out(a), self.anchor_in(b));
            if !inside(p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)) {
                continue;
            }
            if v.edges.len() < MAX_PAINTED_EDGES {
                v.edges.push((a, b));
            } else {
                v.edges_left_out += 1;
            }
        }
        v
    }

    /// Where an edge leaves node `i` (the bottom middle).
    pub fn anchor_out(&self, i: usize) -> (f32, f32) {
        let b = self.nodes[i];
        (b.x + NODE_W / 2.0, b.y + NODE_H)
    }

    /// Where an edge enters node `i` (the top middle).
    pub fn anchor_in(&self, i: usize) -> (f32, f32) {
        let b = self.nodes[i];
        (b.x + NODE_W / 2.0, b.y)
    }

    /// The node at a diagram point.
    pub fn hit(&self, p: (f32, f32)) -> Option<usize> {
        let row = (p.1 / (NODE_H + GAP_Y)) as usize;
        self.rows.get(row)?.iter().copied().find(|&i| {
            let b = self.nodes[i];
            p.0 >= b.x && p.0 <= b.x + NODE_W && p.1 >= b.y && p.1 <= b.y + NODE_H
        })
    }

    /// The node the arrow keys move to from `from` (a node index); the
    /// first node when nothing is selected.
    pub fn step(&self, from: Option<usize>, key: Step) -> Option<usize> {
        let Some(from) = from else {
            return (!self.nodes.is_empty()).then_some(0);
        };
        let b = *self.nodes.get(from)?;
        let row = &self.rows[b.row];
        let k = row.iter().position(|&i| i == from)?;
        match key {
            Step::Left => Some(row[k.saturating_sub(1)]),
            Step::Right => Some(row[(k + 1).min(row.len() - 1)]),
            Step::Up | Step::Down => {
                let target = if key == Step::Up {
                    b.row.checked_sub(1)?
                } else {
                    b.row + 1
                };
                let other = self.rows.get(target)?;
                other
                    .iter()
                    .copied()
                    .min_by(|&p, &q| {
                        let dp = (self.nodes[p].x - b.x).abs();
                        let dq = (self.nodes[q].x - b.x).abs();
                        dp.total_cmp(&dq)
                    })
                    .or(Some(from))
            }
        }
    }
}

/// An arrow key in the diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::architecture::{Unit, Violation};
    use ide_core::documents::Severity;
    use std::path::PathBuf;

    fn unit(name: &str, group: Option<&str>) -> Unit {
        Unit {
            name: name.into(),
            kind: UnitKind::Member,
            project: Some("p".into()),
            root: None,
            manifest: None,
            group: group.map(str::to_owned),
        }
    }

    fn graph(names: &[&str], edges: &[(usize, usize)]) -> ArchGraph {
        ArchGraph {
            units: names.iter().map(|n| unit(n, None)).collect(),
            edges: edges.to_vec(),
            ..ArchGraph::default()
        }
    }

    #[test]
    fn dependents_are_drawn_above_what_they_use() {
        // app -> core, app -> ui, ui -> core
        let g = graph(&["app", "core", "ui"], &[(0, 1), (0, 2), (2, 1)]);
        let facts = Facts::new(&g, &BoundaryReport::default());
        let l = Layout::new(&g, &facts, &ArchitectureView::default());
        let y = |u: usize| l.nodes[l.at[&u]].y;
        assert!(y(0) < y(2) && y(2) < y(1));
        assert_eq!(l.edges.len(), 3);
        // Arrow keys move between rows and within them.
        let app = l.at[&0];
        assert_eq!(l.step(Some(app), Step::Down), Some(l.at[&2]));
        assert_eq!(l.step(Some(app), Step::Up), None);
        assert_eq!(l.step(None, Step::Right), Some(0));
    }

    #[test]
    fn a_cycle_shares_a_layer_and_is_marked() {
        let mut g = graph(&["a", "b", "c"], &[(0, 1), (1, 0), (1, 2)]);
        g.cycles = vec![vec![0, 1]];
        let facts = Facts::new(&g, &BoundaryReport::default());
        assert!(facts.edge_in_cycle(0, 1) && !facts.edge_in_cycle(1, 2));
        let l = Layout::new(&g, &facts, &ArchitectureView::default());
        let y = |u: usize| l.nodes[l.at[&u]].y;
        assert_eq!(y(0), y(1));
        assert!(y(1) < y(2));
        let view = ArchitectureView {
            problems_only: true,
            ..ArchitectureView::default()
        };
        let rows: Vec<String> = list(&g, &facts, &view)
            .into_iter()
            .flat_map(|s| s.rows.into_iter().map(|r| r.name))
            .collect();
        assert_eq!(rows, ["a", "b"]);
    }

    #[test]
    fn violations_lead_the_list_and_groups_are_sections() {
        let mut g = graph(&["web", "db", "ui"], &[(0, 1), (0, 2)]);
        g.units[0].group = Some("presentation".into());
        g.units[2].group = Some("presentation".into());
        g.units[1].group = Some("data".into());
        let report = BoundaryReport {
            violations: vec![Violation {
                from: "web".into(),
                to: "db".into(),
                from_group: "presentation".into(),
                to_group: "data".into(),
                message: "no".into(),
                severity: Severity::Warning,
                path: PathBuf::from("Cargo.toml"),
                line: 0,
            }],
            ..BoundaryReport::default()
        };
        let facts = Facts::new(&g, &report);
        let sections = list(&g, &facts, &ArchitectureView::default());
        let titles: Vec<&str> = sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["data", "presentation"]);
        let web = &sections[1].rows[1];
        assert_eq!(web.name, "web");
        assert!(web.violation && web.uses[0].violation && web.uses[0].name == "db");
        assert!(summary(&g, &report).contains("1 boundary violation"));
    }

    /// A 2,000-unit graph: laid out within bounds, wide layers wrap, and
    /// a viewport paints a bounded part of it (the timing is advisory and
    /// printed; the ledger records it).
    #[test]
    fn a_large_graph_stays_bounded() {
        let n = 2_000;
        let names: Vec<String> = (0..n).map(|i| format!("unit{i:04}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        // Every unit uses up to three lower-numbered ones: a deep DAG.
        let mut edges = Vec::new();
        for i in 1..n {
            for d in [1, 7, 31] {
                if i >= d {
                    edges.push((i, i - d));
                }
            }
        }
        let g = graph(&refs, &edges);
        let started = std::time::Instant::now();
        let facts = Facts::new(&g, &BoundaryReport::default());
        let l = Layout::new(&g, &facts, &ArchitectureView::default());
        let laid = started.elapsed();
        let started = std::time::Instant::now();
        let v = l.visible((0.0, 0.0), (1600.0, 1000.0));
        let culled = started.elapsed();
        println!(
            "2000 units, {} edges: facts+layout {laid:?}, visible {culled:?}, {} nodes and {} edges painted",
            g.edges.len(),
            v.nodes.len(),
            v.edges.len()
        );
        assert_eq!(l.nodes.len(), n);
        assert!(l.rows.iter().all(|r| r.len() <= MAX_PER_ROW));
        assert!(v.nodes.len() < 200, "{}", v.nodes.len());
        assert!(v.edges.len() <= MAX_PAINTED_EDGES);
        // One wide layer wraps.
        let flat = graph(&refs, &[]);
        let facts = Facts::new(&flat, &BoundaryReport::default());
        let l = Layout::new(&flat, &facts, &ArchitectureView::default());
        assert_eq!(l.rows.len(), n.div_ceil(MAX_PER_ROW));
        assert!(l.width <= MAX_PER_ROW as f32 * (NODE_W + GAP_X));
        let hit = l.hit((l.nodes[45].x + 3.0, l.nodes[45].y + 3.0));
        assert_eq!(hit, Some(45));
    }
}
