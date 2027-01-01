//! Laid-out pieces of lines, cached by content.
//!
//! A piece is a whole line, or a bounded chunk of a very long line. The
//! cache key is the content that decides the result (display text, colours,
//! wrap width, style), so scrolling back to a line or showing the same line
//! in two views costs a lookup, and an edit lays out only the lines it
//! changed.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use parley::{
    Affinity, Cluster, Cursor, FontContext, FontFamily, FontFeatures, Layout, LayoutContext,
    LineHeight, OverflowWrap, PositionedLayoutItem, Selection, StyleProperty,
};

use crate::atlas::{Atlas, GlyphKey, Slot};
use crate::{LineDeco, Rgba};

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Font size in physical pixels.
    pub font_px: f32,
    /// Height of one row in physical pixels (whole pixels).
    pub row_h: f32,
    /// CSS-style family list.
    pub family: String,
    pub tab_width: usize,
    /// Draw a font's ligatures (`=>` as one arrow).
    pub ligatures: bool,
}

/// Row height as a multiple of the font size, unless another is asked for.
pub const LINE_HEIGHT: f32 = 1.45;

impl Style {
    pub fn new(font_px: f32) -> Self {
        Self {
            font_px,
            row_h: (font_px * LINE_HEIGHT).round(),
            // Named monospace fonts of each system first: an emoji font
            // can cover digits, `#`, `*` and the space (Apple Color Emoji
            // does), so it must not come before the text font. Emoji before
            // the generic family: a system's monospace set can hold a
            // monochrome font that covers emoji. The colour emoji fonts of
            // Windows and macOS are named too, where the generic `emoji`
            // finds none.
            family: "JetBrains Mono, Menlo, Consolas, DejaVu Sans Mono, Liberation Mono, emoji, Segoe UI Emoji, Apple Color Emoji, monospace"
                .into(),
            tab_width: 4,
            ligatures: true,
        }
    }

    /// Try the family `name` before the others. It has no quotes in it.
    pub fn prefer(&mut self, name: &str) {
        self.family = format!("\"{name}\", {}", self.family);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Colors {
    pub bg: Rgba,
    pub fg: Rgba,
    pub gutter_bg: Rgba,
    pub gutter_fg: Rgba,
    pub selection: Rgba,
    pub caret: Rgba,
    pub current_line: Rgba,
    pub hint: Rgba,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            bg: [0x1e, 0x1f, 0x22, 0xff],
            fg: [0xbc, 0xbe, 0xc4, 0xff],
            gutter_bg: [0x1e, 0x1f, 0x22, 0xff],
            gutter_fg: [0x6f, 0x73, 0x7a, 0xff],
            selection: [0x21, 0x42, 0x83, 0xff],
            caret: [0xce, 0xd0, 0xd6, 0xff],
            current_line: [0x26, 0x28, 0x2e, 0xff],
            hint: [0x86, 0x8a, 0x91, 0xff],
        }
    }
}

/// Zero-width space: a break opportunity the bidi algorithm ignores.
const GAP: char = '\u{200B}';

/// White space that hangs at the end of a row (UAX #14 class SP and the
/// other spaces that are not glue), and tabs (shown as spaces).
fn hangs(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{1680}' | '\u{205F}' | '\u{3000}')
        || ('\u{2000}'..='\u{200A}').contains(&c) && c != '\u{2007}'
}

/// Display text that is not document text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ins {
    /// Document byte (relative to the piece) it is shown at.
    pub at: usize,
    pub len: usize,
    pub caret_before: bool,
    /// The spaces a tab expands to after its first.
    pub pad: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PGlyph {
    pub x: f32,
    pub y: f32,
    pub slot: Slot,
    pub color: Rgba,
}

/// What a piece of a long line is laid out with besides its own text, so
/// that it looks exactly as it does inside the unbroken line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Context {
    /// Format characters that restore the line's direction where the
    /// shaped text starts: a mark for the paragraph direction, then the
    /// embeddings, overrides and isolates still open there.
    pub prefix: String,
    /// Text of the line just before the piece, shaped with it and not shown.
    pub before: String,
    /// Text just after the piece, likewise.
    pub after: String,
    /// Tab column (modulo the tab width) where the piece starts.
    pub col: usize,
    /// Soft wrap only: the text continues past what was passed, and the
    /// piece ends at the start of its last row that begins at or before
    /// this byte of it. Rows after that are the next piece's.
    pub row_cut: Option<usize>,
}

pub(crate) struct Laid {
    /// First document byte of the piece in its line.
    pub base: usize,
    /// Document bytes of the piece (its own text, without context).
    pub len: usize,
    pub text: String,
    /// Display bytes of `text` that are the piece's own.
    own: Range<usize>,
    /// Position of the piece's own text in the layout.
    x0: f32,
    y0: f32,
    pub ins: Vec<Ins>,
    pub layout: Layout<Rgba>,
    pub width: f32,
    pub rows: u32,
    pub glyphs: Vec<PGlyph>,
    /// Underlines: x, y, width, colour. Squiggles and strikes are drawn
    /// as runs of these.
    pub under: Vec<(f32, f32, f32, Rgba)>,
    /// Tinted backgrounds: x, y, width, height, colour.
    pub back: Vec<(f32, f32, f32, f32, Rgba)>,
    row_h: f32,
    /// The piece ends inside a row: everything read fits on its first row.
    pub(crate) forced: bool,
}

impl Laid {
    /// Display byte of a document byte (relative to the piece).
    pub fn to_disp(&self, doc: usize) -> usize {
        let mut out = doc;
        for i in &self.ins {
            if i.at < doc || (i.at == doc && !i.caret_before) {
                out += i.len;
            }
        }
        out
    }

    /// Display byte where document byte `doc` ends: before anything
    /// inserted there.
    fn to_disp_end(&self, doc: usize) -> usize {
        doc + self
            .ins
            .iter()
            .filter(|i| i.at < doc)
            .map(|i| i.len)
            .sum::<usize>()
    }

    /// Document byte (relative to the piece) of a display byte. A position
    /// inside inserted text maps to where that text is anchored.
    pub fn to_doc(&self, disp: usize) -> usize {
        let mut shift = 0;
        for i in &self.ins {
            let start = i.at + shift;
            if disp <= start {
                break;
            }
            if disp < start + i.len {
                return i.at;
            }
            shift += i.len;
        }
        disp - shift
    }

    fn clamp(&self, disp: usize) -> usize {
        disp.clamp(self.own.start, self.own.end)
    }

    fn cursor(&self, doc: usize, upstream: bool) -> Cursor {
        let (at, affinity) = if upstream {
            (self.to_disp_end(doc), Affinity::Upstream)
        } else {
            (self.to_disp(doc), Affinity::Downstream)
        };
        // The start of a piece belongs to the piece, whichever side.
        let at = self.clamp(at);
        Cursor::from_byte_index(&self.layout, at, affinity)
    }

    /// Caret rectangle of a document byte: x, top, height.
    pub fn caret(&self, doc: usize, upstream: bool) -> (f32, f32, f32) {
        if self.text.is_empty() {
            return (0.0, 0.0, self.row_h);
        }
        let cursor = self.cursor(doc, upstream);
        let b = cursor.geometry(&self.layout, 1.0);
        let (mut x, mut y) = (b.x0 as f32, b.y0 as f32);
        // The caret belongs to the row of the character it attaches to.
        // Parley takes the visual neighbour of that character, which for
        // the first character on a row is the last one on the row before:
        // in mixed-direction text that put a caret on the wrong row, and
        // where it did depended on where the line was cut. Keep Parley's
        // answer on the character's own row; otherwise use the
        // character's own edge (its leading edge after the caret, its
        // trailing edge before it).
        let at = cursor.index();
        let (cluster, leading) = match cursor.affinity() {
            Affinity::Upstream if at > 0 => (Cluster::from_byte_index(&self.layout, at - 1), false),
            _ => (Cluster::from_byte_index(&self.layout, at), true),
        };
        if let Some(c) = cluster {
            let m = c.line().metrics();
            let top = f32::min(m.block_min_coord, m.content_block_min_coord);
            let row = |y: f32| (y / self.row_h).floor();
            if row(y) != row(top) {
                let left = c.visual_offset().unwrap_or_default();
                x = if leading != c.is_rtl() {
                    left
                } else {
                    left + c.advance()
                };
                y = top;
            }
        }
        let row = (y / self.row_h).floor().max(0.0);
        (x - self.x0, row * self.row_h - self.y0, self.row_h)
    }

    /// Document byte nearest to a point.
    pub fn hit(&self, x: f32, y: f32) -> (usize, bool) {
        if self.text.is_empty() {
            return (0, false);
        }
        let y = y.clamp(0.0, self.rows as f32 * self.row_h - 1.0) + self.y0;
        let x = x.max(0.0) + self.x0;
        let c = Cursor::from_point(&self.layout, x, y);
        let at = self.clamp(c.index());
        let up = c.affinity() == Affinity::Upstream && at == c.index();
        (self.to_doc(at).min(self.len), up)
    }

    /// Rectangles (x, y, w, h) covering document bytes `a..b`.
    pub fn range_rects(&self, a: usize, b: usize, mut f: impl FnMut(f32, f32, f32, f32)) {
        if self.text.is_empty() || a >= b {
            return;
        }
        // A tab that ends the range takes its whole width.
        let tab: usize = self
            .ins
            .iter()
            .filter(|i| i.at == b && i.pad)
            .map(|i| i.len)
            .sum();
        self.disp_rects(self.to_disp(a), self.to_disp_end(b) + tab, &mut f);
    }

    fn disp_rects(&self, a: usize, b: usize, f: &mut impl FnMut(f32, f32, f32, f32)) {
        let sel = Selection::new(
            Cursor::from_byte_index(&self.layout, a, Affinity::Downstream),
            Cursor::from_byte_index(&self.layout, b, Affinity::Upstream),
        );
        let (row_h, x0, y0) = (self.row_h, self.x0, self.y0);
        sel.geometry_with(&self.layout, |bb, row| {
            f(
                bb.x0 as f32 - x0,
                row as f32 * row_h - y0,
                (bb.x1 - bb.x0) as f32,
                row_h,
            );
        });
    }

    /// One step of the caret in visual order. `None` at the edge of the piece.
    pub fn step(
        &self,
        doc: usize,
        upstream: bool,
        forward: bool,
        word: bool,
    ) -> Option<(usize, bool)> {
        if self.text.is_empty() {
            return None;
        }
        let mut cur = self.cursor(doc, upstream);
        for _ in 0..16 {
            let next = match (forward, word) {
                (true, false) => cur.next_visual(&self.layout),
                (false, false) => cur.previous_visual(&self.layout),
                (_, true) => self.visual_word(cur, forward),
            };
            if next == cur || next.index() < self.own.start || next.index() > self.own.end {
                return None;
            }
            cur = next;
            let at = self.to_doc(cur.index());
            let up = cur.affinity() == Affinity::Upstream;
            // Inside inserted text is not a place for the caret; either
            // side of it is (the same position, upstream and downstream).
            let place = if up {
                self.to_disp_end(at)
            } else {
                self.to_disp(at)
            };
            if cur.index() == place && (at != doc || up != upstream) {
                return Some((at, up));
            }
        }
        None
    }

    /// The next word boundary in visual order, as Parley's
    /// `next_visual_word` and `previous_visual_word` find it, but bounded:
    /// with some mixed-direction text those cycle between two positions and
    /// never return. Stops at the edge of the piece's own text, after as
    /// many steps as the layout has characters, or where a step comes back.
    fn visual_word(&self, start: Cursor, forward: bool) -> Cursor {
        let mut cur = start;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..=self.text.chars().count() {
            let next = if forward {
                cur.next_visual(&self.layout)
            } else {
                cur.previous_visual(&self.layout)
            };
            if next == cur || !seen.insert((next.index(), next.affinity() == Affinity::Upstream)) {
                return cur;
            }
            cur = next;
            if cur.index() < self.own.start || cur.index() > self.own.end {
                return cur;
            }
            let [Some(left), Some(right)] = cur.visual_clusters(&self.layout) else {
                return cur;
            };
            let boundary = if forward {
                if left.is_rtl() {
                    left.is_word_boundary() && !left.is_space_or_nbsp()
                } else {
                    right.is_word_boundary() && !left.is_space_or_nbsp()
                }
            } else if left.is_rtl() {
                left.is_word_boundary()
                    && (left.is_space_or_nbsp()
                        || (right.is_word_boundary() && !right.is_space_or_nbsp()))
            } else {
                right.is_word_boundary() && !right.is_space_or_nbsp()
            };
            if boundary {
                return cur;
            }
        }
        cur
    }

    /// Word around a point, as document bytes.
    pub fn word_at(&self, x: f32, y: f32) -> Range<usize> {
        if self.text.is_empty() {
            return 0..0;
        }
        let r = Selection::word_from_point(&self.layout, x + self.x0, y + self.y0).text_range();
        self.to_doc(self.clamp(r.start))..self.to_doc(self.clamp(r.end)).min(self.len)
    }

    pub fn is_rtl(&self) -> bool {
        self.layout.is_rtl()
    }

    /// The inserted text a display byte is in, by its anchor (document
    /// byte relative to the piece); `None` for document text.
    fn inserted_at(&self, disp: usize) -> Option<(usize, bool)> {
        let mut shift = 0;
        for i in &self.ins {
            let start = i.at + shift;
            if disp < start {
                return None;
            }
            if disp < start + i.len {
                return Some((i.at, i.pad));
            }
            shift += i.len;
        }
        None
    }

    /// Document clusters in logical order: document byte (relative to the
    /// piece), x and advance. Inserted text (inlay hints, an inline
    /// suggestion, a composition) is left out; the padding a tab expands
    /// to counts as the tab's width.
    pub fn doc_clusters(&self, mut f: impl FnMut(usize, f32, f32)) {
        // Clusters with their x, walked in visual order once (a cluster's
        // own `visual_offset` walks the line from its start each time,
        // which is quadratic in the piece's length).
        let mut placed: Vec<(usize, f32, f32)> = Vec::new();
        for line in self.layout.lines() {
            let mut seen = None;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                // A shaped run split where the style changes lists all its
                // clusters from its first glyph run.
                let r = run.run();
                if seen == Some(r.index()) {
                    continue;
                }
                seen = Some(r.index());
                let mut pen = run.offset();
                for cluster in r.visual_clusters() {
                    let t = cluster.text_range();
                    let w = cluster.advance();
                    if !t.is_empty() && t.start >= self.own.start && t.start < self.own.end {
                        placed.push((t.start, pen - self.x0, w));
                    }
                    pen += w;
                }
            }
        }
        placed.sort_by_key(|p| p.0);
        let mut out: Vec<(usize, f32, f32)> = Vec::with_capacity(placed.len());
        for (start, x, w) in placed {
            match self.inserted_at(start) {
                None => out.push((self.to_doc(start), x, w)),
                Some((_, false)) => {}
                Some((_, true)) => {
                    if let Some(last) = out.last_mut() {
                        let (lo, hi) = (last.1.min(x), (last.1 + last.2).max(x + w));
                        *last = (last.0, lo, hi - lo);
                    }
                }
            }
        }
        for (doc, x, w) in out {
            f(doc, x, w);
        }
    }
}

/// Characters of a label that are shaped; the rest is dropped.
pub const LABEL_MAX_CHARS: usize = 1024;

/// A laid-out label: glyphs in physical pixels, origin at its top-left
/// corner, drawn from the [`Shared`] atlas that laid it out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Label {
    pub glyphs: Vec<crate::Quad>,
    pub width: f32,
    pub height: f32,
    /// The text did not fit and ends in an ellipsis.
    pub truncated: bool,
}

/// Fonts, the layout cache and the glyph atlas. One per window: views of
/// any number of documents share it.
pub struct Shared {
    pub style: Style,
    pub colors: Colors,
    pub atlas: Atlas,
    fonts: FontContext,
    lcx: LayoutContext<Rgba>,
    cache: HashMap<u64, (Rc<Laid>, u64)>,
    frame: u64,
    /// Advance of `0`: the estimate for text that is not laid out.
    pub char_w: f32,
    /// Layouts built and cache hits since start.
    pub built: u64,
    pub hits: u64,
    /// Bound of the layout cache, in pieces.
    pub capacity: usize,
    /// The text of the last line-wise copy (an empty selection copies its
    /// line), for every view of the window: pasting exactly that text
    /// inserts it above the caret's line ([`crate::View::copy`]).
    pub linewise_clip: Option<String>,
}

impl Shared {
    /// Sides of a picture in the text, where it has room of three columns,
    /// and beside the line number, in pixels.
    pub fn picture_sides(&self) -> [u32; 2] {
        let row = self.style.row_h * 0.9;
        [self.char_w * 2.5, self.char_w * 1.5].map(|room| row.min(room).round() as u32)
    }

    pub fn new(style: Style, colors: Colors) -> Self {
        let mut shared = Self {
            style,
            colors,
            atlas: Atlas::new(),
            fonts: crate::fonts::context(),
            lcx: LayoutContext::new(),
            cache: HashMap::new(),
            frame: 0,
            char_w: 8.0,
            built: 0,
            hits: 0,
            linewise_clip: None,
            capacity: 600,
        };
        shared.measure();
        shared
    }

    fn measure(&mut self) {
        let laid = self.lay(0, "0000000000", &LineDeco::default(), None);
        self.char_w = (laid.width / 10.0).max(1.0);
    }

    pub fn set_style(&mut self, style: Style) {
        if style != self.style {
            self.style = style;
            self.cache.clear();
            self.measure();
        }
    }

    /// Change the colours. Laid-out text keeps its colours, so the cache
    /// is dropped when they change.
    pub fn set_colors(&mut self, colors: Colors) {
        if colors != self.colors {
            self.colors = colors;
            self.cache.clear();
        }
    }

    /// The installed font family `name`, if there is one.
    pub fn font(&mut self, name: &str) -> Option<crate::fonts::Font> {
        crate::fonts::find(&mut self.fonts, name)
    }

    /// Start of a frame: age the cache and keep it within its bound.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.cache.len() > self.capacity {
            let keep = self.frame.saturating_sub(2);
            self.cache.retain(|_, (_, used)| *used >= keep);
        }
    }

    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// Lay out a label: user text outside the document (a tab title, a
    /// path, a branch name) with this layout's fonts, font fallback and
    /// emoji, on one row. Line breaks and other control characters show
    /// as spaces; at most [`LABEL_MAX_CHARS`] characters are shaped. Text
    /// wider than `max_width` (physical pixels) ends in an ellipsis.
    /// Laid-out labels share the line cache and its bound.
    pub fn label(&mut self, text: &str, color: Rgba, max_width: f32) -> Label {
        let clean: String = text
            .chars()
            .take(LABEL_MAX_CHARS)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let whole = self.label_of(&clean, color);
        if whole.width <= max_width || clean.is_empty() {
            return whole;
        }
        // Longest prefix (in characters) that fits with the ellipsis.
        let ends: Vec<usize> = clean.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len() - 1);
        let mut best = self.label_of("…", color);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cut = format!("{}…", clean[..ends[mid]].trim_end());
            let laid = self.label_of(&cut, color);
            if laid.width <= max_width {
                best = laid;
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        best.truncated = true;
        best
    }

    /// [`Self::label`] at `style` instead of this cache's own style: one
    /// font collection, layout cache and glyph atlas serve text at several
    /// sizes (the shell's labels). Layouts and glyphs are keyed by size, so
    /// nothing is cleared; [`Self::char_w`] stays the own style's.
    pub fn label_in(&mut self, style: &Style, text: &str, color: Rgba, max_width: f32) -> Label {
        if *style == self.style {
            return self.label(text, color, max_width);
        }
        let own = std::mem::replace(&mut self.style, style.clone());
        let label = self.label(text, color, max_width);
        self.style = own;
        label
    }

    fn label_of(&mut self, text: &str, color: Rgba) -> Label {
        let mut deco = LineDeco::default();
        deco.spans.push((0..text.len(), color));
        let laid = self.lay(0, text, &deco, None);
        Label {
            glyphs: laid
                .glyphs
                .iter()
                .map(|g| crate::Quad {
                    x: g.x,
                    y: g.y,
                    w: g.slot.w as f32,
                    h: g.slot.h as f32,
                    u: g.slot.u as f32,
                    v: g.slot.v as f32,
                    color: g.color,
                })
                .collect(),
            width: laid.width.ceil(),
            height: self.style.row_h,
            truncated: false,
        }
    }

    /// Bytes of display text held by the layout cache (the retained copies).
    pub fn cached_text_bytes(&self) -> usize {
        self.cache.values().map(|(l, _)| l.text.len()).sum()
    }

    /// Lay out `doc`, a whole line or text without context.
    pub(crate) fn lay(
        &mut self,
        base: usize,
        doc: &str,
        deco: &LineDeco,
        wrap: Option<f32>,
    ) -> Rc<Laid> {
        self.lay_in(base, doc, deco, wrap, &Context::default())
    }

    /// Lay out `doc`, a piece of a line starting at byte `base` of it, with
    /// the context the piece has in its line. `deco` is in byte offsets of
    /// the line.
    pub(crate) fn lay_in(
        &mut self,
        base: usize,
        doc: &str,
        deco: &LineDeco,
        wrap: Option<f32>,
        ctx: &Context,
    ) -> Rc<Laid> {
        let end = base + doc.len();
        let mut h = DefaultHasher::new();
        (base, doc, wrap.map(f32::to_bits), self.atlas.epoch, ctx).hash(&mut h);
        (
            self.style.font_px.to_bits(),
            self.style.row_h.to_bits(),
            &self.style.family,
            self.style.tab_width,
            self.style.ligatures,
        )
            .hash(&mut h);
        for (kind, list) in [
            &deco.spans,
            &deco.underlines,
            &deco.squiggles,
            &deco.strikes,
            &deco.backgrounds,
        ]
        .into_iter()
        .enumerate()
        {
            kind.hash(&mut h);
            for (r, c) in list {
                if r.start < end && r.end > base {
                    (r.start, r.end, c).hash(&mut h);
                }
            }
        }
        0xffu8.hash(&mut h);
        deco.inlays.hash(&mut h);
        let key = h.finish();
        if let Some((laid, used)) = self.cache.get_mut(&key) {
            *used = self.frame;
            self.hits += 1;
            return laid.clone();
        }
        self.built += 1;
        let laid = loop {
            // A full atlas is cleared and the piece laid out again; pieces
            // cached before that are unreachable through their old keys.
            if let Some(laid) = self.build(base, doc, deco, wrap, ctx) {
                break Rc::new(laid);
            }
            self.cache.clear();
        };
        self.cache.insert(key, (laid.clone(), self.frame));
        // A hard bound that holds even when nobody begins frames (a caller
        // that lays out labels in a loop, NF-027): past it, what this
        // frame has not used goes, and if this frame alone is past it the
        // cache starts again. Callers keep their `Rc`s either way.
        if self.cache.len() > self.hard_bound() {
            let frame = self.frame;
            self.cache.retain(|_, (_, used)| *used == frame);
            if self.cache.len() > self.hard_bound() {
                self.cache.clear();
            }
        }
        laid
    }

    /// The most layouts the cache ever holds: four frames' worth of the
    /// soft bound [`Self::capacity`] that [`Self::begin_frame`] keeps.
    pub fn hard_bound(&self) -> usize {
        self.capacity.saturating_mul(4).max(256)
    }

    fn build(
        &mut self,
        base: usize,
        doc: &str,
        deco: &LineDeco,
        wrap: Option<f32>,
        ctx: &Context,
    ) -> Option<Laid> {
        let end = base + doc.len();
        // Display text: the context before (direction controls, then the
        // line's text before the piece), the piece with tabs as spaces to
        // the next stop and inlays spliced in, then the context after.
        let mut text =
            String::with_capacity(doc.len() + ctx.prefix.len() + 2 * ctx.before.len() + 16);
        let mut ins: Vec<Ins> = Vec::new();
        // Its place, colour, underline, background and colour sample.
        type Placed = (Range<usize>, Rgba, bool, Option<Rgba>, Option<Rgba>);
        let mut colored: Vec<Placed> = Vec::new();
        text.push_str(&ctx.prefix);
        // Tabs in the context only shape as white space; their width is
        // never shown.
        text.extend(ctx.before.chars().map(|c| if c == '\t' { ' ' } else { c }));
        if !text.is_empty() {
            ins.push(Ins {
                at: 0,
                len: text.len(),
                caret_before: false,
                pad: false,
            });
        }
        let own_start = text.len();
        let mut inlays = deco
            .inlays
            .iter()
            .filter(|i| i.at >= base && i.at <= end)
            .peekable();
        let tab = self.style.tab_width.max(1);
        let mut col = ctx.col % tab;
        // With soft wrap and text after the piece, a zero-width space
        // where the piece's own text ends: the text after the piece
        // (stand-ins of their class, wider or narrower than what they
        // stand for, and without the breaks of what they stand for) can
        // then move to a row of its own instead of making the piece's last
        // row end earlier than the unbroken line does. It is a boundary
        // neutral, which the bidi algorithm ignores (X9). The row it ends
        // is never kept. White space that ends the piece stays after it:
        // a break after a zero-width space comes after the spaces that
        // follow it (UAX #14, LB8), and they stay last on their row, where
        // they hang as in the unbroken line.
        let gap_at = (wrap.is_some() && !ctx.after.is_empty()).then(|| {
            doc.len()
                - doc
                    .chars()
                    .rev()
                    .take_while(|&c| hangs(c))
                    .map(char::len_utf8)
                    .sum::<usize>()
        });
        let mut at = 0;
        loop {
            while let Some(i) = inlays.next_if(|i| i.at - base == at) {
                if !i.text.is_empty() {
                    ins.push(Ins {
                        at,
                        len: i.text.len(),
                        caret_before: i.caret_before,
                        pad: false,
                    });
                    colored.push((
                        text.len()..text.len() + i.text.len(),
                        i.color,
                        i.underline,
                        i.background,
                        i.swatch,
                    ));
                    text.push_str(&i.text);
                    col += i.text.chars().count();
                }
            }
            if gap_at == Some(at) {
                ins.push(Ins {
                    at,
                    len: GAP.len_utf8(),
                    caret_before: true,
                    pad: false,
                });
                text.push(GAP);
            }
            let Some(c) = doc[at..].chars().next() else {
                break;
            };
            at += c.len_utf8();
            if c == '\t' {
                let pad = tab - col % tab;
                text.push(' ');
                if pad > 1 {
                    ins.push(Ins {
                        at,
                        len: pad - 1,
                        caret_before: false,
                        pad: true,
                    });
                    text.extend(std::iter::repeat_n(' ', pad - 1));
                }
                col += pad;
            } else {
                text.push(c);
                col += 1;
            }
        }
        let own_end = text.len();
        if !ctx.after.is_empty() {
            ins.push(Ins {
                at: doc.len(),
                len: ctx.after.len(),
                caret_before: true,
                pad: false,
            });
            text.extend(ctx.after.chars().map(|c| if c == '\t' { ' ' } else { c }));
        }
        let mut laid = Laid {
            base,
            len: doc.len(),
            text,
            own: own_start..own_end,
            x0: 0.0,
            y0: 0.0,
            ins,
            layout: Layout::new(),
            width: 0.0,
            rows: 1,
            glyphs: Vec::new(),
            under: Vec::new(),
            back: Vec::new(),
            row_h: self.style.row_h,
            forced: false,
        };
        if laid.text.is_empty() {
            return Some(laid);
        }
        let mut b = self
            .lcx
            .ranged_builder(&mut self.fonts, &laid.text, 1.0, true);
        b.push_default(StyleProperty::FontFamily(FontFamily::Source(
            self.style.family.as_str().into(),
        )));
        b.push_default(StyleProperty::FontSize(self.style.font_px));
        b.push_default(StyleProperty::LineHeight(LineHeight::Absolute(
            self.style.row_h,
        )));
        b.push_default(StyleProperty::Brush(self.colors.fg));
        if !self.style.ligatures {
            // Those a font may leave out; the joining forms scripts need
            // (`rlig`, `init`, …) stay.
            b.push_default(StyleProperty::FontFeatures(FontFeatures::from(
                "\"liga\" 0, \"clig\" 0, \"calt\" 0",
            )));
        }
        b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        for (r, color) in &deco.spans {
            if r.start < end && r.end > base {
                let a = laid.to_disp(r.start.max(base) - base);
                let z = laid.to_disp_end(r.end.min(end) - base);
                if a < z {
                    b.push(StyleProperty::Brush(*color), a..z);
                }
            }
        }
        for (r, color, ..) in &colored {
            b.push(StyleProperty::Brush(*color), r.clone());
        }
        b.build_into(&mut laid.layout, &laid.text);
        let Some(rows) = place(&mut laid, wrap, ctx, self.style.row_h) else {
            // The piece's own text shares its first row with the context
            // (it starts with zero-width text): lay it out without the
            // text before it.
            let plain = Context {
                before: String::new(),
                ..ctx.clone()
            };
            return self.build(base, doc, deco, wrap, &plain);
        };
        let own = laid.own.clone();
        let mut glyphs: Vec<parley::Glyph> = Vec::new();
        for (index, line) in laid.layout.lines().enumerate() {
            if !rows.contains(&index) {
                continue;
            }
            let mut clusters = None;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let color = run.style().brush;
                let r = run.run();
                let font = r.font();
                let size = r.font_size();
                let coords = r.normalized_coords();
                let mut ch = DefaultHasher::new();
                coords.hash(&mut ch);
                let coords_key = ch.finish();
                glyphs.clear();
                if wrap.is_none() {
                    // One row: keep the glyphs of clusters that start in
                    // the piece's own text (a ligature across the border
                    // belongs to the piece where it starts). A shaped run
                    // is split into glyph runs where the style changes;
                    // each takes the next clusters of its run, as many as
                    // hold its glyphs.
                    if clusters.as_ref().is_none_or(|(i, _)| *i != r.index()) {
                        clusters = Some((r.index(), r.visual_clusters()));
                    }
                    let Some((_, visual)) = clusters.as_mut() else {
                        unreachable!("set above");
                    };
                    let want = run.glyphs().count();
                    let (mut pen, baseline) = (run.offset(), run.baseline());
                    let mut taken = 0;
                    while taken < want {
                        let Some(cluster) = visual.next() else {
                            break;
                        };
                        let t = cluster.text_range();
                        let keep = t.start >= own.start && t.start < own.end;
                        for mut g in cluster.glyphs() {
                            taken += 1;
                            let advance = g.advance;
                            if keep {
                                g.x += pen;
                                g.y += baseline;
                                glyphs.push(g);
                            }
                            pen += advance;
                        }
                    }
                } else {
                    glyphs.extend(run.positioned_glyphs());
                }
                for g in glyphs.iter().copied() {
                    let key = GlyphKey {
                        font: font.data.id(),
                        index: font.index,
                        size: size.to_bits(),
                        coords: coords_key,
                        glyph: g.id,
                    };
                    let Some(slot) = self
                        .atlas
                        .slot(key, font, size, coords.iter().map(|c| c.to_bits()))
                        .ok()?
                    else {
                        continue;
                    };
                    laid.glyphs.push(PGlyph {
                        x: (g.x - laid.x0).round() + slot.left as f32,
                        y: (g.y - laid.y0).round() - slot.top as f32,
                        slot,
                        color: if slot.color { [255; 4] } else { color },
                    });
                }
            }
        }

        let thick = (self.style.font_px / 12.0).round().max(1.0);
        let mut under = Vec::new();
        let row_h = self.style.row_h;
        for (r, color) in &deco.underlines {
            if r.start < end && r.end > base {
                let (a, z) = (
                    r.start.max(base) - base,
                    (r.end.min(end) - base).max(r.start.max(base) - base + 1),
                );
                laid.range_rects(a, z.min(laid.len), |x, y, w, _| {
                    under.push((x, y + row_h - thick - 1.0, w.max(thick * 3.0), *color));
                });
            }
        }
        for (r, color) in &deco.squiggles {
            if r.start < end && r.end > base {
                let (a, z) = (
                    r.start.max(base) - base,
                    (r.end.min(end) - base).max(r.start.max(base) - base + 1),
                );
                laid.range_rects(a, z.min(laid.len), |x, y, w, _| {
                    // A zigzag of short dashes, alternately one stroke
                    // higher: bounded by the width of what is shown.
                    let w = w.max(thick * 4.0);
                    let step = thick * 2.0;
                    let base_y = y + row_h - thick - 1.0;
                    let mut at = 0.0;
                    let mut up = false;
                    while at < w {
                        let dy = if up { thick } else { 0.0 };
                        under.push((x + at, base_y - dy, step.min(w - at), *color));
                        up = !up;
                        at += step;
                    }
                });
            }
        }
        for (r, color) in &deco.strikes {
            if r.start < end && r.end > base {
                let (a, z) = (r.start.max(base) - base, r.end.min(end) - base);
                laid.range_rects(a, z.min(laid.len), |x, y, w, h| {
                    under.push((x, (y + h * 0.5 - thick * 0.5).round(), w, *color));
                });
            }
        }
        let mut back = Vec::new();
        for (r, color) in &deco.backgrounds {
            if r.start < end && r.end > base {
                let (a, z) = (r.start.max(base) - base, r.end.min(end) - base);
                laid.range_rects(a, z.min(laid.len), |x, y, w, h| {
                    back.push((x, y, w, h, *color));
                });
            }
        }
        // Inlay pills: inside the row by a twelfth of its height.
        let inset = (row_h / 12.0).round();
        for (r, _, _, background, _) in &colored {
            if let Some(fill) = background
                && r.start >= laid.own.start
                && r.end <= laid.own.end
            {
                laid.disp_rects(r.start, r.end, &mut |x, y, w, h| {
                    back.push((x, y + inset, w, h - 2.0 * inset, *fill));
                });
            }
        }
        for (r, outline, _, _, swatch) in &colored {
            if let Some(fill) = swatch
                && r.start >= laid.own.start
                && r.end <= laid.own.end
            {
                laid.disp_rects(r.start, r.end, &mut |x, y, w, h| {
                    let side = (h * 0.6).min(w - self.char_w * 0.4).round().max(4.0);
                    let (x, y) = (x.round(), (y + (h - side) / 2.0).round());
                    swatch_rects((x, y, side), *fill, *outline, |x, y, w, h, color| {
                        back.push((x, y, w, h, color));
                    });
                });
            }
        }
        laid.back = back;
        for (r, color, underline, ..) in &colored {
            if *underline && r.start >= laid.own.start && r.end <= laid.own.end {
                laid.disp_rects(r.start, r.end, &mut |x, y, w, _| {
                    under.push((x, y + row_h - thick - 1.0, w, *color));
                });
            }
        }
        laid.under = under;
        Some(laid)
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("style", &self.style)
            .field("cached", &self.cache.len())
            .field("capacity", &self.capacity)
            .field("built", &self.built)
            .field("hits", &self.hits)
            .finish_non_exhaustive()
    }
}

/// Break the layout into rows and find the piece's own part: the rows it
/// shows and, on one row, where its text starts and ends. Sets the piece's
/// offset, width and row count. `None` when the piece's text cannot be
/// given rows of its own (see the caller).
fn rows_of(laid: &Laid) -> Vec<(usize, usize, f32)> {
    laid.layout
        .lines()
        .map(|l| {
            (
                l.text_range().start,
                l.text_range().end,
                l.metrics().advance,
            )
        })
        .collect()
}

fn place(laid: &mut Laid, wrap: Option<f32>, ctx: &Context, row_h: f32) -> Option<Range<usize>> {
    let Some(w) = wrap else {
        laid.layout.break_all_lines(None);
        // One pass over the row's runs in visual order (a cluster's own
        // visual offset walks the row, which would be quadratic).
        let (mut x0, mut x1) = (f32::MAX, f32::MIN);
        for line in laid.layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let mut pen = run.offset();
                for cluster in run.run().visual_clusters() {
                    let r = cluster.text_range();
                    if r.start >= laid.own.start && r.start < laid.own.end {
                        x0 = x0.min(pen);
                        x1 = x1.max(pen + cluster.advance());
                    }
                    pen += cluster.advance();
                }
            }
        }
        if x0 > x1 {
            let g = Cursor::from_byte_index(&laid.layout, laid.own.start, Affinity::Downstream)
                .geometry(&laid.layout, 1.0);
            x0 = g.x0 as f32;
            x1 = x0;
        }
        laid.x0 = x0;
        laid.width = x1 - x0;
        laid.rows = 1;
        return Some(0..1);
    };
    if ctx.before.is_empty() {
        laid.layout.break_all_lines(Some(w));
    } else {
        // The text before the piece is given a row of its own, exactly as
        // wide as it is: the piece's own text starts a row, as it does in
        // the unbroken line, and is shaped with what precedes it.
        laid.layout.break_all_lines(None);
        let mut before_w = 0.0;
        let mut c = Cluster::from_byte_index(&laid.layout, 0);
        while let Some(cluster) = c {
            if cluster.text_range().end > laid.own.start {
                break;
            }
            before_w += cluster.advance();
            c = cluster.next_logical();
        }
        let first = before_w + 0.01;
        let mut breaker = laid.layout.break_lines();
        breaker.state_mut().set_layout_max_advance(w.max(first));
        breaker.state_mut().set_line_max_advance(first);
        breaker.break_next();
        breaker.state_mut().set_line_max_advance(w);
        while breaker.break_next().is_some() {}
        breaker.finish();
    }
    let mut starts = rows_of(laid);
    if !ctx.before.is_empty() && !starts.iter().any(|r| r.0 == laid.own.start) {
        // The piece starts with zero-width text, which fits on the row of
        // the text before it: end that row by its number of characters.
        let chars = laid.text[..laid.own.start].chars().count() as u32;
        let mut breaker = laid.layout.break_lines();
        breaker.break_next_with_length(chars);
        breaker.state_mut().set_layout_max_advance(w);
        breaker.state_mut().set_line_max_advance(w);
        while breaker.break_next().is_some() {}
        breaker.finish();
        starts = rows_of(laid);
    }
    let first = starts
        .iter()
        .position(|r| r.1 > laid.own.start || r.1 == laid.text.len())
        .unwrap_or(0);
    if !ctx.before.is_empty() && starts[first].0 < laid.own.start {
        return None;
    }
    let mut last = starts.len();
    if let Some(cut) = ctx.row_cut {
        let cut = laid.to_disp(cut.min(laid.len));
        // The last row that starts at or before the cut, after the first.
        // Failing that, the first row after the cut (a row longer than the
        // cut); failing that, a row with no break opportunity in everything
        // read is cut at a character boundary, which is the stated limit.
        let row = (first + 1..starts.len())
            .rev()
            .find(|&r| starts[r].0 <= cut)
            .or_else(|| {
                (first + 1..starts.len()).find(|&r| starts[r].0 > cut && starts[r].0 < laid.own.end)
            });
        if let Some(r) = row {
            last = r;
            laid.own.end = starts[r].0;
        } else {
            laid.own.end = laid.text.floor_char_boundary(laid.own.end.min(cut));
            last = first + 1;
            laid.forced = true;
        }
        laid.len = laid.to_doc(laid.own.end);
    }
    let last = last.max(first + 1);
    laid.x0 = 0.0;
    laid.y0 = first as f32 * row_h;
    laid.rows = (last - first) as u32;
    laid.width = starts[first..last.min(starts.len())]
        .iter()
        .map(|r| r.2)
        .fold(0.0, f32::max);
    Some(first..last)
}

/// A square sample of a colour, `(x, y, side)`: an outline, then the
/// colour, over light and dark fields where it is not opaque.
pub(crate) fn swatch_rects(
    (x, y, side): (f32, f32, f32),
    fill: Rgba,
    outline: Rgba,
    mut rect: impl FnMut(f32, f32, f32, f32, Rgba),
) {
    rect(x, y, side, side, outline);
    let (x, y, side) = (x + 1.0, y + 1.0, side - 2.0);
    if fill[3] == 255 {
        rect(x, y, side, side, fill);
        return;
    }
    let over = |ground: u8| {
        let mix = |c: u8| {
            let (c, a) = (u32::from(c), u32::from(fill[3]));
            u8::try_from((c * a + u32::from(ground) * (255 - a) + 127) / 255).unwrap_or(u8::MAX)
        };
        [mix(fill[0]), mix(fill[1]), mix(fill[2]), 255]
    };
    let half = (side / 2.0).round();
    rect(x, y, side, side, over(255));
    rect(x + half, y, side - half, half, over(160));
    rect(x, y + half, half, side - half, over(160));
}
