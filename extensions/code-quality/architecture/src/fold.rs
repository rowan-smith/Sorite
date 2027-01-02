//! Parts of a graph: some of its nodes, or several shown as one.

use std::collections::{BTreeMap, BTreeSet};

use ide_contracts::graph::{Basis, Edge, Graph, Node, NodeKind};

/// A graph made from another, and where its nodes come from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Part {
    pub graph: Graph,
    /// For each node those of the whole graph that it stands for.
    pub of: Vec<Vec<usize>>,
}

/// Only the nodes in `keep`, with the relations between them, and each of
/// the groups in `folded` as one node.
pub fn part(whole: &Graph, keep: &BTreeSet<usize>, folded: &BTreeSet<String>) -> Part {
    let mut made = Part::default();
    let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
    let mut to: BTreeMap<usize, usize> = BTreeMap::new();
    for &i in keep {
        let Some(node) = whole.nodes.get(i) else {
            continue;
        };
        let group = node.group.as_deref().filter(|g| folded.contains(*g));
        let at = match group.and_then(|g| groups.get(g)) {
            Some(at) => {
                made.of[*at].push(i);
                *at
            }
            None => {
                let at = made.graph.nodes.len();
                made.of.push(vec![i]);
                made.graph.nodes.push(match group {
                    Some(g) => {
                        groups.insert(g, at);
                        Node {
                            key: format!("group:{g}"),
                            name: g.to_owned(),
                            kind: NodeKind::Group,
                            group: Some(g.to_owned()),
                            version: None,
                        }
                    }
                    None => node.clone(),
                });
                at
            }
        };
        to.insert(i, at);
    }
    // Of several relations between the same two, the one that is best
    // known stays.
    let mut edges: BTreeMap<(usize, usize, _), Edge> = BTreeMap::new();
    let weight = |b: Basis| match b {
        Basis::Resolved => 3,
        Basis::Locked => 2,
        Basis::Declared => 1,
        Basis::Inferred => 0,
    };
    for e in &whole.edges {
        let (Some(&a), Some(&b)) = (to.get(&e.from), to.get(&e.to)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let edge = Edge {
            from: a,
            to: b,
            ..e.clone()
        };
        let old = edges.entry((a, b, e.relation)).or_insert(edge.clone());
        if weight(old.basis) < weight(edge.basis) {
            *old = edge;
        }
    }
    made.graph.edges = edges.into_values().collect();
    made.graph.gaps.clone_from(&whole.gaps);
    made.graph.cut = whole.cut;
    made
}
