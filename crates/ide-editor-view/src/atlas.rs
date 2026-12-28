//! Glyph atlas: one RGBA texture that grows to a fixed bound.

use std::collections::HashMap;

use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub font: u64,
    pub index: u32,
    pub size: u32,
    pub coords: u64,
    pub glyph: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Slot {
    pub u: u16,
    pub v: u16,
    pub w: u16,
    pub h: u16,
    pub left: i16,
    pub top: i16,
    /// A colour glyph: drawn untinted.
    pub color: bool,
}

const WIDTH: u32 = 1024;
const START_HEIGHT: u32 = 256;
const MAX_HEIGHT: u32 = 4096;

pub struct Atlas {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA, `width * height * 4` bytes.
    pub pixels: Vec<u8>,
    /// Rows changed since the host last uploaded: `y0..y1`.
    pub dirty: Option<(u32, u32)>,
    /// Bumped when the texture was reallocated or cleared: upload all of it.
    pub generation: u64,
    /// Bumped when the atlas was cleared: every cached slot is void.
    pub epoch: u64,
    map: HashMap<GlyphKey, Option<Slot>>,
    /// The font files the keys of `map` name. Text layout lets go of a file
    /// that was not used for a while and gives it another number when it is
    /// read again: the same glyphs would be drawn into the atlas again, and
    /// it would grow to its bound.
    fonts: HashMap<u64, parley::fontique::Blob<u8>>,
    x: u32,
    y: u32,
    row: u32,
    scale: ScaleContext,
}

impl Default for Atlas {
    fn default() -> Self {
        Self::new()
    }
}

impl Atlas {
    pub fn new() -> Self {
        let mut atlas = Self {
            width: WIDTH,
            height: START_HEIGHT,
            pixels: vec![0; (WIDTH * START_HEIGHT * 4) as usize],
            dirty: None,
            generation: 0,
            epoch: 0,
            map: HashMap::new(),
            fonts: HashMap::new(),
            x: 0,
            y: 0,
            row: 0,
            scale: ScaleContext::new(),
        };
        atlas.reset();
        atlas
    }

    fn reset(&mut self) {
        self.pixels.fill(0);
        self.map.clear();
        self.fonts.clear();
        // A white block for solid rectangles, so a frame is one mesh.
        for y in 0..4 {
            for x in 0..4 {
                let i = ((y * self.width + x) * 4) as usize;
                self.pixels[i..i + 4].fill(255);
            }
        }
        self.x = 5;
        self.y = 0;
        self.row = 5;
        self.generation += 1;
        self.dirty = Some((0, self.height));
    }

    /// Texture coordinates of an opaque white pixel.
    pub fn white(&self) -> (f32, f32) {
        (1.5, 1.5)
    }

    pub fn glyphs(&self) -> usize {
        self.map.len()
    }

    pub fn bytes(&self) -> usize {
        self.pixels.len()
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 1 > self.width {
            return None;
        }
        if self.x + w + 1 > self.width {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        while self.y + h + 1 > self.height {
            if self.height >= MAX_HEIGHT {
                return None;
            }
            self.height *= 2;
            self.pixels
                .resize((self.width * self.height * 4) as usize, 0);
            self.generation += 1;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h + 1);
        Some(at)
    }

    /// The slot of a glyph, rasterising it on first use. `None` for a glyph
    /// with no pixels (a space). `Err(())` when the atlas was full and has
    /// been cleared: the caller starts its layout again.
    pub(crate) fn slot(
        &mut self,
        key: GlyphKey,
        font: &parley::FontData,
        size: f32,
        coords: impl Iterator<Item = i16>,
    ) -> Result<Option<Slot>, ()> {
        if let Some(slot) = self.map.get(&key) {
            return Ok(*slot);
        }
        self.fonts
            .entry(font.data.id())
            .or_insert_with(|| font.data.clone());
        let image = FontRef::from_index(font.data.as_ref(), font.index as usize).and_then(|f| {
            let mut scaler = self
                .scale
                .builder(f)
                .size(size)
                .hint(true)
                .normalized_coords(coords)
                .build();
            Render::new(&[
                Source::ColorOutline(0),
                Source::ColorBitmap(StrikeWith::BestFit),
                Source::Outline,
            ])
            .format(Format::Alpha)
            .render(&mut scaler, key.glyph as u16)
        });
        let Some(image) = image else {
            self.map.insert(key, None);
            return Ok(None);
        };
        let (w, h) = (image.placement.width, image.placement.height);
        if w == 0 || h == 0 {
            self.map.insert(key, None);
            return Ok(None);
        }
        let Some((x, y)) = self.allocate(w, h) else {
            self.reset();
            self.epoch += 1;
            return Err(());
        };
        let color = matches!(image.content, Content::Color);
        for row in 0..h {
            let to = (((y + row) * self.width + x) * 4) as usize;
            let out = &mut self.pixels[to..to + (w * 4) as usize];
            if color {
                // Colour bitmaps come with straight alpha.
                let from = (row * w * 4) as usize;
                for (px, src) in out
                    .chunks_exact_mut(4)
                    .zip(image.data[from..from + (w * 4) as usize].chunks_exact(4))
                {
                    let a = src[3] as u32;
                    for k in 0..3 {
                        px[k] = (src[k] as u32 * a / 255) as u8;
                    }
                    px[3] = src[3];
                }
            } else {
                let from = (row * w) as usize;
                for (px, a) in out
                    .chunks_exact_mut(4)
                    .zip(&image.data[from..from + w as usize])
                {
                    px.fill(*a);
                }
            }
        }
        let (y0, y1) = self.dirty.unwrap_or((y, y + h));
        self.dirty = Some((y0.min(y), y1.max(y + h)));
        let slot = Slot {
            u: x as u16,
            v: y as u16,
            w: w as u16,
            h: h as u16,
            left: image.placement.left as i16,
            top: image.placement.top as i16,
            color,
        };
        self.map.insert(key, Some(slot));
        Ok(Some(slot))
    }
}

impl std::fmt::Debug for Atlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Atlas")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}
