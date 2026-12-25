//! The font families installed on this machine.

use parley::FontContext;
use swash::FontRef;

/// The regular face of an installed family.
#[derive(Clone)]
pub struct Font {
    /// The font file; shared, not copied.
    pub data: parley::fontique::Blob<u8>,
    /// Its face in a font collection.
    pub index: u32,
    /// Every character has the same width.
    pub fixed_width: bool,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("bytes", &self.data.len())
            .field("index", &self.index)
            .field("fixed_width", &self.fixed_width)
            .finish()
    }
}

/// An installed family that can draw Latin text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub name: String,
    pub fixed_width: bool,
}

pub(crate) fn find(fonts: &mut FontContext, name: &str) -> Option<Font> {
    let family = fonts.collection.family_by_name(name)?;
    let face = family.default_font()?;
    let data = face.load(Some(&mut fonts.source_cache))?;
    let fixed_width = fixed_width(&data, face.index())?;
    Some(Font {
        data,
        index: face.index(),
        fixed_width,
    })
}

/// Whether narrow and wide letters advance alike, measured: the flag some
/// fonts carry for it is often wrong. `None` for a font without letters
/// (symbols, emoji).
fn fixed_width(data: &parley::fontique::Blob<u8>, index: u32) -> Option<bool> {
    let font = FontRef::from_index(data.as_ref(), index as usize)?;
    let (map, widths) = (font.charmap(), font.glyph_metrics(&[]));
    let mut first = None;
    let mut same = true;
    for c in ['i', 'M', '.', '0', 'W'] {
        let glyph = map.map(c);
        if glyph == 0 {
            return None;
        }
        let width = widths.advance_width(glyph);
        same &= *first.get_or_insert(width) == width;
    }
    Some(same)
}

/// Every installed family with Latin letters, by name. Reads every
/// family's file: not for the thread that draws.
pub fn installed() -> Vec<Family> {
    let mut fonts = FontContext::new();
    let names: Vec<String> = fonts.collection.family_names().map(str::to_owned).collect();
    let mut out: Vec<Family> = names
        .into_iter()
        // macOS keeps its private families under names with a dot.
        .filter(|name| !name.starts_with('.'))
        .filter_map(|name| {
            let font = find(&mut fonts, &name)?;
            fonts.source_cache.prune(0, true);
            Some(Family {
                name,
                fixed_width: font.fixed_width,
            })
        })
        .collect();
    out.sort_by_key(|f| f.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name);
    out
}
