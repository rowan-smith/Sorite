//! Graphs of what depends on what (`sorite.architecture`, P4E-002): the
//! host's side. What the project model, a project's dependency graph or
//! the open hierarchy already say is put into the one form of
//! [`ide_contracts::graph`]; `ide-architecture` works the rest out of it
//! on a background lane.
//!
//! Nothing is discovered here, and nothing is run, fetched or resolved.
//! Nothing happens either while no window asks: [`Ide::draw_architecture`]
//! is called by whoever shows a graph, and a question that was answered
//! for the same facts is not asked again. The boundary rules stay in
//! [`super::architecture`] and are checked whether or not this extension
//! is on.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_architecture::compare::{Difference, compare};
use ide_architecture::export::{Format, holds, write};
use ide_architecture::fold::{Part, part};
use ide_architecture::layout::{Layout, layout};
use ide_architecture::walk::{Counts, Neighbours, Way, counts, several_versions};
use ide_contracts::graph::{Basis, Edge, Graph, Node, NodeKind, Relation};
use ide_languages::dependencies::{DependencyGraph, DependencyKind, DependencySource, FileRole};
use ide_languages::migrations::{Cardinality, Model};
use ide_languages::provider::{LanguageProvider, ProjectDescriptor};

use super::architecture::{ArchGraph, BoundaryReport, UnitKind};
use super::{Ide, IdeEvent, Job, Notice, Outcome, PendingJob};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::components::{By, Known, What};
use crate::dependencies::{DependencyView, Facts, Origin, ReadState};
use crate::documents::DocumentId;
use crate::extensions::settings::SettingData;
use crate::injection::{Wired, position_of};
use crate::semantics::{Children, Hierarchy, HierarchyTree, TreeStatus};

/// What the workbench shows of an answer.
pub use ide_architecture as tools;
pub use ide_contracts::graph as contract;

pub const EXTENSION: &str = "sorite.architecture";
/// Shows the packages of the project of the active file.
pub const SHOW_PACKAGES: &str = "sorite.architecture.showDependencyGraph";
/// Nodes that are drawn at once unless the setting says otherwise.
pub const MAX_DRAWN: usize = 2_000;
/// Projects whose files are read at the same time.
const READ_AT_ONCE: usize = 4;
/// Ways that are listed between two nodes.
pub const MAX_WAYS: usize = 20;

/// What a graph is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The projects and members of the workspace, and with `packages`
    /// those that they use directly.
    Workspace { packages: bool },
    /// The packages of one project, directly used or not.
    Project(String),
    /// What the open call or type hierarchy has found so far.
    Hierarchy,
    /// Who asks for what in the project whose injection was read last.
    Injection,
    /// What is stored: the entities of a context, counted as in
    /// [`crate::migrations::Found::sets`] (P4E-015).
    Entities(usize),
    /// Which component uses which in the project that was read last
    /// (P4E-031).
    Components,
}

/// Only what is near one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    /// The key of the node.
    pub key: String,
    /// Follow what it uses.
    pub uses: bool,
    /// Follow what uses it.
    pub used_by: bool,
    pub steps: usize,
}

/// What a person wants to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub scope: Scope,
    /// Names, groups and kinds that contain this, whatever the case.
    pub filter: String,
    /// Only what is in a cycle, breaks a rule or is there in several
    /// versions.
    pub problems_only: bool,
    /// Relations that are left out, also on the way to others.
    pub without: BTreeSet<Relation>,
    /// Without packages from outside.
    pub own_only: bool,
    pub focus: Option<Focus>,
    /// Only the ways from one key to the other.
    pub between: Option<(String, String)>,
    /// Groups that are shown as one.
    pub folded: BTreeSet<String>,
}

impl Question {
    pub fn new(scope: Scope) -> Self {
        Self {
            scope,
            filter: String::new(),
            problems_only: false,
            without: BTreeSet::new(),
            own_only: false,
            focus: None,
            between: None,
            folded: BTreeSet::new(),
        }
    }
}

/// Where a node comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    Unit(usize),
    Package(usize),
    Item(usize),
}

/// The facts that a graph was made of.
#[derive(Debug, Clone)]
pub(crate) enum Made {
    Units(Arc<ArchGraph>, Arc<BoundaryReport>),
    Packages(Arc<DependencyView>),
    Items(Arc<HierarchyTree>),
    Wired(Arc<Wired>),
    /// A model and the file that says it.
    Entities(PathBuf, Arc<Model>),
    Shown(Arc<Known>),
}

impl Made {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Units(a, r), Self::Units(b, s)) => Arc::ptr_eq(a, b) && Arc::ptr_eq(r, s),
            (Self::Packages(a), Self::Packages(b)) => Arc::ptr_eq(a, b),
            (Self::Items(a), Self::Items(b)) => Arc::ptr_eq(a, b),
            (Self::Wired(a), Self::Wired(b)) => Arc::ptr_eq(a, b),
            (Self::Entities(_, a), Self::Entities(_, b)) => Arc::ptr_eq(a, b),
            (Self::Shown(a), Self::Shown(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// A whole graph and what was worked out of it.
#[derive(Debug)]
pub struct Source {
    pub graph: Graph,
    made: Made,
    from: Vec<Stands>,
    /// For each relation what it was made of.
    edges: Vec<usize>,
    pub near: Neighbours,
    pub heights: Vec<usize>,
    pub cycles: Vec<Vec<usize>>,
    /// The cycle that each node is in.
    pub cycle_of: Vec<Option<usize>>,
    /// From and to of the relations that a rule forbids.
    pub forbidden: HashSet<(usize, usize)>,
    /// Names with several versions, and the nodes.
    pub several: Vec<(String, Vec<usize>)>,
}

impl Source {
    pub fn counts(&self, node: usize) -> Counts {
        counts(&self.near, &self.heights, node)
    }

    pub fn in_cycle(&self, a: usize, b: usize) -> bool {
        self.cycle_of[a].is_some() && self.cycle_of[a] == self.cycle_of[b]
    }

    fn new(made: Made, graph: Graph, from: Vec<Stands>, edges: Vec<usize>) -> Self {
        let near = Neighbours::new(&graph);
        let cycles = near.cycles();
        let mut cycle_of = vec![None; graph.nodes.len()];
        for (i, cycle) in cycles.iter().enumerate() {
            for &n in cycle {
                cycle_of[n] = Some(i);
            }
        }
        let mut forbidden = HashSet::new();
        if let Made::Units(_, report) = &made {
            let names: HashMap<&str, usize> = (graph.nodes.iter().enumerate())
                .map(|(i, n)| (n.name.as_str(), i))
                .collect();
            for v in &report.violations {
                let ends = (names.get(v.from.as_str()), names.get(v.to.as_str()));
                if let (Some(&a), Some(&b)) = ends {
                    forbidden.insert((a, b));
                }
            }
        }
        Self {
            heights: near.heights(&cycles),
            several: several_versions(&graph),
            graph,
            made,
            from,
            edges,
            near,
            cycles,
            cycle_of,
            forbidden,
        }
    }
}

/// An answer: what is shown, and where.
#[derive(Debug)]
pub struct Drawn {
    pub question: Question,
    pub source: Arc<Source>,
    pub part: Part,
    pub layout: Layout,
    /// The ways that were asked for, by the nodes of the whole graph, and
    /// whether there may be more.
    pub ways: Vec<Vec<usize>>,
    pub more_ways: bool,
    /// Why not all that was asked for is shown.
    pub left_out: Option<String>,
    /// The limit that it was drawn with.
    most: usize,
}

impl Drawn {
    /// The node of the part that shows one of the whole graph.
    pub fn shown(&self, node: usize) -> Option<usize> {
        self.part.of.iter().position(|of| of.contains(&node))
    }
}

/// Where an answer stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Standing {
    /// Nothing was asked, or the answer is there.
    #[default]
    Idle,
    Working,
    /// There is nothing to draw, and why.
    Nothing(String),
}

/// What is different, and what could not be told.
pub type Compared = (Difference, Vec<String>);

/// What changed in the packages of a project since a revision.
#[derive(Debug, Clone)]
pub struct Older {
    pub project: String,
    pub revision: String,
    /// What is different, and what could not be told.
    pub answer: Option<Result<Arc<Compared>, String>>,
    /// The graph as it is now that was compared.
    with: Option<Arc<DependencyView>>,
}

pub(crate) enum Work {
    Draw {
        made: Made,
        /// What was worked out of the same facts before.
        known: Option<Arc<Source>>,
        question: Question,
        most: usize,
        stop: Arc<AtomicBool>,
    },
    Compare {
        now: Arc<DependencyView>,
        project: Box<ProjectDescriptor>,
        provider: Arc<dyn LanguageProvider>,
        reader: crate::vcs::diff::RevisionReader,
        revision: String,
    },
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Work")
    }
}

#[derive(Debug)]
pub(crate) enum Done {
    /// `None` when it was told to stop.
    Drawn(Option<Box<Drawn>>),
    Compared(Result<Arc<(Difference, Vec<String>)>, String>),
}

fn relation(kind: DependencyKind) -> Relation {
    match kind {
        DependencyKind::Normal => Relation::Uses,
        DependencyKind::Dev => Relation::Development,
        DependencyKind::Build => Relation::Build,
        DependencyKind::Optional => Relation::Optional,
        DependencyKind::Peer => Relation::Provided,
    }
}

fn basis(facts: Facts) -> Basis {
    match facts {
        Facts::Declared => Basis::Declared,
        Facts::Locked => Basis::Locked,
        Facts::Resolved => Basis::Resolved,
    }
}

/// Keys that are there twice get a number.
fn apart(nodes: &mut [Node]) {
    let mut met: HashMap<String, usize> = HashMap::new();
    for node in nodes {
        let times = met.entry(node.key.clone()).or_default();
        *times += 1;
        if *times > 1 {
            node.key = format!("{} #{times}", node.key);
        }
    }
}

fn of_units(units: &ArchGraph) -> (Graph, Vec<Stands>, Vec<usize>) {
    let node = |u: &super::architecture::Unit| {
        let project = u.project.as_deref().unwrap_or_default();
        let (kind, key) = match u.kind {
            UnitKind::Project => (NodeKind::Project, format!("project:{project}")),
            UnitKind::Member => (NodeKind::Member, format!("member:{project}:{}", u.name)),
            UnitKind::Package => (NodeKind::Package, format!("package:{}", u.name)),
        };
        Node {
            key,
            name: u.name.clone(),
            kind,
            group: u.group.clone(),
            version: None,
        }
    };
    let mut graph = Graph {
        nodes: units.units.iter().map(node).collect(),
        cut: units.truncated,
        ..Graph::default()
    };
    apart(&mut graph.nodes);
    graph.edges = (units.edges.iter())
        .map(|&(from, to)| Edge {
            from,
            to,
            ..Edge::default()
        })
        .collect();
    if units.packages_unread > 0 {
        graph.gaps.push(format!(
            "The packages of {} projects are not known, or not yet.",
            units.packages_unread
        ));
    }
    let from = (0..graph.nodes.len()).map(Stands::Unit).collect();
    let edges = (0..graph.edges.len()).collect();
    (graph, from, edges)
}

/// Names that are there in several versions.
fn several_names(graph: &DependencyGraph) -> HashSet<String> {
    let mut met = HashSet::new();
    let again = |name: &&String| !met.insert((*name).clone());
    let names = graph.packages.iter().map(|p| &p.name);
    names.filter(again).cloned().collect()
}

/// The packages of a project. A package is known again by its name, and
/// one of `several` by its name and version.
fn of_packages(view: &DependencyGraph, several: &HashSet<String>) -> Graph {
    let node = |p: &ide_languages::dependencies::Package| {
        let version = p.version.as_deref();
        let key = match several.contains(&p.name) {
            true => format!("{} {}", p.name, version.unwrap_or_default()),
            false => p.name.clone(),
        };
        Node {
            key,
            name: p.name.clone(),
            kind: match p.origin {
                Origin::Member => NodeKind::Member,
                _ => NodeKind::Package,
            },
            group: family(&p.name),
            version: p.version.clone(),
        }
    };
    let mut graph = Graph {
        nodes: view.packages.iter().map(node).collect(),
        cut: view.truncated,
        gaps: view.notes.clone(),
        ..Graph::default()
    };
    apart(&mut graph.nodes);
    let found = basis(view.facts);
    graph.edges = (view.edges.iter())
        .map(|e| Edge {
            from: e.from,
            to: e.to,
            relation: relation(e.kind),
            basis: found,
            asked: e.requested.clone(),
        })
        .collect();
    match view.missing.as_slice() {
        [] => {}
        [one] => graph
            .gaps
            .push(format!("{} could not be matched: {}", one.name, one.reason)),
        many => graph.gaps.push(format!(
            "{} requirements could not be matched to a package, such as {}: {}",
            many.len(),
            many[0].name,
            many[0].reason
        )),
    }
    let indirect = view.edges.iter().filter(|e| e.indirect).count();
    if indirect > 0 {
        graph.gaps.push(format!(
            "For {indirect} relations it is known that they are there, and not through what."
        ));
    }
    if view.facts == Facts::Declared && !view.packages.is_empty() {
        graph.gaps.push(
            "No lock file was read: only what the manifests ask for is shown, and not what that needs in turn."
                .into(),
        );
    }
    graph
}

/// The family that a name itself says it belongs to: an npm scope, a Maven
/// group. Nothing is guessed from a common beginning.
fn family(name: &str) -> Option<String> {
    if let Some(scope) = name.strip_prefix('@') {
        return scope.split_once('/').map(|(s, _)| format!("@{s}"));
    }
    name.split_once(':').map(|(group, _)| group.to_owned())
}

/// The items of a hierarchy, each once however often the tree has it.
fn of_items(tree: &HierarchyTree) -> (Graph, Vec<Stands>, Vec<usize>) {
    let (mut graph, mut from, mut edges) = (Graph::default(), Vec::new(), Vec::new());
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut of = Vec::with_capacity(tree.nodes.len());
    let types = matches!(tree.kind, Hierarchy::Supertypes | Hierarchy::Subtypes);
    for (i, item) in tree.nodes.iter().enumerate() {
        let p = item.position;
        let key = format!("{}:{}:{}:{}", item.uri, p.line, p.character, item.name);
        let n = *at.entry(key.clone()).or_insert_with(|| {
            let file = item.path.as_deref().and_then(|p| p.file_name());
            graph.nodes.push(Node {
                key,
                name: item.name.clone(),
                kind: match types {
                    true => NodeKind::Type,
                    false => NodeKind::Function,
                },
                group: file.map(|f| f.to_string_lossy().into_owned()),
                version: None,
            });
            from.push(Stands::Item(i));
            graph.nodes.len() - 1
        });
        of.push(n);
        let Some(parent) = item.parent.map(|p| of[p]) else {
            continue;
        };
        // The tree goes down from who is called, or from the subtype.
        let (a, b) = match tree.kind {
            Hierarchy::IncomingCalls | Hierarchy::Subtypes => (n, parent),
            Hierarchy::OutgoingCalls | Hierarchy::Supertypes => (parent, n),
        };
        if !(graph.edges.iter()).any(|e| (e.from, e.to) == (a, b)) {
            graph.edges.push(Edge {
                from: a,
                to: b,
                relation: match types {
                    true => Relation::Extends,
                    false => Relation::Calls,
                },
                basis: Basis::Resolved,
                asked: None,
            });
            edges.push(i);
        }
    }
    let open = (tree.nodes.iter())
        .filter(|n| n.expandable() && !matches!(n.children, Children::Ready(_)))
        .count();
    if open > 0 {
        graph.gaps.push(format!(
            "{open} items were not asked for more. Open them in the Hierarchy window to see what is behind them."
        ));
    }
    graph.gaps.extend(tree.context.clone());
    graph.cut = tree.full || tree.nodes.iter().any(|n| n.cut);
    (graph, from, edges)
}

/// What is stored, and how one holds the key of another.
fn of_entities(model: &Model) -> (Graph, Vec<Stands>, Vec<usize>) {
    let mut graph = Graph::default();
    let mut lines = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for entity in &model.entities {
        at.insert(&entity.name, graph.nodes.len());
        graph.nodes.push(Node {
            key: entity.name.clone(),
            name: entity.short().to_owned(),
            kind: NodeKind::Entity,
            group: (entity.table.as_ref().or(entity.view.as_ref())).cloned(),
            version: None,
        });
    }
    for (from, entity) in model.entities.iter().enumerate() {
        let owner = entity
            .owner
            .iter()
            .map(|o| (o, Relation::PartOf, entity.line));
        let base = entity
            .base
            .iter()
            .map(|b| (b, Relation::Extends, entity.line));
        // What is owned says its owner twice.
        let others = (entity.relations.iter())
            .filter(|r| entity.owner.as_ref() != Some(&r.to))
            .map(|r| {
                let how = match r.cardinality {
                    Cardinality::ManyToOne => Relation::ManyToOne,
                    Cardinality::OneToOne => Relation::OneToOne,
                };
                (&r.to, how, r.line)
            });
        for (to, relation, line) in owner.chain(base).chain(others) {
            let Some(to) = at.get(to.as_str()) else {
                continue;
            };
            graph.edges.push(Edge {
                from,
                to: *to,
                relation,
                basis: Basis::Resolved,
                asked: None,
            });
            lines.push(line as usize);
        }
    }
    graph.gaps.push(
        "This is the model as the last migration wrote it down. What changed in the source since is not in it."
            .into(),
    );
    graph.cut = model.truncated;
    let from = (0..graph.nodes.len()).map(Stands::Item).collect();
    (graph, from, lines)
}

/// Which component uses which. What is only there to try others out is left
/// out.
fn of_components(known: &Known) -> (Graph, Vec<Stands>, Vec<usize>) {
    let all = &known.all;
    let mut graph = Graph::default();
    let (mut from, mut edges) = (Vec::new(), Vec::new());
    let mut at: HashMap<usize, usize> = HashMap::new();
    for (n, item) in all.items.iter().enumerate().filter(|(_, i)| !i.trial) {
        let file = &all.files[item.file];
        at.insert(n, graph.nodes.len());
        from.push(Stands::Item(n));
        graph.nodes.push(Node {
            key: known.key_of(n).unwrap_or_default(),
            name: item.name.clone(),
            kind: NodeKind::Component,
            group: file.rsplit_once('/').map(|(folder, _)| folder.to_owned()),
            version: None,
        });
    }
    let mut seen = HashSet::new();
    for (n, used) in all.uses.iter().enumerate() {
        let (By::Item(a), What::Item(b)) = (used.by, &used.what) else {
            continue;
        };
        let (Some(a), Some(b)) = (at.get(&a), at.get(b)) else {
            continue;
        };
        if seen.insert((*a, *b)) {
            graph.edges.push(Edge {
                from: *a,
                to: *b,
                relation: Relation::Uses,
                basis: Basis::Declared,
                asked: None,
            });
            edges.push(n);
        }
    }
    graph
        .gaps
        .push("This is what the source says. What the program shows depends on its data.".into());
    graph.gaps.extend(all.gaps.iter().cloned());
    (graph, from, edges)
}

fn source(made: Made) -> Source {
    let (graph, from, edges) = match &made {
        Made::Units(units, _) => of_units(units),
        Made::Packages(view) => {
            let graph = of_packages(&view.graph, &several_names(&view.graph));
            let from = (0..graph.nodes.len()).map(Stands::Package).collect();
            let edges = (0..graph.edges.len()).collect();
            (graph, from, edges)
        }
        Made::Items(tree) => of_items(tree),
        Made::Wired(wired) => {
            let (graph, edges) = wired.all.graph();
            let from = (0..graph.nodes.len()).map(Stands::Item).collect();
            (graph, from, edges)
        }
        Made::Entities(_, model) => of_entities(model),
        Made::Shown(known) => of_components(known),
    };
    Source::new(made, graph, from, edges)
}

fn line_start(line: u32) -> ide_text::Utf16Position {
    ide_text::Utf16Position { line, character: 0 }
}

/// What is shown of `source` for `question`.
fn draw(
    source: Arc<Source>,
    question: Question,
    most: usize,
    stop: &dyn Fn() -> bool,
) -> Option<Drawn> {
    let graph = &source.graph;
    let outside = |n: usize| graph.nodes[n].kind == NodeKind::Package;
    let asked = |n: usize| !(question.own_only && outside(n));
    // Without what is left out, in the whole graph: a way through a
    // relation that is not shown is none.
    let near = match question.without.is_empty() && !question.own_only {
        true => source.near.clone(),
        false => Neighbours::of(
            graph.nodes.len(),
            (graph.edges.iter())
                .filter(|e| !question.without.contains(&e.relation))
                .filter(|e| asked(e.from) && asked(e.to))
                .map(|e| (e.from, e.to)),
        ),
    };
    let mut keep: BTreeSet<usize> = (0..graph.nodes.len()).filter(|n| asked(*n)).collect();
    let mut left_out = None;
    let (mut ways, mut more_ways) = (Vec::new(), false);
    if let Some((a, b)) = &question.between {
        if let (Some(a), Some(b)) = (graph.find(a), graph.find(b)) {
            (ways, more_ways) = near.paths(a, b, MAX_WAYS);
            keep = ways.iter().flatten().copied().collect();
            if ways.is_empty() {
                left_out = Some(format!(
                    "{} does not use {}, directly or through others.",
                    graph.nodes[a].name, graph.nodes[b].name
                ));
            }
        } else {
            keep.clear();
        }
    } else if let Some(focus) = &question.focus {
        keep.clear();
        if let Some(n) = graph.find(&focus.key) {
            keep.insert(n);
            for (follow, way) in [(focus.uses, Way::Uses), (focus.used_by, Way::UsedBy)] {
                if follow {
                    keep.extend(near.reach(&[n], way, focus.steps).into_keys());
                }
            }
        }
    }
    let words = question.filter.trim().to_lowercase();
    if !words.is_empty() {
        keep.retain(|n| {
            let node = &graph.nodes[*n];
            let has = |text: &str| text.to_lowercase().contains(&words);
            has(&node.name) || node.group.as_deref().is_some_and(has) || has(node.kind.label())
        });
    }
    if question.problems_only {
        let mut with: HashSet<usize> = source.cycles.iter().flatten().copied().collect();
        with.extend(source.forbidden.iter().flat_map(|(a, b)| [*a, *b]));
        with.extend(source.several.iter().flat_map(|(_, n)| n));
        keep.retain(|n| with.contains(n));
    }
    // More than can be looked at: what is closest to the own projects, as
    // many whole steps as fit.
    if keep.len() > most {
        let all = keep.len();
        let mut start: Vec<usize> = keep.iter().copied().filter(|n| !outside(*n)).collect();
        if start.is_empty() || start.len() > most {
            start = keep.iter().copied().take(1).collect();
        }
        let steps = near.reach(&start, Way::Uses, usize::MAX);
        let mut wanted = 0;
        let mut fits: BTreeSet<usize> = start.iter().copied().collect();
        loop {
            let next = steps.iter().filter(|(_, s)| **s <= wanted + 1);
            let next: BTreeSet<usize> =
                next.map(|(n, _)| *n).filter(|n| keep.contains(n)).collect();
            if next.len() > most || next.len() <= fits.len() {
                break;
            }
            (fits, wanted) = (next, wanted + 1);
        }
        left_out = Some(format!(
            "{} of {all} are shown: what is at most {wanted} steps from your own. Filter, or show what is near one of them, to see others.",
            fits.len()
        ));
        keep = fits;
    }
    if stop() {
        return None;
    }
    let mut shown = part(graph, &keep, &question.folded);
    shown
        .graph
        .edges
        .retain(|e| !question.without.contains(&e.relation));
    if question.between.is_some() {
        // Only what is on one of the ways.
        let on: HashSet<(usize, usize)> = (ways.iter())
            .flat_map(|w| w.windows(2).map(|p| (p[0], p[1])))
            .collect();
        let of = &shown.of;
        shown.graph.edges.retain(|e| {
            let pairs = of[e.from].iter();
            pairs
                .flat_map(|a| of[e.to].iter().map(move |b| (*a, *b)))
                .any(|p| on.contains(&p))
        });
    }
    let layout = layout(&shown.graph, stop)?;
    Some(Drawn {
        question,
        source,
        part: shown,
        layout,
        ways,
        more_ways,
        left_out,
        most,
    })
}

/// The packages of the project as the files of a revision say, from those
/// files that it has now.
fn packages_at(
    now: &DependencyView,
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    reader: &crate::vcs::diff::RevisionReader,
    revision: &str,
) -> Result<(DependencyGraph, Vec<String>), String> {
    let mut gaps = Vec::new();
    let mut texts: Vec<(String, FileRole, String)> = Vec::new();
    for (path, role) in &now.files {
        let Ok(file) = path.strip_prefix(&project.root) else {
            continue;
        };
        let file = file.to_string_lossy().replace('\\', "/");
        match reader.read(path, revision) {
            Some(text) if text.len() <= ide_languages::dependencies::MAX_DEPENDENCY_FILE => {
                texts.push((file, *role, text));
            }
            Some(_) => gaps.push(format!("{file} is too large in {revision}.")),
            None => gaps.push(format!("{file} is not in {revision}.")),
        }
    }
    if texts.is_empty() {
        return Err(format!(
            "None of the files that name the dependencies are in {revision}."
        ));
    }
    gaps.push("Manifests that were removed since are not read.".into());
    let sources: Vec<DependencySource<'_>> = (texts.iter())
        .map(|(path, role, text)| DependencySource {
            path,
            role: *role,
            text,
        })
        .collect();
    let graph = crate::dependencies::guarded(|| provider.read_dependencies(project, &sources))?;
    Ok((graph, gaps))
}

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Self::Draw {
                made,
                known,
                question,
                most,
                stop,
            } => {
                let stop = || stop.load(Ordering::Relaxed);
                if stop() {
                    return Done::Drawn(None);
                }
                let source = known.unwrap_or_else(|| Arc::new(source(made)));
                Done::Drawn(draw(source, question, most, &stop).map(Box::new))
            }
            Self::Compare {
                now,
                project,
                provider,
                reader,
                revision,
            } => {
                let old = packages_at(&now, &project, provider.as_ref(), &reader, &revision);
                Done::Compared(old.map(|(old, gaps)| {
                    let mut several = several_names(&old);
                    several.extend(several_names(&now.graph));
                    let (a, b) = (
                        of_packages(&old, &several),
                        of_packages(&now.graph, &several),
                    );
                    Arc::new((compare(&a, &b), gaps))
                }))
            }
        }
    }
}

/// What is asked and answered. Empty while nothing shows a graph.
#[derive(Debug, Default)]
pub(crate) struct Graphs {
    on: bool,
    drawn: Option<Arc<Drawn>>,
    /// The units of the workspace, kept as long as they are the same.
    units: Option<UnitsOf>,
    /// The hierarchy as it was last drawn.
    items: Option<Arc<HierarchyTree>>,
    running: Option<(Question, Made, Arc<AtomicBool>)>,
    /// A comparison is worked on.
    comparing: bool,
    standing: Standing,
    older: Option<Older>,
    wants_repository: bool,
}

#[derive(Debug)]
struct UnitsOf {
    generation: u64,
    packages: bool,
    report: Arc<BoundaryReport>,
    /// The dependency graphs that the packages come from.
    views: Vec<Option<Arc<DependencyView>>>,
    graph: Arc<ArchGraph>,
}

impl Ide {
    /// Whether graphs are drawn at all.
    pub fn architecture_on(&self) -> bool {
        (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled())
    }

    /// Register the command for the packages of a project while the
    /// extension is on, and forget everything when it goes.
    pub(crate) fn architecture_sync(&mut self) {
        let want = self.architecture_on();
        if want == self.graphs.on {
            return;
        }
        self.close_architecture();
        self.graphs.on = want;
        let (id, owner) = (SHOW_PACKAGES, EXTENSION);
        if want {
            let show = CommandDescriptor::frontend(owner, id, "Show Dependency Graph", "View", &[]);
            for err in self.register_commands([show]) {
                debug_assert!(false, "Architecture command: {err}");
            }
        } else {
            self.unregister_command(id, &CommandSource::Frontend(owner.into()));
        }
    }

    /// How many nodes are drawn at once.
    fn architecture_most(&self) -> usize {
        match (self.extension_setting(EXTENSION, "nodes", None)).map(|s| s.value) {
            Some(SettingData::Integer(n)) => usize::try_from(n).unwrap_or(MAX_DRAWN),
            _ => MAX_DRAWN,
        }
    }

    /// Read the files of projects whose packages nobody asked for yet, a
    /// few at a time. Runs nothing.
    fn read_some_packages(&mut self) {
        let projects = self.dependency_projects();
        let reading = projects.iter().filter(|p| p.state == ReadState::Reading);
        let room = READ_AT_ONCE.saturating_sub(reading.count());
        let unread = projects.iter().filter(|p| p.state == ReadState::NotRead);
        let next: Vec<String> = unread.take(room).map(|p| p.id.clone()).collect();
        for id in next {
            // It stays unread, and the graph says so.
            let _ = self.request_dependencies(&id);
        }
    }

    /// The facts of a question, or why there are none.
    fn architecture_facts(&mut self, scope: &Scope) -> Result<Made, Standing> {
        let nothing = |why: &str| Standing::Nothing(why.to_owned());
        match scope {
            Scope::Workspace { packages } => {
                if *packages {
                    self.read_some_packages();
                }
                let report = self.boundary_report();
                let model = self.project_model();
                let generation = model.generation;
                let views: Vec<Option<Arc<DependencyView>>> = match packages {
                    true => {
                        let ids = model.projects.iter().map(|p| p.id().to_owned());
                        let ids: Vec<String> = ids.collect();
                        ids.iter().map(|id| self.dependency_graph(id)).collect()
                    }
                    false => Vec::new(),
                };
                let same = |a: &[Option<Arc<DependencyView>>]| {
                    a.len() == views.len()
                        && a.iter().zip(&views).all(|(a, b)| match (a, b) {
                            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                            (None, None) => true,
                            _ => false,
                        })
                };
                let known = self.graphs.units.as_ref().filter(|u| {
                    u.generation == generation
                        && u.packages == *packages
                        && Arc::ptr_eq(&u.report, &report)
                        && same(&u.views)
                });
                let graph = match known {
                    Some(u) => Arc::clone(&u.graph),
                    None => {
                        let graph = Arc::new(self.architecture_graph(*packages));
                        self.graphs.units = Some(UnitsOf {
                            generation,
                            packages: *packages,
                            report: Arc::clone(&report),
                            views,
                            graph: Arc::clone(&graph),
                        });
                        graph
                    }
                };
                match graph.units.is_empty() {
                    true => Err(nothing("No projects were found in the open folders.")),
                    false => Ok(Made::Units(graph, report)),
                }
            }
            Scope::Project(id) => {
                if let Some(view) = self.dependency_graph(id) {
                    return Ok(Made::Packages(view));
                }
                let project = self.dependency_projects().into_iter().find(|p| p.id == *id);
                match project.map(|p| p.state) {
                    // Reads the files of the project and runs nothing.
                    Some(ReadState::NotRead) => match self.request_dependencies(id) {
                        Ok(()) => Err(Standing::Working),
                        Err(why) => Err(Standing::Nothing(why)),
                    },
                    Some(ReadState::Reading) => Err(Standing::Working),
                    Some(ReadState::Failed(why)) => Err(Standing::Nothing(format!(
                        "The packages of this project cannot be shown: {why}"
                    ))),
                    Some(ReadState::Ready) | None => {
                        Err(nothing("Nothing is known of the packages of this project."))
                    }
                }
            }
            Scope::Hierarchy => match self.hierarchy() {
                Some(tree) => match &tree.status {
                    TreeStatus::Preparing => Err(Standing::Working),
                    TreeStatus::Failed(why) => Err(Standing::Nothing(why.clone())),
                    TreeStatus::Ready => {
                        let known = self.graphs.items.as_ref();
                        // A new tree begins with its version again.
                        let same = known.filter(|k| {
                            k.version == tree.version
                                && k.kind == tree.kind
                                && k.nodes.len() == tree.nodes.len()
                                && k.nodes.first() == tree.nodes.first()
                        });
                        let tree = same.map_or_else(|| Arc::new(tree.clone()), Arc::clone);
                        self.graphs.items = Some(Arc::clone(&tree));
                        Ok(Made::Items(tree))
                    }
                },
                None => Err(nothing(
                    "No hierarchy is open. Show the callers, the callees or the types of something in the editor.",
                )),
            },
            Scope::Injection => match self.injection() {
                Some(wired) => Ok(Made::Wired(Arc::clone(wired))),
                None if self.injection_is_read() => Err(Standing::Working),
                None => Err(nothing(
                    "No injection was read. Run Show Dependency Injection in a file of the project.",
                )),
            },
            Scope::Components => match self.components() {
                Some(known) => Ok(Made::Shown(Arc::clone(known))),
                None if self.components_are_read() => Err(Standing::Working),
                None => Err(nothing(
                    "No components were read. Run Show Components in a file of the project.",
                )),
            },
            Scope::Entities(set) => {
                let found = self.migrations().map(|(found, _)| found);
                match found.and_then(|f| f.sets.get(*set)?.model.as_ref()) {
                    Some((path, model)) => Ok(Made::Entities(path.clone(), Arc::clone(model))),
                    None if self.reading_migrations() => Err(Standing::Working),
                    None => Err(nothing(
                        "No model was read. Run Show Migrations, and choose Diagram there.",
                    )),
                }
            }
        }
    }

    /// Have `question` answered for the facts of this moment. Called for
    /// each frame that shows a graph: it does nothing when the answer is
    /// there or is worked on already.
    pub fn draw_architecture(&mut self, question: &Question) {
        if !self.graphs.on {
            return;
        }
        let made = match self.architecture_facts(&question.scope) {
            Ok(made) => made,
            Err(standing) => {
                let other = self.graphs.drawn.as_ref();
                if other.is_some_and(|d| d.question.scope != question.scope)
                    || matches!(standing, Standing::Nothing(_))
                {
                    self.graphs.drawn = None;
                }
                self.graphs.standing = standing;
                return;
            }
        };
        let most = self.architecture_most();
        let answered = self.graphs.drawn.as_ref().filter(|d| d.most == most);
        if answered.is_some_and(|d| d.question == *question && d.source.made.same(&made)) {
            if let Some((_, _, stop)) = &self.graphs.running {
                stop.store(true, Ordering::Relaxed);
            }
            self.graphs.standing = Standing::Idle;
            return;
        }
        self.graphs.standing = Standing::Working;
        if let Some((q, m, stop)) = &self.graphs.running {
            // What is worked on is given up for what is asked now.
            if q != question || !m.same(&made) {
                stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        let known = (self.graphs.drawn.as_ref())
            .filter(|d| d.source.made.same(&made))
            .map(|d| Arc::clone(&d.source));
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work::Draw {
            made: made.clone(),
            known,
            question: question.clone(),
            most,
            stop: Arc::clone(&stop),
        };
        // When the lanes are full the next frame asks again.
        if let Ok(ticket) = self.background.submit(Job::Graph(Box::new(work))) {
            self.jobs.insert(ticket, PendingJob::Graph);
            self.graphs.running = Some((question.clone(), made, stop));
        }
    }

    /// The newest answer. It can be one to an earlier question while the
    /// next is worked on.
    pub fn drawn_architecture(&self) -> Option<&Arc<Drawn>> {
        self.graphs.drawn.as_ref()
    }

    /// Whether somebody looks at a graph.
    pub fn architecture_shown(&self) -> bool {
        self.graphs.drawn.is_some() || self.graphs.standing != Standing::Idle
    }

    pub fn architecture_standing(&self) -> &Standing {
        &self.graphs.standing
    }

    /// Nothing shows a graph any more: forget all of it.
    pub fn close_architecture(&mut self) {
        if let Some((_, _, stop)) = &self.graphs.running {
            stop.store(true, Ordering::Relaxed);
        }
        let running = self.graphs.running.take();
        let (on, comparing) = (self.graphs.on, self.graphs.comparing);
        self.graphs = Graphs {
            on,
            running,
            comparing,
            ..Graphs::default()
        };
    }

    pub(super) fn finish_graph(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Graph(done) => match *done {
                Done::Drawn(drawn) => {
                    self.graphs.running = None;
                    if let Some(drawn) = drawn.filter(|_| self.graphs.on) {
                        self.graphs.drawn = Some(Arc::new(*drawn));
                    }
                }
                Done::Compared(answer) => {
                    self.graphs.comparing = false;
                    if let Some(older) = &mut self.graphs.older {
                        // Another was asked for in the meantime.
                        match older.with.is_some() {
                            true => older.answer = Some(answer),
                            false => self.compare_older(),
                        }
                    }
                }
            },
            // The worker failed: nothing is worked on.
            _ => {
                self.graphs.running = None;
                self.graphs.comparing = false;
            }
        }
    }

    /// Compare the packages of `project` with those that its files named
    /// at `revision`. Reads version control and runs no tool of the
    /// project.
    pub fn compare_architecture(&mut self, project: &str, revision: &str) {
        if !self.graphs.on {
            return;
        }
        self.vcs_activate();
        self.graphs.older = Some(Older {
            project: project.to_owned(),
            revision: revision.to_owned(),
            answer: None,
            with: None,
        });
        self.compare_older();
    }

    fn compare_older(&mut self) {
        self.graphs.wants_repository = false;
        let Some(older) = self.graphs.older.clone() else {
            return;
        };
        if self.graphs.comparing {
            return;
        }
        let fail = |ide: &mut Self, why: &str| {
            if let Some(older) = &mut ide.graphs.older {
                older.answer = Some(Err(why.to_owned()));
            }
        };
        // What the files say now: what a tool resolved has no counterpart
        // in an older revision.
        let Some(now) = self.declared_dependency_graph(&older.project) else {
            return fail(self, "The packages of the project are not read yet.");
        };
        let provider = self.dependencies.provider_of(&older.project);
        let project = (self.project_model().projects.iter())
            .find(|p| p.id() == older.project)
            .map(|p| p.descriptor.clone());
        let (Some(provider), Some(project), Some((file, _))) =
            (provider, project, now.files.first())
        else {
            return fail(self, "Nothing is known of the packages of this project.");
        };
        let Some(reader) = self.vcs_revision_reader(file, false, ide_vcs::Cancel::default()) else {
            if self.vcs_discovering() {
                self.graphs.wants_repository = true;
                return;
            }
            return fail(self, "The project is not in a repository.");
        };
        let work = Work::Compare {
            now: Arc::clone(&now),
            project: Box::new(project),
            provider,
            reader,
            revision: older.revision,
        };
        match self.background.submit(Job::Graph(Box::new(work))) {
            Ok(ticket) => {
                self.jobs.insert(ticket, PendingJob::Graph);
                self.graphs.comparing = true;
                if let Some(older) = &mut self.graphs.older {
                    older.with = Some(now);
                }
            }
            Err(busy) => fail(self, &busy.to_string()),
        }
    }

    /// Make the comparison that waits for the repositories, or make it
    /// again when the files changed.
    pub(crate) fn graphs_tick(&mut self) {
        let Some(older) = &self.graphs.older else {
            return;
        };
        if self.graphs.wants_repository {
            if !self.vcs_discovering() {
                self.compare_older();
            }
            return;
        }
        let now = self.declared_dependency_graph(&older.project);
        let changed = match (&older.with, &now) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => false,
        };
        if changed && !self.graphs.comparing {
            self.compare_older();
        }
    }

    pub fn older_architecture(&self) -> Option<&Older> {
        self.graphs.older.as_ref()
    }

    pub fn end_architecture_comparison(&mut self) {
        self.graphs.older = None;
        self.graphs.wants_repository = false;
    }

    /// Go to where a node of the whole graph is declared.
    pub fn open_architecture_node(&mut self, node: usize) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        let Some(source) = self.graphs.drawn.as_ref().map(|d| Arc::clone(&d.source)) else {
            return events;
        };
        let found = match (&source.made, source.from.get(node)) {
            (Made::Items(tree), Some(Stands::Item(i))) => {
                let item = &tree.nodes[*i];
                item.path.clone().map(|p| (p, item.position))
            }
            (Made::Wired(wired), Some(Stands::Item(i))) => {
                let place = wired.place_of(*i);
                place.map(|p| (p.path.clone(), position_of(p)))
            }
            (Made::Shown(known), Some(Stands::Item(i))) => {
                let place = known.place_of(*i);
                Some((place.path.clone(), position_of(&place)))
            }
            (Made::Entities(path, model), Some(Stands::Item(i))) => {
                Some((path.clone(), line_start(model.entities[*i].line)))
            }
            (Made::Units(units, _), Some(Stands::Unit(i))) => {
                let manifest = units.units[*i].manifest();
                manifest.map(|m| (m, ide_text::Utf16Position::default()))
            }
            (Made::Packages(view), Some(Stands::Package(i))) => {
                let spots = &view.package_spots[*i];
                // For an own package its manifest, for others the lock
                // file or whoever asks for it.
                let own = spots.iter().find(|s| s.role == FileRole::Manifest);
                let edges = view.graph.edges.iter().zip(&view.edge_spots);
                let asked = edges
                    .filter(|(e, _)| e.to == *i)
                    .find_map(|(_, spot)| spot.as_ref());
                (own.or(asked).or(spots.first()))
                    .and_then(|s| self.location_item(s))
                    .map(|l| (l.path, l.position))
            }
            _ => None,
        };
        match found {
            Some((path, position)) => self.go_to_path(&path, position, &mut events),
            None => events.push(IdeEvent::Notice(Notice::Info(
                "No file of the workspace says where this is".into(),
            ))),
        }
        events
    }

    /// Go to where one node of the whole graph says that it uses another.
    pub fn open_architecture_relation(&mut self, a: usize, b: usize) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        let Some(source) = self.graphs.drawn.as_ref().map(|d| Arc::clone(&d.source)) else {
            return events;
        };
        let of = (source.graph.edges.iter()).position(|e| (e.from, e.to) == (a, b));
        let found = match (&source.made, of.map(|e| source.edges[e])) {
            (Made::Units(units, _), Some(_)) => (self.architecture_edge_place(units, a, b))
                .map(|(path, line)| (path, ide_text::Utf16Position { line, character: 0 })),
            (Made::Packages(view), Some(e)) => {
                let item = view.edge_spots[e]
                    .as_ref()
                    .and_then(|s| self.location_item(s));
                item.map(|l| (l.path, l.position))
            }
            (Made::Wired(wired), Some(ask)) => {
                let place = &wired.asked[ask];
                Some((place.path.clone(), position_of(place)))
            }
            (Made::Shown(known), Some(n)) => {
                let used = &known.all.uses[n];
                let place = known.place(used.file, used.at, &used.written);
                Some((place.path.clone(), position_of(&place)))
            }
            (Made::Entities(path, _), Some(line)) => Some((path.clone(), line_start(line as u32))),
            (Made::Items(tree), Some(i)) => {
                let item = &tree.nodes[i];
                // Call sites are in the file of who calls.
                let file = match tree.kind {
                    Hierarchy::OutgoingCalls => {
                        item.parent.and_then(|p| tree.nodes[p].path.clone())
                    }
                    _ => item.path.clone(),
                };
                let at = item.call_sites.first().copied().unwrap_or(item.position);
                file.map(|f| (f, at))
            }
            _ => None,
        };
        match found {
            Some((path, position)) => self.go_to_path(&path, position, &mut events),
            None => return self.open_architecture_node(a),
        }
        events
    }

    /// What is shown as a new document without a file, and what it tells
    /// whoever gets it. Nothing is written until the person saves it.
    pub fn export_architecture(&mut self, format: Format) -> Option<(DocumentId, String)> {
        let drawn = Arc::clone(self.graphs.drawn.as_ref()?);
        let text = write(&drawn.part.graph, &drawn.layout, format);
        let id = self.new_untitled_as(&text, format.ending());
        Some((id, holds(&drawn.part.graph)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_languages::dependencies::GraphBuilder;

    #[test]
    fn names_say_their_family_themselves() {
        assert_eq!(family("@angular/core").as_deref(), Some("@angular"));
        assert_eq!(family("org.slf4j:slf4j-api").as_deref(), Some("org.slf4j"));
        assert_eq!(family("serde_json"), None);
    }

    fn chain(n: usize) -> Arc<Source> {
        let mut b = GraphBuilder::new(Facts::Locked);
        let all: Vec<usize> = (0..n)
            .map(|i| {
                let origin = match i {
                    0 => Origin::Member,
                    _ => Origin::Unknown,
                };
                b.package(&format!("p{i}"), &format!("p{i}"), Some("1"), origin)
                    .unwrap()
            })
            .collect();
        for w in all.windows(2) {
            b.edge(w[0], w[1], DependencyKind::Normal, None, None);
        }
        let graph = b.finish();
        let view = DependencyView {
            project: "p".into(),
            analysis: crate::dependencies::analyze(&graph),
            package_spots: vec![Vec::new(); n],
            edge_spots: vec![None; n - 1],
            files: Vec::new(),
            written: Default::default(),
            graph,
        };
        Arc::new(source(Made::Packages(Arc::new(view))))
    }

    #[test]
    fn more_than_fits_begins_with_what_is_near_the_own_projects() {
        let all = chain(30);
        let q = Question::new(Scope::Project("p".into()));
        let d = draw(Arc::clone(&all), q.clone(), 10, &|| false).unwrap();
        assert_eq!(d.part.graph.nodes.len(), 10);
        assert_eq!(d.part.graph.nodes[0].name, "p0");
        let why = d.left_out.unwrap();
        assert!(
            why.starts_with("10 of 30") && why.contains("9 steps"),
            "{why}"
        );
        let d = draw(Arc::clone(&all), q.clone(), 30, &|| false).unwrap();
        assert!(d.left_out.is_none() && d.part.graph.nodes.len() == 30);
        assert!(draw(all, q, 30, &|| true).is_none());
    }

    #[test]
    fn a_focus_and_a_way_show_only_what_was_asked() {
        let all = chain(9);
        let mut q = Question::new(Scope::Project("p".into()));
        q.focus = Some(Focus {
            key: "p4".into(),
            uses: true,
            used_by: true,
            steps: 2,
        });
        let names = |d: &Drawn| -> Vec<String> {
            d.part.graph.nodes.iter().map(|n| n.name.clone()).collect()
        };
        let d = draw(Arc::clone(&all), q.clone(), 100, &|| false).unwrap();
        assert_eq!(names(&d), ["p2", "p3", "p4", "p5", "p6"]);
        q.between = Some(("p6".into(), "p8".into()));
        let d = draw(Arc::clone(&all), q.clone(), 100, &|| false).unwrap();
        assert_eq!((names(&d).len(), d.ways.len()), (3, 1));
        q.between = Some(("p8".into(), "p6".into()));
        let d = draw(Arc::clone(&all), q.clone(), 100, &|| false).unwrap();
        assert!(d.left_out.unwrap().contains("p8 does not use p6"));
        // A relation that is left out is no way either.
        q.between = Some(("p6".into(), "p8".into()));
        q.without = BTreeSet::from([Relation::Uses]);
        let d = draw(all, q, 100, &|| false).unwrap();
        assert!(d.ways.is_empty());
    }
}
