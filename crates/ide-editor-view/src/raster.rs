//! A retained software surface for a [`Scene`], with damage tracking and
//! the caret composed apart from the text.
//!
//! This is the simplest host-independent way to answer what a retained
//! renderer buys: a frame costs what changed, and a caret blink costs the
//! caret. A GPU host would keep the same structure with a texture for the
//! text layer and a quad for the caret.
//!
//! * The surface is cut into horizontal bands. A band is redrawn only when
//!   the primitives that touch it differ from the last frame (by hash).
//! * `base` holds text and decorations. `front` is what is presented:
//!   `base` with the carets on top. Turning the caret on or off copies or
//!   fills a few hundred pixels and reports that rectangle as damage.

use std::hash::{Hash, Hasher};

use crate::atlas::Atlas;
use crate::{Quad, Rect, Rgba, Scene};

/// A changed rectangle of the surface, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damage {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Byte order of a pixel in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// `[r, g, b, a]`: image buffers of most toolkits.
    Rgba,
    /// `[b, g, r, x]`: a little-endian `0x00RRGGBB` word, what window
    /// system surfaces take.
    Bgrx,
}

pub struct Retained {
    pub width: u32,
    pub height: u32,
    order: Order,
    band_h: u32,
    base: Vec<u8>,
    front: Vec<u8>,
    bands: Vec<u64>,
    carets: Vec<Rect>,
    caret_on: bool,
    atlas_generation: u64,
    /// Pixels redrawn by the last `update`, and by all updates.
    pub last_pixels: u64,
    pub total_pixels: u64,
}

impl Retained {
    pub fn new(order: Order, band_h: u32) -> Self {
        Self {
            width: 0,
            height: 0,
            order,
            band_h: band_h.max(1),
            base: Vec::new(),
            front: Vec::new(),
            bands: Vec::new(),
            carets: Vec::new(),
            caret_on: false,
            atlas_generation: u64::MAX,
            last_pixels: 0,
            total_pixels: 0,
        }
    }

    /// The presented pixels, `width * height * 4` bytes.
    pub fn front(&self) -> &[u8] {
        &self.front
    }

    pub fn bytes(&self) -> usize {
        self.base.len() + self.front.len()
    }

    fn px(&self, c: Rgba) -> [u8; 4] {
        match self.order {
            Order::Rgba => [c[0], c[1], c[2], 255],
            Order::Bgrx => [c[2], c[1], c[0], 255],
        }
    }

    /// Bring the surface up to `scene`. Returns what changed on `front`.
    pub fn update(
        &mut self,
        scene: &Scene,
        atlas: &Atlas,
        width: u32,
        height: u32,
        caret_on: bool,
    ) -> Vec<Damage> {
        let bands = height.div_ceil(self.band_h) as usize;
        if width != self.width || height != self.height || atlas.generation != self.atlas_generation
        {
            self.width = width;
            self.height = height;
            self.base = vec![0; (width * height * 4) as usize];
            self.front = vec![0; (width * height * 4) as usize];
            self.bands = vec![0; bands];
            self.carets.clear();
            self.caret_on = false;
            self.atlas_generation = atlas.generation;
        }
        // What touches each band, as a hash.
        let mut hashers: Vec<std::collections::hash_map::DefaultHasher> =
            (0..bands).map(|_| Default::default()).collect();
        let band_h = self.band_h as f32;
        let span = |y: f32, h: f32| {
            let a = (y / band_h).floor().max(0.0) as usize;
            let b = (((y + h) / band_h).ceil().max(0.0) as usize).min(bands);
            a.min(bands)..b
        };
        for (kind, rects) in [(1u8, &scene.below), (3u8, &scene.above)] {
            for r in rects {
                for b in span(r.y, r.h) {
                    (
                        kind,
                        r.x.to_bits(),
                        r.y.to_bits(),
                        r.w.to_bits(),
                        r.h.to_bits(),
                        r.color,
                    )
                        .hash(&mut hashers[b]);
                }
            }
        }
        for q in &scene.glyphs {
            for b in span(q.y, q.h) {
                (
                    2u8,
                    q.x.to_bits(),
                    q.y.to_bits(),
                    q.u.to_bits(),
                    q.v.to_bits(),
                    q.w.to_bits(),
                    q.h.to_bits(),
                    q.color,
                )
                    .hash(&mut hashers[b]);
            }
        }
        let hashes: Vec<u64> = hashers.into_iter().map(|h| h.finish() | 1).collect();
        self.last_pixels = 0;
        if hashes == self.bands && scene.carets == self.carets {
            // Nothing but, perhaps, the caret phase.
            return self.set_caret(caret_on);
        }
        let mut damage: Vec<Damage> = Vec::new();
        // Take the carets off `front` where they were; put them back last.
        let old: Vec<Rect> = std::mem::take(&mut self.carets);
        if self.caret_on {
            for r in &old {
                if let Some(d) = self.clip(r) {
                    self.restore(d);
                    damage.push(d);
                }
            }
        }
        let mut run: Option<(usize, usize)> = None;
        for (b, hash) in hashes.into_iter().enumerate() {
            let changed = self.bands[b] != hash;
            self.bands[b] = hash;
            match (&mut run, changed) {
                (Some((_, end)), true) => *end = b + 1,
                (None, true) => run = Some((b, b + 1)),
                (Some(_), false) => self.draw_bands(scene, atlas, run.take().unwrap(), &mut damage),
                (None, false) => {}
            }
        }
        if let Some(r) = run {
            self.draw_bands(scene, atlas, r, &mut damage);
        }
        self.carets = scene.carets.clone();
        self.caret_on = false;
        damage.extend(self.set_caret(caret_on));
        self.total_pixels += self.last_pixels;
        damage
    }

    /// Show or hide the carets. Costs the area of the carets.
    pub fn set_caret(&mut self, on: bool) -> Vec<Damage> {
        if on == self.caret_on {
            return Vec::new();
        }
        self.caret_on = on;
        let mut damage = Vec::new();
        for r in self.carets.clone() {
            let Some(d) = self.clip(&r) else { continue };
            if on {
                let px = self.px(r.color);
                let a = u32::from(r.color[3]);
                for y in d.y..d.y + d.h {
                    let row = ((y * self.width + d.x) * 4) as usize;
                    for p in self.front[row..row + (d.w * 4) as usize].chunks_exact_mut(4) {
                        blend(p, px, a);
                    }
                }
            } else {
                self.restore(d);
            }
            damage.push(d);
        }
        damage
    }

    fn clip(&self, r: &Rect) -> Option<Damage> {
        let x0 = (r.x.round().max(0.0) as u32).min(self.width);
        let y0 = (r.y.round().max(0.0) as u32).min(self.height);
        let x1 = ((r.x + r.w).round().max(0.0) as u32).min(self.width);
        let y1 = ((r.y + r.h).round().max(0.0) as u32).min(self.height);
        (x1 > x0 && y1 > y0).then_some(Damage {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }

    /// Copy a rectangle of `base` to `front`.
    fn restore(&mut self, d: Damage) {
        for y in d.y..d.y + d.h {
            let row = ((y * self.width + d.x) * 4) as usize;
            let n = (d.w * 4) as usize;
            self.front[row..row + n].copy_from_slice(&self.base[row..row + n]);
        }
    }

    fn draw_bands(
        &mut self,
        scene: &Scene,
        atlas: &Atlas,
        bands: (usize, usize),
        damage: &mut Vec<Damage>,
    ) {
        let y0 = bands.0 as u32 * self.band_h;
        let y1 = (bands.1 as u32 * self.band_h).min(self.height);
        if y1 <= y0 {
            return;
        }
        let clip = Damage {
            x: 0,
            y: y0,
            w: self.width,
            h: y1 - y0,
        };
        for r in &scene.below {
            self.fill(r, clip);
        }
        for q in &scene.glyphs {
            self.glyph(q, atlas, clip);
        }
        for r in &scene.above {
            self.fill(r, clip);
        }
        self.restore(clip);
        self.last_pixels += u64::from(clip.w) * u64::from(clip.h);
        damage.push(clip);
    }

    fn fill(&mut self, r: &Rect, clip: Damage) {
        let Some(d) = self.clip(r) else { return };
        let (ya, yb) = (d.y.max(clip.y), (d.y + d.h).min(clip.y + clip.h));
        let px = self.px(r.color);
        let a = u32::from(r.color[3]);
        for y in ya..yb {
            let row = ((y * self.width + d.x) * 4) as usize;
            for p in self.base[row..row + (d.w * 4) as usize].chunks_exact_mut(4) {
                blend(p, px, a);
            }
        }
    }

    fn glyph(&mut self, q: &Quad, atlas: &Atlas, clip: Damage) {
        let (qx, qy) = (q.x as i64, q.y as i64);
        let (w, h) = (q.w as i64, q.h as i64);
        let ya = qy.max(i64::from(clip.y));
        let yb = (qy + h).min(i64::from(clip.y + clip.h));
        let xa = qx.max(0);
        let xb = (qx + w).min(i64::from(self.width));
        if ya >= yb || xa >= xb {
            return;
        }
        let (r, g, b) = match self.order {
            Order::Rgba => (0usize, 1usize, 2usize),
            Order::Bgrx => (2, 1, 0),
        };
        let tint = [
            u32::from(q.color[0]),
            u32::from(q.color[1]),
            u32::from(q.color[2]),
        ];
        for y in ya..yb {
            let trow = ((q.v as i64 + (y - qy)) * i64::from(atlas.width) + q.u as i64 + (xa - qx))
                as usize
                * 4;
            let orow = (y as usize * self.width as usize + xa as usize) * 4;
            let n = (xb - xa) as usize;
            let texels = &atlas.pixels[trow..trow + n * 4];
            let out = &mut self.base[orow..orow + n * 4];
            for (t, o) in texels.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                let a = u32::from(t[3]);
                if a == 0 {
                    continue;
                }
                let inv = 255 - a;
                // The atlas is premultiplied; the tint scales the colour.
                o[r] = ((u32::from(t[0]) * tint[0] + u32::from(o[r]) * inv) / 255).min(255) as u8;
                o[g] = ((u32::from(t[1]) * tint[1] + u32::from(o[g]) * inv) / 255).min(255) as u8;
                o[b] = ((u32::from(t[2]) * tint[2] + u32::from(o[b]) * inv) / 255).min(255) as u8;
                o[3] = 255;
            }
        }
    }
}

/// Source-over of an unpremultiplied colour with alpha `a` onto an opaque
/// pixel. Opaque colours are copied.
pub(crate) fn blend(p: &mut [u8], px: [u8; 4], a: u32) {
    if a >= 255 {
        p.copy_from_slice(&px);
    } else if a > 0 {
        let inv = 255 - a;
        for k in 0..3 {
            p[k] = ((u32::from(px[k]) * a + u32::from(p[k]) * inv + 127) / 255) as u8;
        }
        p[3] = 255;
    }
}

impl std::fmt::Debug for Retained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Retained")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}
