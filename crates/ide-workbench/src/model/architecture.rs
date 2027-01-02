//! The Architecture window and its diagram tab (P4-031, P4E-002): what
//! was chosen in them, and the answer of the core
//! ([`ide_core::architecture_graphs`]) as a list, as facts about one node
//! and as sentences. The list is the accessible form of the diagram.
//!
//! The core is asked only while one of the two is shown, and answers on a
//! background lane. Lists are built once for each answer.

use std::collections::HashSet;
use std::sync::Arc;

use ide_core::architecture::BoundaryReport;
use ide_core::architecture_graphs::contract::{self, NodeKind, Relation};
use ide_core::architecture_graphs::tools::compare::Difference;
use ide_core::architecture_graphs::tools::walk::{Counts, Way};
use ide_core::architecture_graphs::{Drawn, Focus, Older, Question, Scope};

/// The tool window's id in the shell's layout.
pub const ARCHITECTURE_VIEW: &str = "architecture";

/// Nodes listed per group; the rest are counted.
pub const MAX_LISTED: usize = 500;
/// Lines told about a comparison, for each kind of change.
pub const MAX_CHANGES: usize = 200;
/// How large the diagram can be drawn, in parts of its size.
pub const SCALES: [f32; 9] = [0.1, 0.25, 0.33, 0.5, 0.67, 0.8, 1.0, 1.25, 1.5];
/// The one of [`SCALES`] that is its size.
const WHOLE: usize = 6;
/// The smallest scale at which names are easily read.
const READABLE: usize = 4;
/// The group of what has none.
const UNGROUPED: &str = "Ungrouped";

/// The person's choices, shared by the window and the tab.
#[derive(Debug, Clone)]
pub struct ArchitectureView {
    pub question: Question,
    /// The key of the chosen node.
    pub selected: Option<String>,
    /// Where a way begins that is to be traced.
    pub start: Option<String>,
    /// Groups the person folded in the list.
    pub collapsed: HashSet<String>,
    /// The revision typed for a comparison.
    pub revision: String,
    scale: usize,
    /// The scale was chosen for what is shown now.
    framed: bool,
    made: Option<Made>,
}

/// What was worked out of an answer.
#[derive(Debug, Clone)]
struct Made {
    of: Arc<Drawn>,
    sections: Arc<Vec<GroupSection>>,
    counts: Option<(usize, Counts)>,
}

impl Default for ArchitectureView {
    fn default() -> Self {
        Self {
            question: Question::new(Scope::Workspace { packages: false }),
            selected: None,
            start: None,
            collapsed: HashSet::new(),
            revision: String::new(),
            scale: WHOLE,
            framed: false,
            made: None,
        }
    }
}

impl ArchitectureView {
    /// Show something else. What was chosen in the one before is gone.
    pub fn show(&mut self, scope: Scope) {
        if self.question.scope != scope {
            let collapsed = std::mem::take(&mut self.collapsed);
            *self = Self {
                question: Question::new(scope),
                collapsed,
                ..Self::default()
            };
        }
    }

    /// With or without the packages that projects use directly.
    pub fn with_packages(&mut self, packages: bool) {
        self.question.scope = Scope::Workspace { packages };
    }

    /// Only what is near the node `key`.
    pub fn near(&mut self, key: &str, uses: bool, used_by: bool) {
        self.question.between = None;
        self.question.focus = Some(Focus {
            key: key.to_owned(),
            uses,
            used_by,
            steps: 1,
        });
        self.selected = Some(key.to_owned());
    }

    /// Follow the focus one step further, or one less.
    pub fn further(&mut self, more: bool) {
        if let Some(focus) = &mut self.question.focus {
            focus.steps = match more {
                true => focus.steps + 1,
                false => focus.steps.saturating_sub(1).max(1),
            };
        }
    }

    /// Only the ways from the noted node to `key`.
    pub fn trace_to(&mut self, key: &str) {
        if let Some(start) = self.start.take() {
            self.question.focus = None;
            self.question.between = Some((start, key.to_owned()));
        }
    }

    /// The whole graph again.
    pub fn everything(&mut self) {
        self.question.focus = None;
        self.question.between = None;
    }

    pub fn scale(&self) -> f32 {
        SCALES[self.scale]
    }

    pub fn zoom(&mut self, closer: bool) {
        self.scale = match closer {
            true => (self.scale + 1).min(SCALES.len() - 1),
            false => self.scale.saturating_sub(1),
        };
    }

    /// The largest scale, at most the whole size, at which `size` fits
    /// into `room`.
    pub fn fit(&mut self, size: (f32, f32), room: (f32, f32)) {
        let fits = |s: &usize| size.0 * SCALES[*s] <= room.0 && size.1 * SCALES[*s] <= room.1;
        self.scale = (0..=WHOLE).rev().find(fits).unwrap_or(0);
    }

    /// Choose the scale once for what is shown first: the largest at which
    /// its width fits and names can still be read. Returns whether it did.
    pub fn frame(&mut self, drawn: &Drawn, room: f32) -> bool {
        if self.framed || drawn.question.scope != self.question.scope {
            return false;
        }
        self.framed = true;
        let fits = |s: &usize| drawn.layout.width * SCALES[*s] <= room;
        self.scale = (READABLE..=WHOLE).rev().find(fits).unwrap_or(READABLE);
        true
    }

    /// Let go of the answer that lists were made of.
    pub fn forget(&mut self) {
        self.made = None;
    }

    fn made(&mut self, drawn: &Arc<Drawn>) -> &mut Made {
        let old = self.made.take().filter(|m| Arc::ptr_eq(&m.of, drawn));
        self.made.insert(old.unwrap_or_else(|| Made {
            of: Arc::clone(drawn),
            sections: Arc::new(list(drawn)),
            counts: None,
        }))
    }

    pub fn sections(&mut self, drawn: &Arc<Drawn>) -> Arc<Vec<GroupSection>> {
        Arc::clone(&self.made(drawn).sections)
    }

    /// The chosen node in the whole graph.
    pub fn chosen(&self, drawn: &Drawn) -> Option<usize> {
        drawn.source.graph.find(self.selected.as_deref()?)
    }

    /// What is counted of the chosen node.
    pub fn counts(&mut self, drawn: &Arc<Drawn>) -> Option<Counts> {
        let node = self.chosen(drawn)?;
        let made = self.made(drawn);
        let counts = made.counts.filter(|(n, _)| *n == node);
        let (_, counts) = *made
            .counts
            .insert(counts.unwrap_or_else(|| (node, drawn.source.counts(node))));
        Some(counts)
    }
}

/// One thing that is used, in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeRow {
    /// In the whole graph.
    pub to: usize,
    pub name: String,
    pub cycle: bool,
    pub violation: bool,
    /// How it is used, when not in the usual way.
    pub how: Option<&'static str>,
}

/// One node in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRow {
    /// In the whole graph.
    pub unit: usize,
    pub name: String,
    /// "member, used by 3"
    pub detail: String,
    pub cycle: bool,
    pub violation: bool,
    /// How many others have its name.
    pub versions: usize,
    pub uses: Vec<EdgeRow>,
}

/// The nodes of one group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSection {
    pub title: String,
    pub rows: Vec<UnitRow>,
    pub more: usize,
}

/// What is shown, by group, each with what it uses of what is shown.
pub fn list(drawn: &Drawn) -> Vec<GroupSection> {
    let graph = &drawn.source.graph;
    let mut shown: Vec<usize> = drawn.part.of.iter().flatten().copied().collect();
    shown.sort_by(|a, b| {
        let (a, b) = (&graph.nodes[*a], &graph.nodes[*b]);
        let key = |n: &contract::Node| {
            (
                n.group.is_none(),
                n.group.clone(),
                n.name.clone(),
                n.version.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    let seen: HashSet<usize> = shown.iter().copied().collect();
    let mut out: Vec<GroupSection> = Vec::new();
    // The relations of each node that is listed.
    let mut uses: Vec<Vec<usize>> = vec![Vec::new(); graph.nodes.len()];
    for (i, e) in graph.edges.iter().enumerate() {
        let left = drawn.question.without.contains(&e.relation);
        if !left && seen.contains(&e.from) && seen.contains(&e.to) {
            uses[e.from].push(i);
        }
    }
    for n in shown {
        let title = graph.nodes[n].group.as_deref().unwrap_or(UNGROUPED);
        if out.last().is_none_or(|s| s.title != title) {
            out.push(GroupSection {
                title: title.to_owned(),
                rows: Vec::new(),
                more: 0,
            });
        }
        let Some(section) = out.last_mut() else {
            continue;
        };
        match section.rows.len() < MAX_LISTED {
            true => section.rows.push(row(drawn, n, &uses[n])),
            false => section.more += 1,
        }
    }
    out
}

fn row(drawn: &Drawn, n: usize, edges: &[usize]) -> UnitRow {
    let (source, graph) = (&drawn.source, &drawn.source.graph);
    let mut uses: Vec<EdgeRow> = (edges.iter())
        .map(|e| {
            let e = &graph.edges[*e];
            EdgeRow {
                to: e.to,
                name: name(drawn, e.to),
                cycle: source.in_cycle(e.from, e.to),
                violation: source.forbidden.contains(&(e.from, e.to)),
                how: (e.relation != Relation::Uses && e.relation != Relation::Calls)
                    .then(|| e.relation.label()),
            }
        })
        .collect();
    uses.sort_by(|a, b| (!a.violation, !a.cycle, &a.name).cmp(&(!b.violation, !b.cycle, &b.name)));
    uses.dedup_by(|a, b| a.to == b.to && a.how == b.how);
    let several = source.several.iter().find(|(_, all)| all.contains(&n));
    UnitRow {
        unit: n,
        name: name(drawn, n),
        detail: format!(
            "{}, used by {}",
            graph.nodes[n].kind.label(),
            source.near.of_node(n, Way::UsedBy).len()
        ),
        cycle: source.cycle_of[n].is_some(),
        violation: uses.iter().any(|u| u.violation),
        versions: several.map_or(0, |(_, all)| all.len()),
        uses,
    }
}

/// The name of a node of the whole graph, with its version.
pub fn name(drawn: &Drawn, n: usize) -> String {
    let node = &drawn.source.graph.nodes[n];
    match &node.version {
        Some(version) => format!("{} {version}", node.name),
        None => node.name.clone(),
    }
}

fn plural(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        _ if what.ends_with('y') => format!("{n} {}ies", &what[..what.len() - 1]),
        _ => format!("{n} {what}s"),
    }
}

/// A line of the summary above the list and the diagram.
pub fn summary(drawn: &Drawn, report: &BoundaryReport) -> String {
    let source = &drawn.source;
    let (node, edge) = match drawn.question.scope {
        Scope::Workspace { .. } => ("unit", "reference"),
        Scope::Project(_) => ("package", "relation"),
        Scope::Hierarchy | Scope::Injection => ("item", "relation"),
        Scope::Entities(_) => ("entity", "relation"),
        Scope::Components => ("component", "relation"),
    };
    let mut parts = vec![
        plural(source.graph.nodes.len(), node),
        plural(source.graph.edges.len(), edge),
    ];
    if !source.cycles.is_empty() {
        parts.push(plural(source.cycles.len(), "cycle"));
    }
    if matches!(drawn.question.scope, Scope::Workspace { .. }) && !report.violations.is_empty() {
        parts.push(plural(report.violations.len(), "boundary violation"));
    }
    if !source.several.is_empty() {
        let n = source.several.len();
        parts.push(format!("{n} in several versions"));
    }
    let shown: usize = drawn.part.of.iter().map(Vec::len).sum();
    if shown < source.graph.nodes.len() {
        parts.push(format!("{shown} shown"));
    }
    if source.graph.cut {
        parts.push("cut at its limits".into());
    }
    let basis: std::collections::BTreeSet<_> = source.graph.edges.iter().map(|e| e.basis).collect();
    let basis: Vec<&str> = basis.into_iter().map(|b| b.label()).collect();
    match basis.is_empty() {
        true => parts.join(", "),
        false => format!("{} ({})", parts.join(", "), basis.join(" and ")),
    }
}

/// What the person should know of: rules that cannot be read, and what
/// the graph does not tell.
pub fn notes(drawn: &Drawn, report: &BoundaryReport) -> Vec<String> {
    let invalid = report.invalid.iter();
    let mut notes: Vec<String> = match drawn.question.scope {
        Scope::Workspace { .. } => invalid
            .map(|(path, why)| format!("{}: {why}", path.display()))
            .collect(),
        _ => Vec::new(),
    };
    notes.extend(drawn.left_out.clone());
    if drawn.more_ways {
        notes.push("There are more ways than these.".into());
    }
    notes.extend(drawn.source.graph.gaps.iter().cloned());
    notes
}

/// What is told of one node: a line each.
pub fn about(drawn: &Drawn, n: usize, counts: &Counts) -> Vec<String> {
    let (source, node) = (&drawn.source, &drawn.source.graph.nodes[n]);
    let mut lines = vec![match &node.group {
        Some(group) => format!("{} of {group}", node.kind.label()),
        None => node.kind.label().to_owned(),
    }];
    let in_all = |direct: usize, all: usize| match all > direct {
        true => format!("{direct}, and {} through them", all - direct),
        false => direct.to_string(),
    };
    lines.push(format!("Uses {}", in_all(counts.uses, counts.uses_in_all)));
    lines.push(format!(
        "Used by {}",
        in_all(counts.used_by, counts.used_by_in_all)
    ));
    lines.push(format!(
        "{} above the lowest",
        plural(counts.height, "step")
    ));
    if let Some(cycle) = source.cycle_of[n] {
        let others = source.cycles[cycle].iter().filter(|m| **m != n);
        let names: Vec<String> = others.take(5).map(|m| name(drawn, *m)).collect();
        let more = source.cycles[cycle].len().saturating_sub(names.len() + 1);
        let more = match more {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        lines.push(format!("In a cycle with {}{more}", names.join(", ")));
    }
    if let Some((_, all)) = source.several.iter().find(|(_, all)| all.contains(&n)) {
        let versions: Vec<&str> = (all.iter())
            .filter_map(|m| source.graph.nodes[*m].version.as_deref())
            .collect();
        lines.push(format!("Also here as {}", versions.join(", ")));
    }
    let how: std::collections::BTreeSet<Relation> = (source.graph.edges.iter())
        .filter(|e| e.to == n)
        .map(|e| e.relation)
        .collect();
    if !how.is_empty() && !how.contains(&Relation::Uses) && node.kind == NodeKind::Package {
        let how: Vec<&str> = how.iter().map(|r| r.label()).collect();
        lines.push(format!("Nothing but: {}", how.join(", ")));
    }
    lines
}

/// The relations that the whole graph has, for choosing among them.
pub fn relations(drawn: &Drawn) -> Vec<Relation> {
    let all: std::collections::BTreeSet<Relation> = drawn
        .source
        .graph
        .edges
        .iter()
        .map(|e| e.relation)
        .collect();
    all.into_iter().collect()
}

/// The groups of the whole graph with how many nodes each has.
pub fn groups(drawn: &Drawn) -> Vec<(String, usize)> {
    let mut all: std::collections::BTreeMap<&str, usize> = Default::default();
    for group in drawn
        .source
        .graph
        .nodes
        .iter()
        .filter_map(|n| n.group.as_deref())
    {
        *all.entry(group).or_default() += 1;
    }
    all.into_iter().map(|(g, n)| (g.to_owned(), n)).collect()
}

/// A comparison as a title for each kind of change and its lines.
pub fn changes(older: &Older) -> Vec<(String, Vec<String>)> {
    let Some(Ok(found)) = &older.answer else {
        return Vec::new();
    };
    changed(&found.0)
}

/// The same of what was found.
pub fn changed(d: &Difference) -> Vec<(String, Vec<String>)> {
    let named = |n: &contract::Node| match &n.version {
        Some(version) => format!("{} {version}", n.name),
        None => n.name.clone(),
    };
    let edge = |(a, b, how): &(String, String, Relation)| format!("{a} {} {b}", how.label());
    let round = |names: &Vec<String>| names.join(", ");
    let all: [(&str, Vec<String>); 7] = [
        ("New cycles", d.new_cycles.iter().map(round).collect()),
        (
            "Cycles that are gone",
            d.gone_cycles.iter().map(round).collect(),
        ),
        ("New packages", d.new_nodes.iter().map(named).collect()),
        (
            "Packages that are gone",
            d.gone_nodes.iter().map(named).collect(),
        ),
        (
            "Other versions",
            (d.versions.iter())
                .map(|(n, was)| {
                    format!(
                        "{}: {was}, now {}",
                        n.name,
                        n.version.as_deref().unwrap_or("?")
                    )
                })
                .collect(),
        ),
        ("New relations", d.new_edges.iter().map(edge).collect()),
        (
            "Relations that are gone",
            d.gone_edges.iter().map(edge).collect(),
        ),
    ];
    (all.into_iter())
        .filter(|(_, lines)| !lines.is_empty())
        .map(|(title, mut lines)| {
            let count = lines.len();
            if count > MAX_CHANGES {
                lines.truncate(MAX_CHANGES);
                lines.push(format!("{} more", count - MAX_CHANGES));
            }
            (format!("{title} ({count})"), lines)
        })
        .collect()
}
