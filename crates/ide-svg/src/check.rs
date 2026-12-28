//! The structural check of a parsed document: a short list of elements
//! and attributes, and bounds on everything that costs time to draw.

use std::collections::HashMap;

use resvg::usvg::roxmltree::{Document, Node, NodeType};
use svgtypes::{PathParser, PathSegment, Transform};

use crate::{
    Load, MAX_CHAIN, MAX_CLOSES, MAX_COMMANDS, MAX_DEPTH, MAX_ELEMENTS, MAX_REFERENCES,
    MAX_SEGMENTS, MAX_STOPS, MAX_VALUE, MAX_VIEW, Refusal,
};

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// Largest coordinate, length or radius.
const MAX_NUMBER: f64 = 100_000.0;

/// Segments one curve becomes at the largest size drawn.
const CURVE: u64 = 16;
/// A dash must be at least this part of the box, so that a dashed line
/// has a bounded number of pieces.
const SHORTEST_DASH: f64 = 1.0 / 64.0;
/// Pieces one segment of a dashed line can become: the area anything may
/// reach is four boxes wide, about six across.
const DASHES: u64 = 6 * 64;

/// Scale factors a transform may have.
const SCALES: std::ops::RangeInclusive<f64> = 0.001..=1000.0;

/// Attributes that describe a document and draw nothing.
const DESCRIBING: &[&str] = &[
    "id",
    "class",
    "version",
    "role",
    "focusable",
    "baseProfile",
    "enable-background",
    "preserveAspectRatio",
];

/// Presentation attributes with a value from a fixed set, a colour or a
/// number: the renderer ignores what it cannot read.
const PLAIN: &[&str] = &[
    "color",
    "clip-rule",
    "display",
    "fill-opacity",
    "fill-rule",
    "opacity",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "vector-effect",
    "visibility",
];

fn is_shape(name: &str) -> bool {
    matches!(
        name,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon"
    )
}

fn is_gradient(name: &str) -> bool {
    matches!(name, "linearGradient" | "radialGradient")
}

fn is_container(name: &str) -> bool {
    matches!(name, "svg" | "g" | "defs" | "clipPath")
}

/// The geometry attributes of an element, all plain numbers.
fn geometry(element: &str) -> &'static [&'static str] {
    match element {
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        _ => &[],
    }
}

/// Gradient coordinates may be fractions or percentages.
fn gradient_geometry(element: &str) -> &'static [&'static str] {
    match element {
        "linearGradient" => &["x1", "y1", "x2", "y2"],
        "radialGradient" => &["cx", "cy", "r", "fx", "fy", "fr"],
        "stop" => &["offset"],
        _ => &[],
    }
}

/// Whether a coordinate or length is small enough to compute with. The
/// renderer approximates an arc with a number of curves that grows with
/// its radius, and does not end for enormous ones.
fn near(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_NUMBER
}

fn number(name: &str, value: &str) -> Result<f64, Refusal> {
    let text = value.trim();
    text.strip_suffix("px")
        .unwrap_or(text)
        .parse::<f64>()
        .ok()
        .filter(|v| near(*v))
        .ok_or_else(|| {
            Refusal::named(
                "has a value that is not a plain number, or is too large, in",
                name,
            )
        })
}

fn fraction(name: &str, value: &str) -> Result<(), Refusal> {
    let text = value.trim();
    number(name, text.strip_suffix('%').unwrap_or(text)).map(|_| ())
}

struct Checker {
    /// The longer side of the box.
    side: f64,
    elements: usize,
    commands: usize,
    references: usize,
    /// `id` to element, of what may be referred to.
    targets: HashMap<String, usize>,
    /// What each element with an id, or inside one, refers to: indices
    /// into `nodes`.
    nodes: Vec<Element>,
}

/// One element as counted.
#[derive(Default)]
struct Element {
    /// The nearest enclosing gradient or `clipPath`, or itself.
    owner: Option<usize>,
    refers: Vec<String>,
    own: Load,
}

/// Check the document and count what drawing it takes.
pub(crate) fn document(document: &Document<'_>) -> Result<Load, Refusal> {
    let root = document.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG) {
        return Err(Refusal::new("not an SVG document"));
    }
    let mut checker = Checker {
        side: view(&root)?,
        elements: 0,
        commands: 0,
        references: 0,
        targets: HashMap::new(),
        nodes: Vec::new(),
    };
    // The walk keeps its own stack: a hostile depth is refused, not
    // followed.
    let mut waiting: Vec<(Node<'_, '_>, usize, Option<usize>)> = vec![(root, 1, None)];
    for sibling in document.root().children() {
        if sibling.node_type() == NodeType::PI {
            return Err(Refusal::new("has a processing instruction"));
        }
    }
    while let Some((node, depth, owner)) = waiting.pop() {
        let index = checker.element(&node, depth, owner)?;
        let inner = checker.nodes[index].owner;
        for child in node.children() {
            match child.node_type() {
                NodeType::Element => waiting.push((child, depth + 1, inner)),
                NodeType::PI => return Err(Refusal::new("has a processing instruction")),
                NodeType::Text => {
                    let describing = matches!(node.tag_name().name(), "title" | "desc");
                    if !describing && !child.text().unwrap_or("").trim().is_empty() {
                        return Err(Refusal::new("has text between its elements"));
                    }
                }
                NodeType::Comment | NodeType::Root => {}
            }
        }
    }
    checker.total()
}

/// The root's box: its longer side.
fn view(root: &Node<'_, '_>) -> Result<f64, Refusal> {
    let bounded = |v: f64| {
        if v > 0.0 && v <= MAX_VIEW {
            Ok(v)
        } else {
            Err(Refusal::new(format!(
                "its size must be over 0 and at most {MAX_VIEW} units"
            )))
        }
    };
    let mut sizes = [None, None];
    for (i, name) in ["width", "height"].into_iter().enumerate() {
        if let Some(value) = root.attribute(name)
            // Icons for the web are often `1em` or `100%` of nothing: the
            // box then decides.
            && !value.trim().ends_with("em")
            && !value.trim().ends_with('%')
        {
            sizes[i] = Some(bounded(number(name, value)?)?);
        }
    }
    let Some(text) = root.attribute("viewBox") else {
        return match sizes {
            [Some(w), Some(h)] => Ok(w.max(h)),
            _ => Err(Refusal::new("has no viewBox and no size")),
        };
    };
    let parts: Vec<f64> = text
        .split([' ', ',', '\t', '\n', '\r'])
        .filter(|p| !p.is_empty())
        .take(5)
        .map(|p| number("viewBox", p))
        .collect::<Result<_, _>>()?;
    let [x, y, w, h] = parts[..] else {
        return Err(Refusal::new("its viewBox is not four numbers"));
    };
    if x.abs() > MAX_VIEW || y.abs() > MAX_VIEW {
        return Err(Refusal::new("its viewBox starts too far away"));
    }
    Ok(bounded(w)?.max(bounded(h)?))
}

impl Checker {
    /// Check one element and its attributes; returns its index.
    fn element(
        &mut self,
        node: &Node<'_, '_>,
        depth: usize,
        owner: Option<usize>,
    ) -> Result<usize, Refusal> {
        let name = node.tag_name().name();
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(Refusal::new(format!("more than {MAX_ELEMENTS} elements")));
        }
        if depth > MAX_DEPTH {
            return Err(Refusal::new(format!("nested more than {MAX_DEPTH} deep")));
        }
        let known = is_shape(name)
            || is_gradient(name)
            || is_container(name)
            || matches!(name, "stop" | "title" | "desc");
        if !known || node.tag_name().namespace() != Some(SVG) || (name == "svg" && depth > 1) {
            return Err(Refusal::named("uses the element", name));
        }
        let index = self.nodes.len();
        let referable = is_gradient(name) || name == "clipPath";
        let mut element = Element {
            owner: if referable { Some(index) } else { owner },
            ..Element::default()
        };
        if is_gradient(name) && node.children().filter(Node::is_element).count() > MAX_STOPS {
            return Err(Refusal::new(format!(
                "a gradient has more than {MAX_STOPS} stops"
            )));
        }
        if is_shape(name) {
            element.own.shapes = 1;
            element.own.segments = 4 * CURVE;
        }
        let mut dashed = false;
        for attribute in node.attributes() {
            let (key, value) = (attribute.name(), attribute.value());
            if value.len() > MAX_VALUE {
                return Err(Refusal::named("has a value that is too long in", key));
            }
            match attribute.namespace() {
                None => {}
                Some(XML) => continue,
                Some(XLINK) if key == "href" => {}
                Some(_) => return Err(Refusal::named("uses the attribute", key)),
            }
            match key {
                "href" if is_gradient(name) => {
                    let id = value
                        .trim()
                        .strip_prefix('#')
                        .ok_or_else(|| Refusal::new("refers to something outside itself"))?;
                    self.refer(&mut element, id)?;
                }
                "fill" | "stroke" if !is_gradient(name) => {
                    self.paint(&mut element, value)?;
                }
                "clip-path" if is_shape(name) || matches!(name, "g" | "clipPath") => {
                    if value.trim() != "none" {
                        let id = local(value)
                            .ok_or_else(|| Refusal::new("refers to something outside itself"))?;
                        self.refer(&mut element, id)?;
                        element.own.layers += 1;
                    }
                }
                "transform" if is_shape(name) || matches!(name, "g" | "clipPath") => {
                    transform(value)?;
                }
                "gradientTransform" if is_gradient(name) => transform(value)?,
                "gradientUnits" | "spreadMethod" if is_gradient(name) => {}
                "clipPathUnits" if name == "clipPath" => {}
                "stroke-width" => {
                    let width = number(key, value)?;
                    if !(0.0..=self.side).contains(&width) {
                        return Err(Refusal::new("a line is wider than its box"));
                    }
                }
                "stroke-dasharray" => {
                    if value.trim() != "none" {
                        self.dashes(value)?;
                        dashed = true;
                    }
                }
                "d" if name == "path" => {
                    element.own.segments = self.path(value)?;
                }
                "points" if matches!(name, "polyline" | "polygon") => {
                    element.own.segments = self.points(value)?;
                }
                "viewBox" | "width" | "height" | "x" | "y" if name == "svg" => {}
                _ if geometry(name).contains(&key) => {
                    number(key, value)?;
                }
                _ if gradient_geometry(name).contains(&key) => fraction(key, value)?,
                "opacity" if name != "stop" => element.own.layers += 1,
                _ if DESCRIBING.contains(&key) || PLAIN.contains(&key) => {
                    if value.contains("url(") {
                        return Err(Refusal::named("refers to something in", key));
                    }
                }
                _ if key.starts_with("data-") || key.starts_with("aria-") => {}
                _ => return Err(Refusal::named("uses the attribute", key)),
            }
        }
        if let Some(id) = node.attribute("id")
            && self.targets.insert(id.to_owned(), index).is_some()
        {
            return Err(Refusal::named("uses an id twice:", id));
        }
        // A dashed line can be set on a group, for everything in it.
        if dashed {
            if !is_shape(name) {
                return Err(Refusal::new("sets dashes on a group"));
            }
            element.own.segments *= DASHES;
        }
        self.nodes.push(element);
        Ok(index)
    }

    fn refer(&mut self, element: &mut Element, id: &str) -> Result<(), Refusal> {
        self.references += 1;
        if self.references > MAX_REFERENCES {
            return Err(Refusal::new(format!(
                "more than {MAX_REFERENCES} references"
            )));
        }
        element.refers.push(id.to_owned());
        Ok(())
    }

    /// `fill` and `stroke`: a colour, a keyword, or a gradient of this
    /// document.
    fn paint(&mut self, element: &mut Element, value: &str) -> Result<(), Refusal> {
        if !value.contains("url(") {
            return Ok(());
        }
        let id = local(value).ok_or_else(|| Refusal::new("refers to something outside itself"))?;
        self.refer(element, id)
    }

    fn dashes(&self, value: &str) -> Result<(), Refusal> {
        let mut count = 0;
        for part in value
            .split([' ', ',', '\t', '\n', '\r'])
            .filter(|p| !p.is_empty())
        {
            count += 1;
            let dash = number("stroke-dasharray", part)?;
            if count > 8 || dash < self.side * SHORTEST_DASH {
                return Err(Refusal::new("its dashes are too many or too short"));
            }
        }
        Ok(())
    }

    fn command(&mut self) -> Result<(), Refusal> {
        self.commands += 1;
        if self.commands > MAX_COMMANDS {
            return Err(Refusal::new(format!(
                "more than {MAX_COMMANDS} path commands"
            )));
        }
        Ok(())
    }

    /// The segments of path data.
    fn path(&mut self, data: &str) -> Result<u64, Refusal> {
        let mut segments = 0;
        let mut closes = 0;
        for segment in PathParser::from(data) {
            self.command()?;
            let segment = segment.map_err(|_| Refusal::new("has path data that cannot be read"))?;
            closes = match segment {
                PathSegment::ClosePath { .. } => closes + 1,
                _ => 0,
            };
            if closes > MAX_CLOSES {
                return Err(Refusal::new(format!(
                    "closes a path more than {MAX_CLOSES} times in a row"
                )));
            }
            let (numbers, count): ([f64; 6], u64) = match segment {
                PathSegment::MoveTo { x, y, .. } | PathSegment::LineTo { x, y, .. } => {
                    ([x, y, 0.0, 0.0, 0.0, 0.0], 1)
                }
                PathSegment::HorizontalLineTo { x, .. } => ([x, 0.0, 0.0, 0.0, 0.0, 0.0], 1),
                PathSegment::VerticalLineTo { y, .. } => ([y, 0.0, 0.0, 0.0, 0.0, 0.0], 1),
                PathSegment::ClosePath { .. } => ([0.0; 6], 1),
                PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                    ..
                } => ([x1, y1, x2, y2, x, y], CURVE),
                PathSegment::SmoothCurveTo { x2, y2, x, y, .. } => {
                    ([x2, y2, x, y, 0.0, 0.0], CURVE)
                }
                PathSegment::Quadratic { x1, y1, x, y, .. } => ([x1, y1, x, y, 0.0, 0.0], CURVE),
                PathSegment::SmoothQuadratic { x, y, .. } => ([x, y, 0.0, 0.0, 0.0, 0.0], CURVE),
                // An arc becomes up to 5 curves, more for a radius beyond
                // any box.
                PathSegment::EllipticalArc {
                    rx,
                    ry,
                    x_axis_rotation,
                    x,
                    y,
                    ..
                } => (
                    [rx, ry, x_axis_rotation, x, y, 0.0],
                    if rx.abs().max(ry.abs()) > MAX_VIEW {
                        12 * CURVE
                    } else {
                        5 * CURVE
                    },
                ),
            };
            if !numbers.into_iter().all(near) {
                return Err(Refusal::new(
                    "has path data with a number that is too large",
                ));
            }
            segments += count;
        }
        Ok(segments)
    }

    fn points(&mut self, value: &str) -> Result<u64, Refusal> {
        let mut segments = 0;
        for (x, y) in svgtypes::PointsParser::from(value) {
            self.command()?;
            if !near(x) || !near(y) {
                return Err(Refusal::new("has points that are too far away"));
            }
            segments += 1;
        }
        Ok(segments)
    }

    /// What everything costs, with what is referred to counted once per
    /// use. Refuses long chains, cycles and too many segments.
    fn total(&self) -> Result<Load, Refusal> {
        // The cost inside each gradient or clip, without its references.
        let mut inside: HashMap<usize, Load> = HashMap::new();
        let mut refers: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut total = Load::default();
        let mut uses: Vec<usize> = Vec::new();
        for element in &self.nodes {
            // A reference to nothing draws nothing.
            let targets = element
                .refers
                .iter()
                .filter_map(|id| self.targets.get(id).copied());
            match element.owner {
                Some(owner) => {
                    add(inside.entry(owner).or_default(), &element.own);
                    refers.entry(owner).or_default().extend(targets);
                }
                None => {
                    add(&mut total, &element.own);
                    uses.extend(targets);
                }
            }
        }
        // Chains from every gradient and clip, also those nothing uses.
        let owners: Vec<usize> = refers.keys().copied().collect();
        for start in owners {
            follow(start, &refers, 1)?;
        }
        // Each use draws what it names, and what that names.
        let mut waiting: Vec<usize> = uses;
        let mut followed = 0usize;
        while let Some(target) = waiting.pop() {
            followed += 1;
            if followed > MAX_REFERENCES * MAX_CHAIN {
                return Err(Refusal::new("its references multiply"));
            }
            if let Some(load) = inside.get(&target) {
                add(&mut total, load);
            }
            if let Some(next) = refers.get(&target) {
                waiting.extend(next);
            }
        }
        if total.segments > MAX_SEGMENTS as u64 {
            return Err(Refusal::new(format!(
                "more than {MAX_SEGMENTS} line segments"
            )));
        }
        Ok(total)
    }
}

/// Follow references from `from`; a chain over the bound is refused, and
/// a cycle is one.
fn follow(from: usize, refers: &HashMap<usize, Vec<usize>>, length: usize) -> Result<(), Refusal> {
    if length > MAX_CHAIN + 1 {
        return Err(Refusal::new(format!(
            "references more than {MAX_CHAIN} deep, or in a circle"
        )));
    }
    let mut seen: Vec<usize> = refers.get(&from).cloned().unwrap_or_default();
    seen.sort_unstable();
    seen.dedup();
    for next in seen {
        follow(next, refers, length + 1)?;
    }
    Ok(())
}

fn add(to: &mut Load, from: &Load) {
    to.shapes = to.shapes.saturating_add(from.shapes);
    to.segments = to.segments.saturating_add(from.segments);
    to.layers = to.layers.saturating_add(from.layers);
}

/// The id in `url(#id)`, with an optional fallback after it.
fn local(value: &str) -> Option<&str> {
    let inner = value.trim().strip_prefix("url(")?;
    let (inner, rest) = inner.split_once(')')?;
    if rest.contains("url(") {
        return None;
    }
    inner
        .trim()
        .trim_matches(['"', '\''])
        .strip_prefix('#')
        .filter(|id| !id.is_empty())
}

/// A transform must be finite and can be undone, and may not scale beyond
/// its bounds in any direction.
fn transform(value: &str) -> Result<(), Refusal> {
    let t: Transform = value
        .parse()
        .map_err(|_| Refusal::new("has a transform that cannot be read"))?;
    let finite = [t.a, t.b, t.c, t.d, t.e, t.f].iter().all(|v| v.is_finite());
    // The singular values of the 2 by 2 part.
    let sum = t.a * t.a + t.b * t.b + t.c * t.c + t.d * t.d;
    let determinant = t.a * t.d - t.b * t.c;
    let spread = (sum * sum - 4.0 * determinant * determinant)
        .max(0.0)
        .sqrt();
    let largest = ((sum + spread) / 2.0).sqrt();
    let smallest = determinant.abs() / largest;
    if !finite || !SCALES.contains(&largest) || !SCALES.contains(&smallest) {
        return Err(Refusal::new("has a transform out of bounds"));
    }
    Ok(())
}
