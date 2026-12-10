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
