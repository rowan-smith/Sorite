//! Cycles, paths, parts, layout, comparison and export of graphs.

use std::collections::BTreeSet;

use ide_architecture::compare::compare;
use ide_architecture::export::{Format, holds, write};
use ide_architecture::fold::part;
use ide_architecture::layout::{Layout, MAX_PER_ROW, NODE_H, NODE_W, Step, layout};
use ide_architecture::walk::{Neighbours, Way, counts, several_versions};
use ide_contracts::graph::{Basis, Edge, Graph, Node, NodeKind, Relation};

fn graph(nodes: &[&str], edges: &[(usize, usize)]) -> Graph {
    let node = |n: &&str| Node {
        key: (*n).to_owned(),
        name: (*n).to_owned(),
        ..Node::default()
    };
    let edge = |&(from, to): &(usize, usize)| Edge {
        from,
        to,
        ..Edge::default()
    };
    let made = Graph {
        nodes: nodes.iter().map(node).collect(),
        edges: edges.iter().map(edge).collect(),
        ..Graph::default()
    };
    made.check().unwrap();
    made
}

fn placed(g: &Graph) -> Layout {
    layout(g, &|| false).unwrap()
}

/// Numbers that look as if by chance and are the same each time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn cycles_are_found_and_long_chains_end() {
    let all = Neighbours::of(5, [(0, 1), (1, 2), (2, 0), (3, 4)]);
    assert_eq!(all.cycles(), [vec![0, 1, 2]]);
    let n = 100_000;
    let chain = Neighbours::of(n, (0..n - 1).map(|i| (i, i + 1)));
    assert!(chain.cycles().is_empty());
    let heights = chain.heights(&[]);
    assert_eq!((heights[0], heights[n - 1]), (n - 1, 0));
}

/// Against the plain definition: two nodes are in one cycle when each
/// reaches the other.
#[test]
fn cycles_reach_and_heights_agree_with_their_definitions() {
    let mut chance = Chance(7);
    for _ in 0..200 {
        let n = 2 + chance.below(9);
        let edges: Vec<(usize, usize)> = (0..chance.below(2 * n))
            .map(|_| (chance.below(n), chance.below(n)))
            .collect();
        let all = Neighbours::of(n, edges.iter().copied());
        let mut reaches = vec![vec![false; n]; n];
        for &(a, b) in &edges {
            reaches[a][b] = true;
        }
        for k in 0..n {
            for a in 0..n {
                for b in 0..n {
                    reaches[a][b] |= reaches[a][k] && reaches[k][b];
                }
            }
        }
        let cycles = all.cycles();
        let heights = all.heights(&cycles);
        for a in 0..n {
            let found: Vec<usize> = all.reach(&[a], Way::Uses, usize::MAX).into_keys().collect();
            let right: Vec<usize> = (0..n).filter(|b| *b == a || reaches[a][*b]).collect();
            assert_eq!(found, right);
            let back = all.reach(&[a], Way::UsedBy, usize::MAX);
            assert!((0..n).all(|b| back.contains_key(&b) == (a == b || reaches[b][a])));
            for b in 0..n {
                let both = |c: &Vec<usize>| c.contains(&a) && c.contains(&b);
                let together = a != b && cycles.iter().any(both);
                assert_eq!(together, a != b && reaches[a][b] && reaches[b][a]);
                if a != b && reaches[a][b] {
                    assert_eq!(heights[a] > heights[b], !reaches[b][a]);
                }
                let (paths, more) = all.paths(a, b, 1_000);
                assert!(!more);
                assert_eq!(!paths.is_empty(), a == b || reaches[a][b]);
                assert!(paths.windows(2).all(|p| p[0].len() <= p[1].len()));
                let steps = all.reach(&[a], Way::Uses, usize::MAX);
                if let Some(first) = paths.first() {
                    assert_eq!(first.len() - 1, steps[&b], "the first is the shortest");
                }
            }
        }
    }
}

#[test]
fn paths_say_when_there_are_more() {
    let g = graph(
        &["a", "b", "c", "d"],
        &[(0, 1), (0, 2), (1, 3), (2, 3), (0, 3)],
    );
    let all = Neighbours::new(&g);
    let (paths, more) = all.paths(0, 3, 10);
    assert_eq!(paths, [vec![0, 3], vec![0, 1, 3], vec![0, 2, 3]]);
    assert!(!more);
    let (paths, more) = all.paths(0, 3, 2);
    assert!(paths.len() == 2 && more);
    assert!(all.paths(3, 0, 10).0.is_empty());
    // 2^40 ways: the shortest is told, and that there are more.
    let n = 121;
    let steps = (0..40).flat_map(|i| {
        let a = i * 3;
        [(a, a + 1), (a, a + 2), (a + 1, a + 3), (a + 2, a + 3)]
    });
    let wide = Neighbours::of(n, steps);
    let (paths, more) = wide.paths(0, 120, 5);
    assert!(more && paths[0].len() == 81, "{}", paths.len());
}

#[test]
fn counts_are_direct_and_in_all() {
    let g = graph(&["app", "ui", "core", "alone"], &[(0, 1), (1, 2), (0, 2)]);
    let all = Neighbours::new(&g);
    let heights = all.heights(&all.cycles());
    let app = counts(&all, &heights, 0);
    assert_eq!((app.uses, app.uses_in_all, app.used_by_in_all), (2, 2, 0));
    assert_eq!(app.height, 2);
    let core = counts(&all, &heights, 2);
    assert_eq!((core.used_by, core.used_by_in_all, core.height), (2, 2, 0));
    let mut g = graph(&["serde 1", "serde 2", "log 1"], &[]);
    for (node, (name, version)) in
        (g.nodes.iter_mut()).zip([("serde", "1"), ("serde", "2"), ("log", "1")])
    {
        node.name = name.into();
        node.version = Some(version.into());
    }
    assert_eq!(several_versions(&g), [("serde".to_owned(), vec![0, 1])]);
}

#[test]
fn a_group_is_shown_as_one_and_keeps_what_is_best_known() {
    let mut g = graph(&["web", "api", "db"], &[(0, 1), (0, 2), (1, 2)]);
    g.nodes[0].group = Some("front".into());
    g.nodes[1].group = Some("front".into());
    g.edges[1].basis = Basis::Inferred;
    g.edges[2].basis = Basis::Resolved;
    let all: BTreeSet<usize> = (0..3).collect();
    let folded = BTreeSet::from(["front".to_owned()]);
    let p = part(&g, &all, &folded);
    p.graph.check().unwrap();
    assert_eq!(p.graph.nodes.len(), 2);
    assert_eq!(p.graph.nodes[0].kind, NodeKind::Group);
    assert_eq!(p.of, [vec![0, 1], vec![2]]);
    assert_eq!(p.graph.edges.len(), 1, "what is within is not shown");
    assert_eq!(p.graph.edges[0].basis, Basis::Resolved);
    let some = part(&g, &BTreeSet::from([0, 2]), &BTreeSet::new());
    assert_eq!(some.graph.edges.len(), 1);
}

#[test]
fn whoever_uses_is_above_and_lines_seldom_cross() {
    let g = graph(&["app", "core", "ui"], &[(0, 1), (0, 2), (2, 1)]);
    let l = placed(&g);
    assert!(l.nodes[0].y < l.nodes[2].y && l.nodes[2].y < l.nodes[1].y);
    assert_eq!(l.step(Some(0), Step::Down), Some(2));
    assert_eq!(l.step(Some(0), Step::Up), None);
    assert_eq!(l.step(None, Step::Right), Some(0));
    // In the order of their names every line would cross every other.
    let names = ["a", "b", "c", "d", "w", "x", "y", "z"];
    let g = graph(&names, &[(0, 7), (1, 6), (2, 5), (3, 4)]);
    assert_eq!(placed(&g).crossings(), 0);
    // A cycle is one row, and its lines go to the side.
    let g = graph(&["a", "b", "c"], &[(0, 1), (1, 0), (1, 2)]);
    let l = placed(&g);
    assert_eq!(l.nodes[0].y, l.nodes[1].y);
    let ((_, y), (_, z)) = l.ends(0, 1);
    assert!(y == z && y != l.ends(1, 0).0.1);
    assert!(layout(&g, &|| true).is_none(), "it stops when asked");
}

/// A line behind a box looks as if it began or ended there.
#[test]
fn no_line_goes_behind_a_node() {
    let mut chance = Chance(5);
    for _ in 0..60 {
        let n = 3 + chance.below(40);
        let names: Vec<String> = (0..n).map(|i| format!("n{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let edges: Vec<(usize, usize)> = (0..chance.below(3 * n))
            .map(|_| (chance.below(n), chance.below(n)))
            .filter(|(a, b)| a < b)
            .collect();
        let l = placed(&graph(&names, &edges));
        for (e, (a, b)) in l.edges.iter().enumerate() {
            let line = l.line(e);
            assert!(line.windows(2).all(|p| p[0].1 < p[1].1), "it goes down");
            for (i, node) in l.nodes.iter().enumerate() {
                let behind = |p: &[(f32, f32)]| {
                    let beside =
                        p[0].0.max(p[1].0) <= node.x || p[0].0.min(p[1].0) >= node.x + NODE_W;
                    p[0].1 < node.y + NODE_H && p[1].1 > node.y && !beside
                };
                let through = i != *a && i != *b && line.windows(2).any(behind);
                assert!(!through, "{a} to {b} goes behind {i}");
            }
        }
    }
}

#[test]
fn places_do_not_overlap_and_what_is_in_sight_is_found() {
    let mut chance = Chance(11);
    for _ in 0..40 {
        let n = 1 + chance.below(150);
        let names: Vec<String> = (0..n).map(|i| format!("n{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let edges: Vec<(usize, usize)> = (0..chance.below(3 * n))
            .map(|_| (chance.below(n), chance.below(n)))
            .filter(|(a, b)| a != b)
            .collect();
        let l = placed(&graph(&names, &edges));
        assert!(l.rows.iter().all(|r| r.len() <= MAX_PER_ROW));
        assert_eq!(l.rows.iter().map(Vec::len).sum::<usize>(), n);
        for (i, b) in l.nodes.iter().enumerate() {
            assert!(b.x >= 0.0 && b.x + NODE_W <= l.width + 0.5);
            assert!(b.y + NODE_H <= l.height);
            let middle = (b.x + NODE_W / 2.0, b.y + NODE_H / 2.0);
            assert_eq!(l.hit(middle), Some(i));
        }
        let all = l.visible((0.0, 0.0), (l.width, l.height));
        assert_eq!(all.nodes.len(), n);
        assert_eq!(all.edges.len(), l.edges.len());
        assert_eq!(l.hit((-5.0, -5.0)), None);
    }
}

#[test]
fn a_comparison_goes_by_keys() {
    let old = graph(&["app", "core", "old"], &[(0, 1), (0, 2)]);
    let mut new = graph(&["fresh", "core", "app"], &[(2, 1), (1, 2), (2, 0)]);
    let mut old_core = old.clone();
    old_core.nodes[1].version = Some("1".into());
    new.nodes[1].version = Some("2".into());
    let d = compare(&old_core, &new);
    let names = |n: &[Node]| n.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&d.new_nodes), ["fresh"]);
    assert_eq!(names(&d.gone_nodes), ["old"]);
    assert_eq!(d.versions[0].1, "1");
    let to = |a: &str, b: &str| (a.to_owned(), b.to_owned(), Relation::Uses);
    assert_eq!(d.new_edges, [to("app", "fresh"), to("core", "app")]);
    assert_eq!(d.gone_edges, [to("app", "old")]);
    assert_eq!(d.new_cycles, [["core", "app"]]);
    assert!(compare(&new, &new).is_empty());
}

#[test]
fn what_is_written_is_sound_whatever_the_names_are() {
    let bad = "a\"]; x -> y; \\ <script>&\n";
    let mut g = graph(&[bad, "b"], &[(0, 1)]);
    g.nodes[0].group = Some("g\"{".into());
    g.nodes[1].version = Some("1.2".into());
    g.edges[0].basis = Basis::Inferred;
    let l = placed(&g);
    let svg = write(&g, &l, Format::Svg);
    assert!(!svg.contains("<script>") && svg.contains("&lt;script&gt;&amp;"));
    assert!(svg.contains("stroke-dasharray") && svg.ends_with("</svg>\n"));
    let dot = write(&g, &l, Format::Dot);
    assert!(
        dot.contains(r#"n0 [label="a\"]; x -> y; \\ <script>& "];"#),
        "{dot}"
    );
    assert!(dot.contains("n0 -> n1 [style=dashed];"));
    let json: serde_json::Value = serde_json::from_str(&write(&g, &l, Format::Json)).unwrap();
    assert_eq!(json["nodes"][0]["name"], bad);
    assert_eq!(json["edges"][0]["basis"], "inferred");
    let said = holds(&g);
    assert!(said.contains("2 projects") && said.contains("1 with their versions"));
}

/// Printed for the ledger. The limit is far above what it takes.
#[test]
fn large_graphs_are_placed_in_time() {
    for n in [100usize, 1_000, 2_000, 10_000] {
        let names: Vec<String> = (0..n).map(|i| format!("unit{i:05}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        // Layers of 50, each node using three of the next ones.
        let mut chance = Chance(3);
        let mut edges = Vec::new();
        for i in 0..n.saturating_sub(50) {
            for _ in 0..3 {
                edges.push((
                    i,
                    (i / 50 + 1) * 50 + chance.below(50.min(n - (i / 50 + 1) * 50)),
                ));
            }
        }
        let g = graph(&names, &edges);
        let started = std::time::Instant::now();
        let l = placed(&g);
        let laid = started.elapsed();
        let started = std::time::Instant::now();
        let v = l.visible((0.0, 0.0), (1_600.0, 1_000.0));
        let seen = started.elapsed();
        println!(
            "{n} nodes, {} relations: placed {laid:?}, in sight {seen:?}, {} nodes",
            l.edges.len(),
            v.nodes.len()
        );
        assert!(laid.as_secs() < 5, "{laid:?}");
        assert!(v.nodes.len() < 200);
    }
}
