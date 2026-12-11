//! A plain in-memory document and a software rasteriser, for tests and
//! headless checks. Not used by the view itself.

use std::ops::Range;

use crate::{Atlas, Change, LineDeco, Scene, Source};

#[derive(Debug, Clone, Default)]
pub struct Lines {
    pub lines: Vec<String>,
    pub deco: Vec<(usize, LineDeco)>,
    pub rev: u64,
}

impl Lines {
    pub fn new(text: &str) -> Self {
        Self {
            lines: text.split('\n').map(str::to_owned).collect(),
            deco: Vec::new(),
            rev: 0,
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Apply ascending, non-overlapping changes.
    pub fn apply(&mut self, changes: &[Change]) {
        for c in changes.iter().rev() {
            let tail = self.lines[c.end.line][c.end.byte..].to_owned();
            let head = self.lines[c.start.line][..c.start.byte].to_owned();
            let joined = format!("{head}{}{tail}", c.text);
            self.lines.splice(
                c.start.line..=c.end.line,
                joined.split('\n').map(str::to_owned),
            );
        }
        self.rev += 1;
    }
}

impl Source for Lines {
    fn revision(&self) -> u64 {
        self.rev
    }
    fn len_lines(&self) -> usize {
        self.lines.len()
    }
    fn line_len(&self, line: usize) -> usize {
        self.lines.get(line).map_or(0, String::len)
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let s = &self.lines[line];
        let mut b = byte.min(s.len());
        while !s.is_char_boundary(b) {
            b -= 1;
        }
        b
    }
    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        out.push_str(&self.lines[line][range]);
    }
    fn scan(&self, line: usize, range: Range<usize>, f: &mut dyn FnMut(usize, &str) -> bool) {
        let start = range.start;
        f(start, &self.lines[line][range]);
    }
    fn decorate(&self, line: usize, _range: Range<usize>, out: &mut LineDeco) {
        for (l, d) in &self.deco {
            if *l == line {
                out.spans.extend(d.spans.iter().cloned());
                out.underlines.extend(d.underlines.iter().cloned());
                out.inlays.extend(d.inlays.iter().cloned());
            }
        }
    }
}

/// Draw a scene into RGBA pixels the way a host would.
pub fn rasterize(
    scene: &Scene,
    atlas: &Atlas,
    width: usize,
    height: usize,
    carets: bool,
) -> Vec<u8> {
    let mut out = vec![0u8; width * height * 4];
    let fill = |x: f32, y: f32, w: f32, h: f32, c: [u8; 4], out: &mut Vec<u8>| {
        let (x0, y0) = (x.round().max(0.0) as usize, y.round().max(0.0) as usize);
        let (x1, y1) = (
            ((x + w).round().max(0.0) as usize).min(width),
            ((y + h).round().max(0.0) as usize).min(height),
        );
        for yy in y0..y1 {
            for xx in x0..x1 {
                let p = &mut out[(yy * width + xx) * 4..][..4];
                crate::raster::blend(p, [c[0], c[1], c[2], 255], u32::from(c[3]));
            }
        }
    };
    for r in &scene.below {
        fill(r.x, r.y, r.w, r.h, r.color, &mut out);
    }
    for q in &scene.glyphs {
        for gy in 0..q.h as usize {
            for gx in 0..q.w as usize {
                let (px, py) = (q.x as isize + gx as isize, q.y as isize + gy as isize);
                if px < 0 || py < 0 || px as usize >= width || py as usize >= height {
                    continue;
                }
                let t = ((q.v as usize + gy) * atlas.width as usize + q.u as usize + gx) * 4;
                let texel = &atlas.pixels[t..t + 4];
                let o = (py as usize * width + px as usize) * 4;
                let a = texel[3] as u32;
                for k in 0..3 {
                    let src = texel[k] as u32 * q.color[k] as u32 / 255;
                    out[o + k] = (src + out[o + k] as u32 * (255 - a) / 255).min(255) as u8;
                }
                out[o + 3] = 255;
            }
        }
    }
    for r in &scene.above {
        fill(r.x, r.y, r.w, r.h, r.color, &mut out);
    }
    if carets {
        for r in &scene.carets {
            fill(r.x, r.y, r.w, r.h, r.color, &mut out);
        }
    }
    out
}

/// Binary PPM of RGBA pixels.
pub fn ppm(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    for px in pixels.chunks_exact(4) {
        out.extend_from_slice(&px[..3]);
    }
    out
}

/// A scene as text that does not depend on the font: rectangles in cells
/// (column = x / `char_w`, row = y / `row_h`, rounded to a quarter) with
/// their colour, where a rectangle that reaches the scene's right edge
/// says so instead of giving a width (the view's width in cells depends
/// on the font's advance); and per row the cells each glyph colour covers.
/// A glyph's cell comes from its middle, a glyph wider than a cell and a
/// bit (a ligature such as `//`, a wide character) from its left edge, so
/// ink bearings and ligatures of one font or another give the same cells.
/// A small mark drawn as thin spans (a breakpoint's dot or ring in the
/// gutter, sized from the row in pixels) is one line: the cell of its
/// middle, whether its middle is filled, and its colour; its spans, which
/// round to different quarters with another font's cell width, are not
/// listed.
/// Snapshot tests compare it on every platform; the picture comparison,
/// which depends on the font, runs where the fonts are pinned.
pub fn scene_summary(scene: &Scene, char_w: f32, row_h: f32) -> String {
    use std::collections::BTreeMap;
    use std::fmt::Write;
    let q = |v: f32, unit: f32| (v / unit * 4.0).round() / 4.0;
    let hex = |c: [u8; 4]| format!("{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3]);
    let mut out = String::new();
    let edge = scene
        .below
        .iter()
        .chain(&scene.above)
        .map(|r| r.x + r.w)
        .fold(0.0f32, f32::max);
    for (layer, rects) in [
        ("below", &scene.below),
        ("above", &scene.above),
        ("caret", &scene.carets),
    ] {
        let (marks, rects) = small_marks(rects, char_w, row_h);
        let mut lines: Vec<String> = marks
            .iter()
            .map(|m| {
                format!(
                    "{layer} mark col {} row {} {} #{}",
                    (m.middle.0 / char_w).floor(),
                    (m.middle.1 / row_h).floor(),
                    if m.filled { "filled" } else { "hollow" },
                    hex(m.color)
                )
            })
            .collect();
        lines.extend(rects.iter().map(|r| {
            let w = if r.w > 0.0 && r.x + r.w >= edge - 0.5 {
                "to the edge".to_string()
            } else {
                q(r.w, char_w).to_string()
            };
            format!(
                "{layer} col {} row {} w {w} h {} #{}",
                q(r.x, char_w),
                q(r.y, row_h),
                q(r.h, row_h),
                hex(r.color)
            )
        }));
        lines.sort();
        for l in lines {
            let _ = writeln!(out, "{l}");
        }
    }
    let mut rows: BTreeMap<i64, BTreeMap<String, (i64, i64)>> = BTreeMap::new();
    for g in &scene.glyphs {
        // The glyph's middle decides its row (ascenders start above it).
        let row = ((g.y + g.h / 2.0) / row_h).floor() as i64;
        let cells = g.w / char_w;
        let (start, len) = if cells > 1.2 {
            ((g.x / char_w).round() as i64, cells.round().max(1.0) as i64)
        } else {
            (((g.x + g.w / 2.0) / char_w).floor() as i64, 1)
        };
        let span = rows
            .entry(row)
            .or_default()
            .entry(hex(g.color))
            .or_insert((i64::MAX, i64::MIN));
        span.0 = span.0.min(start);
        span.1 = span.1.max(start + len);
    }
    for (row, colours) in rows {
        let parts: Vec<String> = colours
            .iter()
            .map(|(c, (a, b))| format!("#{c} cols {a}..{b}"))
            .collect();
        let _ = writeln!(out, "glyphs row {row}: {}", parts.join(" "));
    }
    out
}

/// A small mark drawn as thin spans: its middle (pixels), whether a span
/// covers the middle, and its colour.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mark {
    middle: (f32, f32),
    filled: bool,
    color: crate::Rgba,
}

/// Split `rects` into small marks (connected thin spans of one colour that
/// fit in two cells by a row and a half) and the other rectangles.
fn small_marks(rects: &[crate::Rect], char_w: f32, row_h: f32) -> (Vec<Mark>, Vec<&crate::Rect>) {
    // A span is thinner than an eighth of a row (it rounds to height 0).
    let thin: Vec<usize> = (0..rects.len())
        .filter(|&i| rects[i].h * 8.0 < row_h && rects[i].w > 0.0)
        .collect();
    // Union-find over the thin spans: same colour, touching rows, and
    // overlapping columns (a pixel of slack).
    let mut parent: Vec<usize> = (0..thin.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for a in 0..thin.len() {
        for b in a + 1..thin.len() {
            let (p, q) = (&rects[thin[a]], &rects[thin[b]]);
            let touch_y = p.y <= q.y + q.h + 1.0 && q.y <= p.y + p.h + 1.0;
            let touch_x = p.x <= q.x + q.w + 1.0 && q.x <= p.x + p.w + 1.0;
            if p.color == q.color && touch_y && touch_x {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra] = rb;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (k, &i) in thin.iter().enumerate() {
        let r = root(&mut parent, k);
        groups.entry(r).or_default().push(i);
    }
    let mut marks = Vec::new();
    let mut in_mark = vec![false; rects.len()];
    for members in groups.values() {
        let x0 = members.iter().map(|&i| rects[i].x).fold(f32::MAX, f32::min);
        let y0 = members.iter().map(|&i| rects[i].y).fold(f32::MAX, f32::min);
        let x1 = members
            .iter()
            .map(|&i| rects[i].x + rects[i].w)
            .fold(f32::MIN, f32::max);
        let y1 = members
            .iter()
            .map(|&i| rects[i].y + rects[i].h)
            .fold(f32::MIN, f32::max);
        // One span alone is a line (an underline, a border), not a mark.
        if members.len() < 2 || x1 - x0 > 2.0 * char_w || y1 - y0 > 1.5 * row_h {
            continue;
        }
        let middle = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let filled = members.iter().any(|&i| {
            let r = &rects[i];
            r.x <= middle.0
                && middle.0 <= r.x + r.w
                && (r.y + r.h / 2.0 - middle.1).abs() <= r.h.max(1.0)
        });
        for &i in members {
            in_mark[i] = true;
        }
        marks.push(Mark {
            middle,
            filled,
            color: rects[members[0]].color,
        });
    }
    let rest = (0..rects.len())
        .filter(|&i| !in_mark[i])
        .map(|i| &rects[i])
        .collect();
    (marks, rest)
}

/// Pixels that differ by more than `channel` in any colour channel, as a
/// fraction of all pixels (RGBA buffers of the same size).
pub fn differing(a: &[u8], b: &[u8], channel: u8) -> f64 {
    assert_eq!(a.len(), b.len(), "pictures of different sizes");
    let n = a.len() / 4;
    let bad = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(p, q)| (0..3).any(|k| p[k].abs_diff(q[k]) > channel))
        .count();
    bad as f64 / n.max(1) as f64
}
