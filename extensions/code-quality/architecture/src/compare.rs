//! Two graphs of the same thing at two times.

use std::collections::{BTreeMap, BTreeSet};

use ide_contracts::graph::{Graph, Node, Relation};

use crate::walk::Neighbours;

/// What is different, by the keys of the nodes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Difference {
    pub new_nodes: Vec<Node>,
    pub gone_nodes: Vec<Node>,
    /// The node as it is now, and the version it had.
    pub versions: Vec<(Node, String)>,
    /// From, to and how, by their names.
    pub new_edges: Vec<(String, String, Relation)>,
    pub gone_edges: Vec<(String, String, Relation)>,
    /// Cycles that were not there, by the names of their nodes.
    pub new_cycles: Vec<Vec<String>>,
    pub gone_cycles: Vec<Vec<String>>,
}

impl Difference {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn cycles(graph: &Graph) -> BTreeMap<BTreeSet<&str>, Vec<String>> {
    let found = Neighbours::new(graph).cycles();
    let named = |c: Vec<usize>| {
        let keys = c.iter().map(|n| graph.nodes[*n].key.as_str()).collect();
        let names = c.iter().map(|n| graph.nodes[*n].name.clone()).collect();
        (keys, names)
    };
    found.into_iter().map(named).collect()
}

/// What changed from `old` to `new`.
pub fn compare(old: &Graph, new: &Graph) -> Difference {
    let by_key = |g: &'_ Graph| -> BTreeMap<String, usize> {
        let all = g.nodes.iter().enumerate();
        all.map(|(i, n)| (n.key.clone(), i)).collect()
    };
    let (before, after) = (by_key(old), by_key(new));
    let mut found = Difference::default();
    for (key, at) in &after {
        let node = &new.nodes[*at];
        match before.get(key).map(|i| &old.nodes[*i]) {
            None => found.new_nodes.push(node.clone()),
            Some(was) => {
                if let (Some(a), Some(b)) = (&was.version, &node.version)
                    && a != b
                {
                    found.versions.push((node.clone(), a.clone()));
                }
            }
        }
    }
    let gone = before.iter().filter(|(k, _)| !after.contains_key(*k));
    found.gone_nodes = gone.map(|(_, i)| old.nodes[*i].clone()).collect();
    let edges = |g: &'_ Graph| -> BTreeMap<(String, String, Relation), (String, String)> {
        let one = |e: &ide_contracts::graph::Edge| {
            let (a, b) = (&g.nodes[e.from], &g.nodes[e.to]);
            let key = (a.key.clone(), b.key.clone(), e.relation);
            (key, (a.name.clone(), b.name.clone()))
        };
        g.edges.iter().map(one).collect()
    };
    let (had, has) = (edges(old), edges(new));
    let only = |a: &BTreeMap<_, (String, String)>, b: &BTreeMap<_, _>| {
        let all = a.iter().filter(|(k, _)| !b.contains_key(*k));
        let named = all.map(|(k, (x, y))| {
            let (_, _, relation): &(String, String, Relation) = k;
            (x.clone(), y.clone(), *relation)
        });
        named.collect::<Vec<_>>()
    };
    found.new_edges = only(&has, &had);
    found.gone_edges = only(&had, &has);
    let (had, has) = (cycles(old), cycles(new));
    let fresh = has.iter().filter(|(k, _)| !had.contains_key(*k));
    found.new_cycles = fresh.map(|(_, names)| names.clone()).collect();
    let gone = had.iter().filter(|(k, _)| !has.contains_key(*k));
    found.gone_cycles = gone.map(|(_, names)| names.clone()).collect();
    found
}
