//! The font families installed on this machine.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use parley::FontContext;
use parley::fontique::{Blob, FontInfo, GenericFamily, SourceKind};
use swash::FontRef;

/// The machine's font list, read once: asking the system takes several
/// milliseconds, and an editor and the labels around it use the same fonts.
static INSTALLED: OnceLock<FontContext> = OnceLock::new();

/// The bytes of a font file, shared.
pub type FontFile = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// The font the application brings along, for a machine without one.
static BUNDLED: OnceLock<FontFile> = OnceLock::new();

/// Text is drawn with `font` on a machine where no installed font has Latin
/// letters: a minimal Linux system has none at all, and without this an
/// editor there is empty. Call it before the first view and before
/// [`prepare`].
pub fn bundle(font: FontFile) {
    // The first one stays: views may have been built with it.
    let _ = BUNDLED.set(font);
}

/// Read the installed fonts now, for the first editor view. The application
/// calls this on a thread while its window opens; a view that is there
/// first waits for it or reads them itself.
pub fn prepare() {
    installed_fonts();
}

fn installed_fonts() -> &'static FontContext {
    INSTALLED.get_or_init(|| {
        let mut fonts = FontContext::new();
        // One mapping of each file for all contexts.
        fonts.source_cache.make_shared();
        if let Some(font) = BUNDLED.get()
            && !can_write(&mut fonts)
        {
            add(&mut fonts, font.clone());
        }
        fonts
    })
}

/// Whether any family has Latin letters. Ends at the first one, which is
/// nearly always the first family looked at.
fn can_write(fonts: &mut FontContext) -> bool {
    let names: Vec<String> = fonts.collection.family_names().map(str::to_owned).collect();
    names.iter().any(|name| find(fonts, name).is_some())
}

/// Give `fonts` a font for every request that names no installed family.
fn add(fonts: &mut FontContext, font: FontFile) {
    let added = fonts.collection.register_fonts(Blob::new(font), None);
    for generic in [
        GenericFamily::Monospace,
        GenericFamily::SansSerif,
        GenericFamily::SystemUi,
    ] {
        fonts
            .collection
            .append_generic_families(generic, added.iter().map(|(family, _)| *family));
    }
}

/// A context of its own over the installed fonts: what one view looks up or
/// adds, no other sees.
pub(crate) fn context() -> FontContext {
    installed_fonts().clone()
}

/// The regular face of an installed family.
#[derive(Clone)]
pub struct Font {
    /// The font file; shared, not copied.
    pub data: Blob<u8>,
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
    // Several files can hold the regular face of one family, and one of
    // them may have no letters. The order they were found in differs from
    // one look at the machine to the next, so it must not decide.
    let regular = family.default_font()?;
    let regular = (regular.width(), regular.style(), regular.weight());
    let mut faces: Vec<&FontInfo> = family.fonts().iter().collect();
    faces.sort_by_cached_key(|f| {
        (
            (f.width(), f.style(), f.weight()) != regular,
            place(f.source().kind()),
            f.index(),
        )
    });
    faces.into_iter().find_map(|face| {
        let data = face.load(Some(&mut fonts.source_cache))?;
        let fixed_width = fixed_width(&data, face.index())?;
        Some(Font {
            data,
            index: face.index(),
            fixed_width,
        })
    })
}

/// Where a face is kept, to order faces by.
fn place(source: &SourceKind) -> (Option<PathBuf>, Vec<u8>) {
    match source {
        SourceKind::Path(path) => (Some(path.to_path_buf()), Vec::new()),
        // Given to Sorite, not found: only a few, told apart by content.
        SourceKind::Memory(data) => (None, data.as_ref().to_vec()),
    }
}

/// Whether narrow and wide letters advance alike, measured: the flag some
/// fonts carry for it is often wrong. `None` for a font without letters
/// (symbols, emoji).
fn fixed_width(data: &Blob<u8>, index: u32) -> Option<bool> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use parley::fontique::{Collection, CollectionOptions, FontInfoOverride, FontWeight};

    /// A machine without fonts (Debian 12 and Ubuntu 22.04 as installed in
    /// a container): the editor, tabs and file names were empty.
    #[test]
    fn a_machine_without_fonts_writes_with_the_bundled_one() {
        let mut machine = FontContext::new();
        let names: Vec<String> = machine
            .collection
            .family_names()
            .map(str::to_owned)
            .collect();
        let Some(font) = names.iter().find_map(|name| find(&mut machine, name)) else {
            eprintln!("skipped: this machine has no text font to stand for the bundled one");
            return;
        };
        let bundled: FontFile = Arc::new(font.data.as_ref().to_vec());

        let mut bare = FontContext::new();
        bare.collection = Collection::new(CollectionOptions {
            system_fonts: false,
            ..Default::default()
        });
        assert!(!can_write(&mut bare));
        add(&mut bare, bundled);
        // What a view gets is a copy.
        let mut view = bare.clone();
        assert!(can_write(&mut view));
        let width = |fonts: &mut FontContext, family: &str| {
            let mut layouts = parley::LayoutContext::<()>::new();
            let mut b = layouts.ranged_builder(fonts, "fn", 1.0, true);
            b.push_default(parley::StyleProperty::FontFamily(
                parley::FontFamily::Source(family.into()),
            ));
            let mut layout = b.build("fn");
            layout.break_all_lines(None);
            layout.width()
        };
        let list = crate::Style::new(13.0).family;
        for family in [list.as_str(), "system-ui, sans-serif"] {
            assert!(width(&mut view, family) > 0.0, "{family}");
        }
    }

    /// A family whose regular face exists twice, once without letters: the
    /// answer is the same whichever was found first (macOS, run
    /// 51803266062: a listed family was not found when asked for).
    #[test]
    fn a_family_with_two_regular_faces_does_not_depend_on_their_order() {
        let mut fonts = FontContext::new();
        let names: Vec<String> = fonts.collection.family_names().map(str::to_owned).collect();
        let (mut letters, mut symbols) = (None, None);
        for name in names {
            let Some(family) = fonts.collection.family_by_name(&name) else {
                continue;
            };
            let Some(face) = family.default_font().filter(|f| f.index() == 0) else {
                continue;
            };
            let Some(data) = face.load(Some(&mut fonts.source_cache)) else {
                continue;
            };
            match fixed_width(&data, 0) {
                Some(_) => letters = letters.or(Some(data)),
                None => symbols = symbols.or(Some(data)),
            }
        }
        let (Some(letters), Some(symbols)) = (letters, symbols) else {
            eprintln!("skipped: this machine lacks a text font or a symbol font");
            return;
        };
        let found = |order: [&Blob<u8>; 2]| {
            let mut fonts = FontContext::new();
            for data in order {
                fonts.collection.register_fonts(
                    data.clone(),
                    Some(FontInfoOverride {
                        family_name: Some("Two Faces 7f3a"),
                        weight: Some(FontWeight::NORMAL),
                        ..Default::default()
                    }),
                );
            }
            find(&mut fonts, "Two Faces 7f3a").map(|f| f.data.id())
        };
        assert_eq!(found([&letters, &symbols]), Some(letters.id()));
        assert_eq!(found([&symbols, &letters]), Some(letters.id()));
    }
}
