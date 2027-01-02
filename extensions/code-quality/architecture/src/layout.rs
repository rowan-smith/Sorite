//! Where the nodes of a graph are drawn: in layers, whoever uses above
//! what is used, with few crossings. Sizes are in points.

use std::collections::BTreeMap;

use ide_contracts::graph::Graph;

use crate::walk::{Neighbours, Way};

pub const NODE_W: f32 = 168.0;
pub const NODE_H: f32 = 26.0;
pub const GAP_X: f32 = 24.0;
pub const GAP_Y: f32 = 64.0;
/// Nodes in one row; a wider layer goes on in the next.
pub const MAX_PER_ROW: usize = 40;
/// Relations painted at once; the rest of those in sight are counted.
pub const MAX_PAINTED: usize = 4_000;
/// The room that a line takes between the nodes of a layer.
const BEND_W: f32 = 16.0;
/// Places of lines in layers. With more, lines go straight.
const MAX_BENDS: usize = 20_000;
/// How often the layers are put in order again.
const ROUNDS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    pub x: f32,
    pub y: f32,
    pub row: usize,
}

/// The places of all nodes of a graph, by their number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    pub nodes: Vec<NodeBox>,
    /// Each two nodes once, whatever number of relations they have.
    pub edges: Vec<(usize, usize)>,
    /// For each of `edges` where its line goes through a layer: the upper
    /// end of a piece that is as high as a node.
    pub bends: Vec<Vec<(f32, f32)>>,
    /// The nodes of each row, from left to right.
    pub rows: Vec<Vec<usize>>,
    pub width: f32,
    pub height: f32,
}

/// What is in sight.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visible {
    pub nodes: Vec<usize>,
    /// Of the edges of the layout.
    pub edges: Vec<usize>,
    /// In sight and not in `edges`.
    pub left_out: usize,
}

/// An arrow key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

/// What stands in a layer: a node, or the place where the line from one
/// node to another goes through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Node(usize),
    Bend(usize),
}

/// Place the nodes of `graph`. `stop` is asked now and then, and `None` is
/// the answer once it says so.
pub fn layout(graph: &Graph, stop: &dyn Fn() -> bool) -> Option<Layout> {
    let all = Neighbours::new(graph);
    let heights = all.heights(&all.cycles());
    let top = heights.iter().copied().max().unwrap_or(0);
    let edges: Vec<(usize, usize)> = (0..all.len())
        .flat_map(|a| all.of_node(a, Way::Uses).iter().map(move |b| (a, *b)))
        .collect();
    let mut layers: Vec<Vec<Slot>> = vec![Vec::new(); top + 1];
    for (n, h) in heights.iter().enumerate() {
        layers[top - h].push(Slot::Node(n));
    }
    // To begin with by group and name, which stays where nothing speaks
    // for another order.
    for layer in &mut layers {
        layer.sort_by_key(|s| match s {
            Slot::Node(n) => Some((&graph.nodes[*n].group, &graph.nodes[*n].name)),
            Slot::Bend(_) => None,
        });
    }
    // A line over several layers would go behind what stands in them, and
    // look as if it began there. It gets a place of its own in each, as
    // long as there are not too many and no layer needs several rows.
    let nodes = graph.nodes.len();
    let over = |&(a, b): &(usize, usize)| heights[a].abs_diff(heights[b]).saturating_sub(1);
    let bends: usize = edges.iter().map(over).sum();
    let fits = bends <= MAX_BENDS && layers.iter().all(|l| l.len() <= MAX_PER_ROW);
    // For each place of a line what is above and below it. The first
    // numbers are the nodes.
    let mut above: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    let mut below: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    let mut through: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (e, &(a, b)) in edges.iter().enumerate() {
        if heights[a] == heights[b] {
            continue;
        }
        let mut last = a;
        if fits {
            for h in (heights[b] + 1..heights[a]).rev() {
                let bend = above.len();
                layers[top - h].push(Slot::Bend(bend));
                above.push(vec![last]);
                below.push(Vec::new());
                below[last].push(bend);
                through[e].push(bend);
                last = bend;
            }
        }
        below[last].push(b);
        above[b].push(last);
    }
    let mut at = vec![0.0f32; above.len()];
    let number = |s: &Slot| match s {
        Slot::Node(n) | Slot::Bend(n) => *n,
    };
    let wide = |s: &Slot| match s {
        Slot::Node(_) => NODE_W + GAP_X,
        Slot::Bend(_) => BEND_W,
    };
    let place = |layer: &[Slot], at: &mut [f32]| {
        // Layers of different width are put over each other's middle.
        let mut x = -layer.iter().map(wide).sum::<f32>() / 2.0;
        for s in layer {
            at[number(s)] = x + wide(s) / 2.0;
            x += wide(s);
        }
    };
    for layer in &layers {
        place(layer, &mut at);
    }
    for round in 0..ROUNDS {
        if stop() {
            return None;
        }
        // Down by what uses a node, then up by what it uses.
        let down = round % 2 == 0;
        let near = if down { &above } else { &below };
        for l in 0..layers.len() {
            let l = if down { l } else { layers.len() - 1 - l };
            let mut wanted: Vec<(f32, Slot)> = (layers[l].iter())
                .map(|s| {
                    let near = &near[number(s)];
                    let sum: f32 = near.iter().map(|m| at[*m]).sum();
                    match near.len() {
                        0 => (at[number(s)], *s),
                        n => (sum / n as f32, *s),
                    }
                })
                .collect();
            wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
            layers[l] = wanted.into_iter().map(|(_, s)| s).collect();
            place(&layers[l], &mut at);
        }
    }
    let mut made = Layout {
        nodes: vec![
            NodeBox {
                x: 0.0,
                y: 0.0,
                row: 0
            };
            nodes
        ],
        ..Layout::default()
    };
    let all_wide = |row: &[Slot]| row.iter().map(wide).sum::<f32>();
    let rows = || {
        layers
            .iter()
            .flat_map(|l| l.chunks(if fits { usize::MAX } else { MAX_PER_ROW }))
    };
    let widest = rows().map(all_wide).fold(0.0, f32::max);
    made.width = (widest - GAP_X).max(0.0);
    let mut bend_at = vec![(0.0, 0.0); above.len()];
    let mut y = 0.0;
    for row in rows() {
        let mut x = ((widest - all_wide(row)) / 2.0).floor();
        let mut here = Vec::new();
        for s in row {
            match s {
                Slot::Node(n) => {
                    made.nodes[*n] = NodeBox {
                        x,
                        y,
                        row: made.rows.len(),
                    };
                    here.push(*n);
                }
                // In the middle of the room before the next node.
                Slot::Bend(n) => bend_at[*n] = (x + (BEND_W - GAP_X) / 2.0, y),
            }
            x += wide(s);
        }
        made.rows.push(here);
        y += NODE_H + GAP_Y;
    }
    made.height = (y - GAP_Y).max(0.0);
    made.bends = (through.iter())
        .map(|t| t.iter().map(|b| bend_at[*b]).collect())
        .collect();
    made.edges = edges;
    Some(made)
}

impl Layout {
    /// The nodes and relations that touch the part from `min` to `max`.
    pub fn visible(&self, min: (f32, f32), max: (f32, f32)) -> Visible {
        let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
            x1 >= min.0 && x0 <= max.0 && y1 >= min.1 && y0 <= max.1
        };
        let mut seen = Visible::default();
        for row in &self.rows {
            let Some(&first) = row.first() else { continue };
            let y = self.nodes[first].y;
            if y + NODE_H < min.1 || y > max.1 {
                continue;
            }
            let near = row.iter().filter(|n| {
                let b = self.nodes[**n];
                inside(b.x, b.y, b.x + NODE_W, b.y + NODE_H)
            });
            seen.nodes.extend(near);
        }
        for e in 0..self.edges.len() {
            // Most are far away, which is told without their whole line.
            let (p, q) = self.ends(self.edges[e].0, self.edges[e].1);
            let bends = self.bends.get(e).map_or(&[][..], Vec::as_slice);
            let (mut low, mut high) = (p.0.min(q.0), p.0.max(q.0));
            for (x, _) in bends {
                (low, high) = (low.min(*x), high.max(*x));
            }
            if !inside(low, p.1.min(q.1), high, p.1.max(q.1)) {
                continue;
            }
            let line = self.line(e);
            let near = line.windows(2).any(|l| {
                let (p, q) = (l[0], l[1]);
                inside(p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1))
            });
            if !near {
                continue;
            }
            match seen.edges.len() < MAX_PAINTED {
                true => seen.edges.push(e),
                false => seen.left_out += 1,
            }
        }
        seen
    }

    /// The line of one of `edges`, from who uses to what is used.
    pub fn line(&self, edge: usize) -> Vec<(f32, f32)> {
        let (a, b) = self.edges[edge];
        let (from, to) = self.ends(a, b);
        let mut line = vec![from];
        for &(x, y) in self.bends.get(edge).into_iter().flatten() {
            line.extend([(x, y), (x, y + NODE_H)]);
        }
        line.push(to);
        line
    }

    /// Where the line from `a` to `b` begins and ends. It goes down, but
    /// within a cycle it can go sideways or up.
    pub fn ends(&self, a: usize, b: usize) -> ((f32, f32), (f32, f32)) {
        let (p, q) = (self.nodes[a], self.nodes[b]);
        let middle = |n: NodeBox| n.x + NODE_W / 2.0;
        if p.row < q.row {
            ((middle(p), p.y + NODE_H), (middle(q), q.y))
        } else if p.row > q.row {
            ((middle(p), p.y), (middle(q), q.y + NODE_H))
        } else if p.x < q.x {
            let y = p.y + NODE_H / 3.0;
            ((p.x + NODE_W, y), (q.x, y))
        } else {
            let y = p.y + NODE_H * 2.0 / 3.0;
            ((p.x, y), (q.x + NODE_W, y))
        }
    }

    pub fn hit(&self, at: (f32, f32)) -> Option<usize> {
        if at.1 < 0.0 {
            return None;
        }
        let row = self.rows.get((at.1 / (NODE_H + GAP_Y)) as usize)?;
        row.iter().copied().find(|&n| {
            let b = self.nodes[n];
            at.0 >= b.x && at.0 <= b.x + NODE_W && at.1 >= b.y && at.1 <= b.y + NODE_H
        })
    }

    /// The node that an arrow key leads to. Without one to begin with, the
    /// first.
    pub fn step(&self, from: Option<usize>, key: Step) -> Option<usize> {
        let Some(from) = from else {
            return self.rows.first()?.first().copied();
        };
        let b = *self.nodes.get(from)?;
        let row = &self.rows[b.row];
        let i = row.iter().position(|n| *n == from)?;
        let near = |row: usize| {
            let far = |n: &usize| (self.nodes[*n].x - b.x).abs();
            let row = self.rows.get(row)?.iter().copied();
            row.min_by(|p, q| far(p).total_cmp(&far(q)))
        };
        match key {
            Step::Left => Some(row[i.saturating_sub(1)]),
            Step::Right => Some(row[(i + 1).min(row.len() - 1)]),
            Step::Up => near(b.row.checked_sub(1)?),
            Step::Down => near(b.row + 1),
        }
    }

    /// How often two lines cross between two rows. For tests and
    /// measurements.
    pub fn crossings(&self) -> usize {
        let mut between: BTreeMap<u32, Vec<(f32, f32)>> = BTreeMap::new();
        for e in 0..self.edges.len() {
            for l in self.line(e).windows(2) {
                if l[1].1 - l[0].1 == GAP_Y {
                    let of = between.entry(l[0].1.to_bits()).or_default();
                    of.push((l[0].0, l[1].0));
                }
            }
        }
        let mut found = 0;
        for lines in between.values() {
            for (i, a) in lines.iter().enumerate() {
                let more = lines[i + 1..].iter();
                found += more.filter(|b| (a.0 - b.0) * (a.1 - b.1) < 0.0).count();
            }
        }
        found
    }
}
