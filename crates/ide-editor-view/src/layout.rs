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
    Affinity, Cluster, Cursor, FontContext, FontFamily, Layout, LayoutContext, LineHeight,
    OverflowWrap, PositionedLayoutItem, Selection, StyleProperty,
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
}

impl Style {
    pub fn new(font_px: f32) -> Self {
        Self {
            font_px,
            row_h: (font_px * 1.45).round(),
            // Emoji before the generic family: a system's monospace set can hold
            // a monochrome font that covers emoji.
            family: "JetBrains Mono, emoji, monospace".into(),
            tab_width: 4,
        }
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

/// Display text that is not document text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ins {
    /// Document byte (relative to the piece) it is shown at.
    pub at: usize,
    pub len: usize,
    pub caret_before: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PGlyph {
    pub x: f32,
    pub y: f32,
    pub slot: Slot,
    pub color: Rgba,
}

pub(crate) struct Laid {
    /// First document byte of the piece in its line.
    pub base: usize,
    pub text: String,
    pub ins: Vec<Ins>,
    pub layout: Layout<Rgba>,
    pub width: f32,
    pub rows: u32,
    pub glyphs: Vec<PGlyph>,
    /// Underlines: x, y, width, colour.
    pub under: Vec<(f32, f32, f32, Rgba)>,
    row_h: f32,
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

    fn cursor(&self, doc: usize, upstream: bool) -> Cursor {
        let (at, affinity) = if upstream {
            (self.to_disp_end(doc), Affinity::Upstream)
        } else {
            (self.to_disp(doc), Affinity::Downstream)
        };
        Cursor::from_byte_index(&self.layout, at, affinity)
    }

    /// Caret rectangle of a document byte: x, top, height.
    pub fn caret(&self, doc: usize, upstream: bool) -> (f32, f32, f32) {
        if self.text.is_empty() {
            return (0.0, 0.0, self.row_h);
        }
        let b = self.cursor(doc, upstream).geometry(&self.layout, 1.0);
        let row = (b.y0 as f32 / self.row_h).floor().max(0.0);
        (b.x0 as f32, row * self.row_h, self.row_h)
    }

    /// Document byte nearest to a point.
    pub fn hit(&self, x: f32, y: f32) -> (usize, bool) {
        if self.text.is_empty() {
            return (0, false);
        }
        let y = y.clamp(0.0, self.rows as f32 * self.row_h - 1.0);
        let c = Cursor::from_point(&self.layout, x.max(0.0), y);
        (self.to_doc(c.index()), c.affinity() == Affinity::Upstream)
    }

    /// Rectangles (x, y, w, h) covering document bytes `a..b`.
    pub fn range_rects(&self, a: usize, b: usize, mut f: impl FnMut(f32, f32, f32, f32)) {
        if self.text.is_empty() || a >= b {
            return;
        }
        self.disp_rects(self.to_disp(a), self.to_disp_end(b), &mut f);
    }

    fn disp_rects(&self, a: usize, b: usize, f: &mut impl FnMut(f32, f32, f32, f32)) {
        let sel = Selection::new(
            Cursor::from_byte_index(&self.layout, a, Affinity::Downstream),
            Cursor::from_byte_index(&self.layout, b, Affinity::Upstream),
        );
        let row_h = self.row_h;
        sel.geometry_with(&self.layout, |bb, row| {
            f(
                bb.x0 as f32,
                row as f32 * row_h,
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
                (true, true) => cur.next_visual_word(&self.layout),
                (false, true) => cur.previous_visual_word(&self.layout),
            };
            if next == cur {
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

    /// Word around a point, as document bytes.
    pub fn word_at(&self, x: f32, y: f32) -> Range<usize> {
        if self.text.is_empty() {
            return 0..0;
        }
        let r = Selection::word_from_point(&self.layout, x, y).text_range();
        self.to_doc(r.start)..self.to_doc(r.end)
    }

    /// Characters (clusters) in text order: byte length, x, width, starts a word.
    pub fn clusters(&self, mut f: impl FnMut(usize, f32, f32, bool)) {
        let mut c = Cluster::from_byte_index(&self.layout, 0);
        while let Some(cluster) = c {
            let len = cluster.text_range().len();
            if len > 0 {
                f(
                    len,
                    cluster.visual_offset().unwrap_or(0.0),
                    cluster.advance(),
                    cluster.is_word_boundary(),
                );
            }
            c = cluster.next_logical();
        }
    }

    pub fn is_rtl(&self) -> bool {
        self.layout.is_rtl()
    }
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
}

impl Shared {
    pub fn new(style: Style, colors: Colors) -> Self {
        let mut shared = Self {
            style,
            colors,
            atlas: Atlas::new(),
            fonts: FontContext::new(),
            lcx: LayoutContext::new(),
            cache: HashMap::new(),
            frame: 0,
            char_w: 8.0,
            built: 0,
            hits: 0,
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

    /// Bytes of display text held by the layout cache (the retained copies).
    pub fn cached_text_bytes(&self) -> usize {
        self.cache.values().map(|(l, _)| l.text.len()).sum()
    }

    /// Lay out `doc`, a piece of a line starting at byte `base` of it.
    /// `deco` is in byte offsets of the line.
    pub(crate) fn lay(
        &mut self,
        base: usize,
        doc: &str,
        deco: &LineDeco,
        wrap: Option<f32>,
    ) -> Rc<Laid> {
        let end = base + doc.len();
        let mut h = DefaultHasher::new();
        (base, doc, wrap.map(f32::to_bits), self.atlas.epoch).hash(&mut h);
        (
            self.style.font_px.to_bits(),
            self.style.row_h.to_bits(),
            &self.style.family,
        )
            .hash(&mut h);
        for (r, c) in deco.spans.iter().chain(&deco.underlines) {
            if r.start < end && r.end > base {
                (r.start, r.end, c).hash(&mut h);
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
            if let Some(laid) = self.build(base, doc, deco, wrap) {
                break Rc::new(laid);
            }
            self.cache.clear();
        };
        self.cache.insert(key, (laid.clone(), self.frame));
        laid
    }

    fn build(
        &mut self,
        base: usize,
        doc: &str,
        deco: &LineDeco,
        wrap: Option<f32>,
    ) -> Option<Laid> {
        let end = base + doc.len();
        // Display text: tabs become spaces to the next stop, inlays are
        // spliced in.
        let mut text = String::with_capacity(doc.len() + 16);
        let mut ins: Vec<Ins> = Vec::new();
        let mut colored: Vec<(Range<usize>, Rgba, bool)> = Vec::new();
        let mut inlays = deco
            .inlays
            .iter()
            .filter(|i| i.at >= base && i.at <= end)
            .peekable();
        let mut col = 0;
        let tab = self.style.tab_width.max(1);
        let mut at = 0;
        loop {
            while let Some(i) = inlays.next_if(|i| i.at - base == at) {
                if !i.text.is_empty() {
                    ins.push(Ins {
                        at,
                        len: i.text.len(),
                        caret_before: i.caret_before,
                    });
                    colored.push((text.len()..text.len() + i.text.len(), i.color, i.underline));
                    text.push_str(&i.text);
                    col += i.text.chars().count();
                }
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
                    });
                    text.extend(std::iter::repeat_n(' ', pad - 1));
                }
                col += pad;
            } else {
                text.push(c);
                col += 1;
            }
        }
        let mut laid = Laid {
            base,
            text,
            ins,
            layout: Layout::new(),
            width: 0.0,
            rows: 1,
            glyphs: Vec::new(),
            under: Vec::new(),
            row_h: self.style.row_h,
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
        for (r, color, _) in &colored {
            b.push(StyleProperty::Brush(*color), r.clone());
        }
        b.build_into(&mut laid.layout, &laid.text);
        laid.layout.break_all_lines(wrap);
        laid.rows = laid.layout.len().max(1) as u32;
        laid.width = laid.layout.full_width();

        for line in laid.layout.lines() {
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
                for g in run.positioned_glyphs() {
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
                        x: g.x.round() + slot.left as f32,
                        y: g.y.round() - slot.top as f32,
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
                laid.range_rects(a, z.min(doc.len()), |x, y, w, _| {
                    under.push((x, y + row_h - thick - 1.0, w.max(thick * 3.0), *color));
                });
            }
        }
        for (r, color, underline) in &colored {
            if *underline {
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
