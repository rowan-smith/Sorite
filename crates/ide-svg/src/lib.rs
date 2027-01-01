//! The small SVG icons of appearance packs (P4-035, ADR 0065): checked
//! strictly, then drawn at one pixel size.
//!
//! An asset comes from someone's extension, so every byte is untrusted.
//! [`Icon::parse`] reads one bounded buffer: it refuses everything outside
//! a short list of elements and attributes, bounds what the rest can cost
//! before anything is drawn, and hands the same parsed document to the
//! renderer. Nothing here opens a file, looks for a font, reaches the
//! network or runs a program, and this crate has no unsafe code.
//!
//! The renderer cannot be interrupted, so the bounds are the protection:
//! a caller still draws on a thread of its own (the specification,
//! `docs/docs/architecture/appearance-packs.md`, sections 8 and 9).

#![forbid(unsafe_code)]

mod check;
mod markup;

pub use markup::element;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, Node, Tree};

/// Largest document read.
pub const MAX_BYTES: usize = 64 * 1024;
/// Largest `viewBox` side and declared size, in user units.
pub const MAX_VIEW: f64 = 1024.0;
pub const MAX_ELEMENTS: usize = 4096;
pub const MAX_DEPTH: usize = 16;
/// Path commands over the document.
pub const MAX_COMMANDS: usize = 32_768;
/// Times in a row that a path may be closed. The renderer's reader goes one
/// level deeper for each that changes nothing, and has no bound of its own:
/// some thousands of them would end the program.
pub const MAX_CLOSES: usize = 64;
/// Line segments after curves are flattened, over the document.
pub const MAX_SEGMENTS: usize = 65_536;
/// Longest attribute value.
pub const MAX_VALUE: usize = 16 * 1024;
/// Stops of one gradient.
pub const MAX_STOPS: usize = 32;
/// References (`href`, `url(#…)`) in the document, and how long a chain
/// of them may be.
pub const MAX_REFERENCES: usize = 64;
pub const MAX_CHAIN: usize = 4;
/// Largest side drawn, in pixels.
pub const MAX_PIXELS: u32 = 128;
/// Most work one drawing may take, in pixel operations as
/// [`Icon::cost`] estimates them.
pub const MAX_COST: u64 = 16 * 1024 * 1024;
/// How far outside its box anything may reach: the drawing stays in an
/// area this many times the box.
const REACH: f32 = 4.0;

/// Why an asset is refused. The text is Sorite's own; names from the
/// document are shortened and plain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(String);

impl Refusal {
    fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }

    /// `why`, with a name from the document that cannot carry control or
    /// direction characters, or a long text.
    fn named(why: &str, name: &str) -> Self {
        let name: String = name
            .chars()
            .take(40)
            .map(|c| if c.is_ascii_graphic() { c } else { '?' })
            .collect();
        Self(format!("{why} `{name}`"))
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// What the document would cost to draw, counted before drawing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Load {
    /// Shapes drawn, with those inside clips once per use.
    shapes: u64,
    segments: u64,
    /// Groups that need a layer of their own (opacity, clips).
    layers: u64,
}

/// A checked icon.
#[derive(Debug)]
pub struct Icon {
    tree: Tree,
    load: Load,
    /// Estimated memory of the parsed document.
    bytes: usize,
}

/// A drawn icon: square, premultiplied RGBA, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    pub side: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    /// The shape alone, white where it is drawn: a frontend colours it
    /// with a theme's role.
    pub fn into_mask(mut self) -> Self {
        for pixel in self.rgba.chunks_exact_mut(4) {
            let alpha = pixel[3];
            pixel[..3].fill(alpha);
        }
        self
    }

    /// Whether everything drawn is black: an icon that leaves its colour to
    /// what is around it, or says nothing about it.
    pub fn is_black(&self) -> bool {
        self.rgba
            .chunks_exact(4)
            .all(|pixel| pixel[..3].iter().all(|c| *c <= 8))
    }
}

/// The bounded document that `bytes` are, not yet checked.
fn document(bytes: &[u8]) -> Result<usvg::roxmltree::Document<'_>, Refusal> {
    if bytes.len() > MAX_BYTES {
        return Err(Refusal::new(format!(
            "larger than {} KiB",
            MAX_BYTES / 1024
        )));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Refusal::new("not UTF-8 text"))?;
    usvg::roxmltree::Document::parse_with_options(
        text,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            // Elements, and text and comments between them.
            nodes_limit: MAX_ELEMENTS as u32 * 4,
            ..usvg::roxmltree::ParsingOptions::default()
        },
    )
    .map_err(|e| match e {
        usvg::roxmltree::Error::DtdDetected => Refusal::new("has a document type"),
        usvg::roxmltree::Error::NodesLimitReached => Refusal::new("has too many elements"),
        _ => Refusal::new("not well-formed XML"),
    })
}

/// What a checked icon is made of, for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    /// Its `viewBox`, or its size where it has none.
    pub view: String,
    /// The colours written in it, each once, in their order; at most
    /// [`MAX_COLOURS`]. Black is left out where it is only the default.
    pub colours: Vec<String>,
}

/// Most colours named by [`describe`].
pub const MAX_COLOURS: usize = 8;

/// Check `bytes` and say what is in them, without drawing.
pub fn describe(bytes: &[u8]) -> Result<Described, Refusal> {
    let document = document(bytes)?;
    check::document(&document)?;
    let root = document.root_element();
    let view = match root.attribute("viewBox") {
        Some(view) => view.split_whitespace().collect::<Vec<_>>().join(" "),
        None => ["width", "height"]
            .map(|side| root.attribute(side).unwrap_or("?").trim())
            .join(" × "),
    };
    let mut colours: Vec<String> = Vec::new();
    for node in document
        .descendants()
        .filter(usvg::roxmltree::Node::is_element)
    {
        for name in ["fill", "stroke", "stop-color", "color"] {
            let Some(value) = node.attribute(name).map(str::trim) else {
                continue;
            };
            let colour = !value.is_empty()
                && value.len() <= 64
                && !value.starts_with("url(")
                && !matches!(value, "none" | "inherit" | "transparent");
            if colour && colours.len() < MAX_COLOURS && !colours.iter().any(|c| c == value) {
                colours.push(value.chars().filter(|c| !c.is_control()).collect());
            }
        }
    }
    Ok(Described { view, colours })
}

impl Icon {
    /// Check `bytes` and keep what is needed to draw them.
    pub fn parse(bytes: &[u8]) -> Result<Self, Refusal> {
        let document = document(bytes)?;
        let load = check::document(&document)?;
        let tree = Tree::from_xmltree(
            &document,
            &usvg::Options::default(),
            &usvg::Resolvers::default(),
        )
        .map_err(|_| Refusal::new("cannot be drawn"))?;
        within_reach(&tree)?;
        let bytes = 1024 + load.shapes as usize * 512 + load.segments as usize * 16;
        Ok(Self { tree, load, bytes })
    }

    /// Estimated memory this holds, for a cache measured in bytes.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The most pixel operations drawing at `side` pixels can take: each
    /// shape and layer may cover every pixel, and each segment crosses at
    /// most `side` rows.
    pub fn cost(&self, side: u32) -> u64 {
        let side = u64::from(side);
        let area = side * side;
        (self.load.shapes + 2 * self.load.layers) * area + self.load.segments * side
    }

    /// Draw the icon `side` pixels wide and high, centred when its box is
    /// not square.
    pub fn draw(&self, side: u32) -> Result<Raster, Refusal> {
        if side == 0 || side > MAX_PIXELS {
            return Err(Refusal::new(format!(
                "cannot be drawn at {side} pixels: 1 to {MAX_PIXELS}"
            )));
        }
        if self.cost(side) > MAX_COST {
            return Err(Refusal::new("too much to draw"));
        }
        let mut pixels = Pixmap::new(side, side).ok_or_else(|| Refusal::new("cannot be drawn"))?;
        let size = self.tree.size();
        let side_units = size.width().max(size.height());
        let scale = side as f32 / side_units;
        let transform = Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            (side_units - size.width()) * scale / 2.0,
            (side_units - size.height()) * scale / 2.0,
        );
        resvg::render(&self.tree, transform, &mut pixels.as_mut());
        Ok(Raster {
            side,
            rgba: pixels.take(),
        })
    }
}

/// Nothing may be drawn far outside the box, where only the renderer
/// would see it.
fn within_reach(tree: &Tree) -> Result<(), Refusal> {
    let size = tree.size();
    let margin = |side: f32| side * (REACH - 1.0) / 2.0;
    let (mx, my) = (margin(size.width()), margin(size.height()));
    let inside = |r: usvg::Rect| {
        [r.left(), r.top(), r.right(), r.bottom()]
            .iter()
            .all(|v| v.is_finite())
            && r.left() >= -mx
            && r.top() >= -my
            && r.right() <= size.width() + mx
            && r.bottom() <= size.height() + my
    };
    // At most `MAX_DEPTH` groups deep, and no node twice except a clip
    // used more than once, which the reference bound covers.
    let mut waiting: Vec<&usvg::Group> = vec![tree.root()];
    while let Some(group) = waiting.pop() {
        for node in group.children() {
            if let Node::Group(inner) = node {
                waiting.push(inner);
            } else if !node.abs_stroke_bounding_box().is_none_or(inside) {
                return Err(Refusal::new("draws far outside its box"));
            }
        }
    }
    Ok(())
}
