//! A graph as text that other tools read.

use std::collections::BTreeMap;
use std::fmt::Write;

use ide_contracts::graph::{Basis, Graph, Relation};
use serde_json::json;

use crate::layout::{Layout, NODE_H, NODE_W};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Svg,
    Json,
    /// Of Graphviz.
    Dot,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Svg, Self::Json, Self::Dot];

    pub fn label(self) -> &'static str {
        match self {
            Self::Svg => "SVG Image",
            Self::Json => "JSON",
            Self::Dot => "Graphviz DOT",
        }
    }

    pub fn ending(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Json => "json",
            Self::Dot => "dot",
        }
    }
}

/// What somebody who gets the file will learn from it, for a question
/// before it is written. Paths are never in it.
pub fn holds(graph: &Graph) -> String {
    let versions = graph.nodes.iter().filter(|n| n.version.is_some()).count();
    let groups = graph.nodes.iter().filter(|n| n.group.is_some()).count();
    let mut text = format!("The names of {} projects and packages", graph.nodes.len());
    if versions > 0 {
        let _ = write!(text, ", {versions} with their versions");
    }
    if groups > 0 {
        let _ = write!(text, ", {groups} with their groups");
    }
    let _ = write!(text, ", and {} relations between them.", graph.edges.len());
    text
}

pub fn write(graph: &Graph, layout: &Layout, format: Format) -> String {
    match format {
        Format::Svg => svg(graph, layout),
        Format::Json => as_json(graph),
        Format::Dot => dot(graph),
    }
}

fn relation(r: Relation) -> &'static str {
    match r {
        Relation::Uses => "uses",
        Relation::Development => "development",
        Relation::Build => "build",
        Relation::Optional => "optional",
        Relation::Provided => "provided",
        Relation::Calls => "calls",
        Relation::Extends => "extends",
        Relation::Implements => "implements",
        Relation::ManyToOne => "manyToOne",
        Relation::OneToOne => "oneToOne",
        Relation::PartOf => "partOf",
    }
}

/// Nodes by their keys, so that the order in the file says nothing.
fn as_json(graph: &Graph) -> String {
    let nodes: Vec<_> = (graph.nodes.iter())
        .map(|n| {
            let mut one = json!({"key": n.key, "name": n.name, "kind": n.kind.label()});
            if let Some(g) = &n.group {
                one["group"] = json!(g);
            }
            if let Some(v) = &n.version {
                one["version"] = json!(v);
            }
            one
        })
        .collect();
    let edges: Vec<_> = (graph.edges.iter())
        .map(|e| {
            let (from, to) = (&graph.nodes[e.from].key, &graph.nodes[e.to].key);
            let mut one = json!({"from": from, "to": to, "relation": relation(e.relation), "basis": e.basis.label()});
            if let Some(a) = &e.asked {
                one["asked"] = json!(a);
            }
            one
        })
        .collect();
    let all = json!({
        "format": "sorite-graph",
        "version": ide_contracts::graph::VERSION,
        "nodes": nodes,
        "edges": edges,
        "gaps": graph.gaps,
        "cut": graph.cut,
    });
    let mut text = serde_json::to_string_pretty(&all).unwrap_or_default();
    text.push('\n');
    text
}

/// In quotes, as DOT has it. A backslash would begin an escape there.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn label(graph: &Graph, n: usize) -> String {
    let node = &graph.nodes[n];
    match &node.version {
        Some(v) => format!("{} {v}", node.name),
        None => node.name.clone(),
    }
}

fn dot(graph: &Graph) -> String {
    let mut out = String::from("digraph dependencies {\n  node [shape=box];\n");
    let mut groups: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
    for (i, n) in graph.nodes.iter().enumerate() {
        groups.entry(n.group.as_deref()).or_default().push(i);
    }
    for (i, (group, nodes)) in groups.iter().enumerate() {
        let indent = match group {
            Some(g) => {
                let _ = writeln!(out, "  subgraph cluster_{i} {{\n    label={};", quoted(g));
                "    "
            }
            None => "  ",
        };
        for &n in nodes {
            let _ = writeln!(out, "{indent}n{n} [label={}];", quoted(&label(graph, n)));
        }
        if group.is_some() {
            out.push_str("  }\n");
        }
    }
    for e in &graph.edges {
        let mut words = Vec::new();
        if e.relation != Relation::Uses {
            words.push(format!("label={}", quoted(relation(e.relation))));
        }
        if e.basis == Basis::Inferred {
            words.push("style=dashed".to_owned());
        }
        let _ = match words.is_empty() {
            true => writeln!(out, "  n{} -> n{};", e.from, e.to),
            false => writeln!(out, "  n{} -> n{} [{}];", e.from, e.to, words.join(", ")),
        };
    }
    out.push_str("}\n");
    out
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Black on white, so that it can be read wherever it is put.
fn svg(graph: &Graph, layout: &Layout) -> String {
    const PAD: f32 = 16.0;
    let (w, h) = (layout.width + 2.0 * PAD, layout.height + 2.0 * PAD);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"sans-serif\" font-size=\"12\">\n<title>Dependencies</title>\n<defs><marker id=\"a\" viewBox=\"0 0 8 8\" refX=\"8\" refY=\"4\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto\"><path d=\"M0 0L8 4L0 8z\" fill=\"#555\"/></marker></defs>\n<rect width=\"{w}\" height=\"{h}\" fill=\"#fff\"/>\n"
    );
    let guessed: std::collections::BTreeSet<(usize, usize)> = (graph.edges.iter())
        .filter(|e| e.basis == Basis::Inferred)
        .map(|e| (e.from, e.to))
        .collect();
    for (e, ends) in layout.edges.iter().enumerate() {
        let dashed = match guessed.contains(ends) {
            true => " stroke-dasharray=\"4 3\"",
            false => "",
        };
        let points: Vec<String> = (layout.line(e).iter())
            .map(|(x, y)| format!("{},{}", x + PAD, y + PAD))
            .collect();
        let _ = writeln!(
            out,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"#555\" marker-end=\"url(#a)\"{dashed}/>",
            points.join(" ")
        );
    }
    for (n, b) in layout.nodes.iter().enumerate() {
        let (x, y) = (b.x + PAD, b.y + PAD);
        let whole = label(graph, n);
        let mut short: String = whole.chars().take(24).collect();
        if short.len() < whole.len() {
            short.push('…');
        }
        let _ = writeln!(
            out,
            "<g><title>{}</title><rect x=\"{x}\" y=\"{y}\" width=\"{NODE_W}\" height=\"{NODE_H}\" rx=\"4\" fill=\"#f5f5f5\" stroke=\"#555\"/><text x=\"{}\" y=\"{}\">{}</text></g>",
            escaped(&whole),
            x + 8.0,
            y + 17.0,
            escaped(&short)
        );
    }
    out.push_str("</svg>\n");
    out
}
