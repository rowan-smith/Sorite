//! Text in one font file that is not installed (the Font Inspector),
//! shaped and drawn by the same code as the editor's text: Parley, and
//! swash for the glyphs. No other font steps in for what it lacks.
//!
//! A font comes from a file that a person opened, so it may be damaged or
//! made to do harm. Sizes, text and pictures have bounds here; that a font
//! takes long or ends in a panic is for the caller, who draws on a thread.

use parley::fontique::{
    Blob, Collection, CollectionOptions, FontInfoOverride, FontWeight, SourceCache,
};
use parley::setting::Tag;
use parley::{
    FontContext, FontFamily, FontFeature, FontFeatures, FontVariation, FontVariations,
    LayoutContext, LineHeight, PositionedLayoutItem, StyleProperty,
};
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;

use crate::fonts::FontFile;

/// Most characters of one text.
pub const MAX_TEXT: usize = 4_000;
/// Largest size of text, in pixels.
pub const MAX_SIZE: f32 = 512.0;
/// Most pixels of one drawing.
pub const MAX_PIXELS: usize = 8 * 1024 * 1024;
const MAX_SIDE: f32 = 8192.0;
/// The name that the font has here, whatever it calls itself.
const FAMILY: &str = "Specimen";

/// How text is set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Setting {
    /// Size in pixels.
    pub px: f32,
    /// Axes of a variable font and their values.
    pub axes: Vec<([u8; 4], f32)>,
    /// Features, and whether they are on.
    pub features: Vec<([u8; 4], bool)>,
    /// Red, green and blue of glyphs without colours of their own.
    pub ink: [u8; 3],
    /// Where lines break.
    pub width: Option<f32>,
}

/// A drawn text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    /// Rows from the top; colours are multiplied by the last channel.
    pub rgba: Vec<u8>,
    /// Glyphs of it, and how many of them are the one for what is missing.
    pub glyphs: usize,
    pub missing: usize,
    /// It is larger than is drawn: the end is left out.
    pub cut: bool,
}

/// A font that text can be drawn with.
pub struct Specimen {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    scale: ScaleContext,
    weight: FontWeight,
}

impl std::fmt::Debug for Specimen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Specimen").finish_non_exhaustive()
    }
}

impl Specimen {
    /// The first font of `file`. `None`: the text engine finds none in it.
    pub fn new(file: FontFile) -> Option<Self> {
        let mut fonts = FontContext {
            collection: Collection::new(CollectionOptions {
                system_fonts: false,
                ..CollectionOptions::default()
            }),
            source_cache: SourceCache::default(),
        };
        let added = fonts.collection.register_fonts(
            Blob::new(file),
            Some(FontInfoOverride {
                family_name: Some(FAMILY),
                ..Default::default()
            }),
        );
        let (_, faces) = added.first()?;
        // Asked for as it is, nothing makes it bolder or slanted.
        let weight = faces.first()?.weight();
        Some(Self {
            fonts,
            layouts: LayoutContext::new(),
            scale: ScaleContext::new(),
            weight,
        })
    }

    /// Draw `text`, at most [`MAX_TEXT`] characters of it.
    pub fn draw(&mut self, text: &str, setting: &Setting) -> Drawn {
        let px = setting.px.clamp(1.0, MAX_SIZE);
        let end = text.char_indices().nth(MAX_TEXT);
        let text = end.map_or(text, |(at, _)| &text[..at]);
        let mut cut = end.is_some();
        let mut lay = |line: LineHeight| {
            let axes: Vec<FontVariation> = (setting.axes.iter())
                .map(|(tag, value)| FontVariation::new(Tag::new(tag), *value))
                .collect();
            let features: Vec<FontFeature> = (setting.features.iter())
                .map(|(tag, on)| FontFeature::new(Tag::new(tag), u16::from(*on)))
                .collect();
            let mut b = self
                .layouts
                .ranged_builder(&mut self.fonts, text, 1.0, false);
            b.push_default(StyleProperty::FontFamily(FontFamily::Source(FAMILY.into())));
            b.push_default(StyleProperty::FontSize(px));
            b.push_default(StyleProperty::FontWeight(self.weight));
            b.push_default(StyleProperty::FontVariations(FontVariations::List(
                axes.into(),
            )));
            b.push_default(StyleProperty::FontFeatures(FontFeatures::List(
                features.into(),
            )));
            b.push_default(line);
            let mut layout = b.build(text);
            layout.break_all_lines(setting.width.map(|w| w.max(px)));
            layout
        };
        let mut layout = lay(LineHeight::MetricsRelative(1.0));
        // A font can claim to be a hundred times as high as it is large.
        let tall = |h: f32| !(h > 0.0 && h < px * 4.0);
        if layout
            .lines()
            .next()
            .is_some_and(|l| tall(l.metrics().line_height))
        {
            layout = lay(LineHeight::FontSizeRelative(1.25));
        }
        let (wide, high) = (layout.width().ceil(), layout.height().ceil());
        // Shapes may reach out of the space they take.
        let edge = (px / 4.0).ceil();
        let (w, h) = (wide + edge * 2.0, high + edge * 2.0);
        if !(w.is_finite() && h.is_finite()) {
            return Drawn {
                cut: true,
                ..Drawn::default()
            };
        }
        cut |= w > MAX_SIDE || h > MAX_SIDE;
        let w = w.clamp(1.0, MAX_SIDE) as usize;
        let mut h = h.clamp(1.0, MAX_SIDE) as usize;
        if w * h > MAX_PIXELS {
            h = MAX_PIXELS / w;
            cut = true;
        }
        let mut out = Drawn {
            width: w as u32,
            height: h as u32,
            rgba: vec![0; w * h * 4],
            cut,
            ..Drawn::default()
        };
        for line in layout.lines() {
            if line.metrics().block_min_coord > h as f32 {
                break;
            }
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let font = run.run().font();
                let Some(face) = FontRef::from_index(font.data.as_ref(), font.index as usize)
                else {
                    continue;
                };
                let coords = run.run().normalized_coords();
                let mut scaler = (self.scale.builder(face))
                    .size(px)
                    .normalized_coords(coords.iter().map(|c| c.to_bits()))
                    .build();
                for glyph in run.positioned_glyphs() {
                    out.glyphs += 1;
                    out.missing += usize::from(glyph.id == 0);
                    let (x, y) = (glyph.x + edge, glyph.y + edge);
                    let image = Render::new(&[
                        Source::ColorOutline(0),
                        Source::ColorBitmap(StrikeWith::BestFit),
                        Source::Outline,
                        Source::Bitmap(StrikeWith::BestFit),
                    ])
                    .format(Format::Alpha)
                    .render(&mut scaler, glyph.id as u16);
                    if let Some(image) = image {
                        put(&mut out, &image, x, y, setting.ink);
                    }
                }
            }
        }
        out
    }
}

/// Lay a glyph over what is drawn already; parts outside are left out.
fn put(out: &mut Drawn, image: &swash::scale::image::Image, x: f32, y: f32, ink: [u8; 3]) {
    let left = x.round() as i64 + i64::from(image.placement.left);
    let top = y.round() as i64 - i64::from(image.placement.top);
    let (w, h) = (
        image.placement.width as usize,
        image.placement.height as usize,
    );
    let color = matches!(image.content, Content::Color);
    let bytes = if color { 4 } else { 1 };
    if w == 0 || image.data.len() < w * h * bytes {
        return;
    }
    for (row, pixels) in image.data.chunks_exact(w * bytes).take(h).enumerate() {
        let to = top + row as i64;
        if to < 0 || to >= i64::from(out.height) {
            continue;
        }
        for (column, pixel) in pixels.chunks_exact(bytes).enumerate() {
            let at = left + column as i64;
            if at < 0 || at >= i64::from(out.width) {
                continue;
            }
            let (rgb, alpha) = match pixel {
                [r, g, b, a] => ([*r, *g, *b], u32::from(*a)),
                _ => (ink, u32::from(pixel[0])),
            };
            if alpha == 0 {
                continue;
            }
            let place = (to as usize * out.width as usize + at as usize) * 4;
            let under = &mut out.rgba[place..place + 4];
            let over = |new: u32, old: u8| {
                (new * alpha / 255 + u32::from(old) * (255 - alpha) / 255).min(255) as u8
            };
            for (channel, new) in under[..3].iter_mut().zip(rgb) {
                *channel = over(new.into(), *channel);
            }
            under[3] = over(255, under[3]);
        }
    }
}
