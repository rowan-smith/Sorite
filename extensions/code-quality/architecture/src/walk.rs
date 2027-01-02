//! Going through a graph: cycles, neighbourhoods, paths and counts.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ide_contracts::graph::Graph;

/// Most steps that the search for paths takes.
const MAX_STEPS: usize = 200_000;

/// Which way relations are followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Way {
    /// To what is used.
    Uses,
    /// To what uses it.
    UsedBy,
}

/// The neighbours of each node, each once and in the order of the nodes.
#[derive(Debug, Clone, Default)]
pub struct Neighbours {
    uses: Vec<Vec<usize>>,
    used_by: Vec<Vec<usize>>,
}

impl Neighbours {
    pub fn new(graph: &Graph) -> Self {
        Self::of(
            graph.nodes.len(),
            graph.edges.iter().map(|e| (e.from, e.to)),
        )
    }

    pub fn of(nodes: usize, edges: impl IntoIterator<Item = (usize, usize)>) -> Self {
        let mut all = Self {
            uses: vec![Vec::new(); nodes],
            used_by: vec![Vec::new(); nodes],
        };
        for (a, b) in edges {
            if a < nodes && b < nodes {
                all.uses[a].push(b);
                all.used_by[b].push(a);
            }
        }
        for list in all.uses.iter_mut().chain(&mut all.used_by) {
            list.sort_unstable();
            list.dedup();
        }
        all
    }

    pub fn len(&self) -> usize {
        self.uses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.uses.is_empty()
    }

    pub fn of_node(&self, node: usize, way: Way) -> &[usize] {
        let all = match way {
            Way::Uses => &self.uses,
            Way::UsedBy => &self.used_by,
        };
        all.get(node).map_or(&[], Vec::as_slice)
    }

    /// Everything that `from` leads to within `depth` steps, with the
    /// steps it takes. `from` itself is there with 0.
    pub fn reach(&self, from: &[usize], way: Way, depth: usize) -> BTreeMap<usize, usize> {
        let mut met = BTreeMap::new();
        let mut open: VecDeque<usize> = VecDeque::new();
        for &f in from {
            if f < self.len() && met.insert(f, 0).is_none() {
                open.push_back(f);
            }
        }
        while let Some(at) = open.pop_front() {
            let steps = met[&at] + 1;
            if steps > depth {
                continue;
            }
            for &next in self.of_node(at, way) {
                met.entry(next).or_insert_with(|| {
                    open.push_back(next);
                    steps
                });
            }
        }
        met
    }

    /// Ways from `from` to `to`, short ones first and none through a node
    /// twice. At most `most`, and `true` when there may be more.
    pub fn paths(&self, from: usize, to: usize, most: usize) -> (Vec<Vec<usize>>, bool) {
        if from >= self.len() || to >= self.len() || most == 0 {
            return (Vec::new(), false);
        }
        // Only what leads to the end is looked at.
        let left = self.reach(&[to], Way::UsedBy, usize::MAX);
        if !left.contains_key(&from) {
            return (Vec::new(), false);
        }
        let mut found = Vec::new();
        let mut open = VecDeque::from([vec![from]]);
        let mut steps = 0;
        while let Some(path) = open.pop_front() {
            steps += path.len();
            if steps > MAX_STEPS {
                // At least the shortest is always told.
                if found.is_empty() {
                    found.extend(self.shortest(from, &left));
                }
                return (found, true);
            }
            let at = path[path.len() - 1];
            if at == to && path.len() > 1 || from == to {
                if found.len() == most {
                    return (found, true);
                }
                found.push(path);
                if from == to {
                    break;
                }
                continue;
            }
            for &next in self.of_node(at, Way::Uses) {
                if left.contains_key(&next) && !path.contains(&next) {
                    let mut longer = path.clone();
                    longer.push(next);
                    open.push_back(longer);
                }
            }
        }
        (found, false)
    }

    /// Down the distances to the end.
    fn shortest(&self, from: usize, left: &BTreeMap<usize, usize>) -> Option<Vec<usize>> {
        let mut path = vec![from];
        let mut at = from;
        while left[&at] > 0 {
            let near = self.of_node(at, Way::Uses).iter();
            at = *near
                .filter(|n| left.contains_key(n))
                .min_by_key(|n| left[n])?;
            path.push(at);
        }
        Some(path)
    }

    /// The nodes that lead back to themselves, as groups of two or more
    /// that all reach each other (Tarjan, without recursion).
    pub fn cycles(&self) -> Vec<Vec<usize>> {
        let nodes = self.len();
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
                if let Some(&w) = self.uses[v].get(*child) {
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
                    continue;
                }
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
        out
    }

    /// How many steps each node is above the lowest that it uses. The
    /// nodes of a cycle are equally high.
    pub fn heights(&self, cycles: &[Vec<usize>]) -> Vec<usize> {
        let nodes = self.len();
        let mut part: Vec<usize> = (0..nodes).map(|n| cycles.len() + n).collect();
        for (i, cycle) in cycles.iter().enumerate() {
            for &n in cycle {
                part[n] = i;
            }
        }
        let parts = cycles.len() + nodes;
        let mut below: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); parts];
        let mut above = vec![0usize; parts];
        for (a, uses) in self.uses.iter().enumerate() {
            for &b in uses {
                if part[a] != part[b] && below[part[a]].insert(part[b]) {
                    above[part[b]] += 1;
                }
            }
        }
        let mut open: Vec<usize> = (0..parts).filter(|p| above[*p] == 0).collect();
        let mut order = Vec::with_capacity(parts);
        while let Some(p) = open.pop() {
            order.push(p);
            for &q in &below[p] {
                above[q] -= 1;
                if above[q] == 0 {
                    open.push(q);
                }
            }
        }
        let mut height = vec![0usize; parts];
        for &p in order.iter().rev() {
            height[p] = below[p].iter().map(|q| height[*q] + 1).max().unwrap_or(0);
        }
        part.iter().map(|p| height[*p]).collect()
    }
}

/// What is counted for one node. Each number is what it says and no
/// judgement: there is no score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub uses: usize,
    pub used_by: usize,
    /// Directly and through others, without itself.
    pub uses_in_all: usize,
    pub used_by_in_all: usize,
    /// Steps down to the lowest that it uses.
    pub height: usize,
}

/// The counts of `node`. `heights` are those of the whole graph.
pub fn counts(all: &Neighbours, heights: &[usize], node: usize) -> Counts {
    let in_all = |way| all.reach(&[node], way, usize::MAX).len().saturating_sub(1);
    Counts {
        uses: all.of_node(node, Way::Uses).len(),
        used_by: all.of_node(node, Way::UsedBy).len(),
        uses_in_all: in_all(Way::Uses),
        used_by_in_all: in_all(Way::UsedBy),
        height: heights.get(node).copied().unwrap_or_default(),
    }
}

/// Packages that are there in more than one version: the name and its
/// nodes.
pub fn several_versions(graph: &Graph) -> Vec<(String, Vec<usize>)> {
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.version.is_some() {
            by_name.entry(&node.name).or_default().push(i);
        }
    }
    let differ = |nodes: &[usize]| {
        let versions: BTreeSet<_> = nodes.iter().map(|n| &graph.nodes[*n].version).collect();
        versions.len() > 1
    };
    (by_name.into_iter())
        .filter(|(_, nodes)| differ(nodes))
        .map(|(name, nodes)| (name.to_owned(), nodes))
        .collect()
}
