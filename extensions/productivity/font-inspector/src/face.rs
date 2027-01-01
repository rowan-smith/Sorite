//! What one font says of itself.

use ide_artifacts::{ArtifactError, Budget, FontAxis, FontEntry, FontFeature, FontInstance};

use crate::cmap;
use crate::sfnt::{Tables, Tag, be16, be32, bi16, fixed, tag_text};

/// Longest text that is shown of one name.
const MAX_TEXT: usize = 300;
const MAX_AXES: usize = 64;
const MAX_INSTANCES: usize = 512;
const MAX_FEATURES: usize = 512;

/// Names that are shown, by their number in the `name` table.
const NAMES: [(u16, &str); 12] = [
    (4, "Full name"),
    (6, "PostScript name"),
    (5, "Version"),
    (8, "Manufacturer"),
    (9, "Designer"),
    (11, "Website"),
    (12, "Designer's website"),
    (0, "Copyright"),
    (7, "Trademark"),
    (13, "Licence"),
    (14, "Licence address"),
    (10, "Description"),
];

/// What a font's list shows besides what [`FontEntry`] has.
#[derive(Debug, Default)]
pub struct About {
    pub names: Vec<(&'static str, String)>,
    pub metrics: Vec<(&'static str, String)>,
    /// What the font is allowed to be used for, as it says.
    pub embedding: Option<&'static str>,
    pub outlines: Vec<&'static str>,
    pub scripts: Vec<String>,
    /// Glyphs that a character leads to.
    pub reached: u32,
    pub selectors: usize,
    pub warnings: Vec<String>,
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    for (letters, c) in text.trim().chars().enumerate() {
        if letters == MAX_TEXT {
            out.push('…');
            break;
        }
        let hidden = c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
        out.push(if hidden { ' ' } else { c });
    }
    out
}

struct Names<'a>(Option<&'a [u8]>);

impl Names<'_> {
    /// The name `id`: in English for Windows first, then in any language
    /// there, then as Unicode, then as old Macintosh text.
    fn get(&self, id: u16) -> Option<String> {
        let table = self.0?;
        let store = usize::from(be16(table, 4)?);
        let mut best: Option<(u8, String)> = None;
        for i in 0..usize::from(be16(table, 2)?).min(4096) {
            let field = |n: usize| be16(table, 6 + i * 12 + n * 2);
            let (Some(platform), Some(encoding), Some(language), Some(name)) =
                (field(0), field(1), field(2), field(3))
            else {
                break;
            };
            if name != id {
                continue;
            }
            let rank = match (platform, encoding, language) {
                (3, 0 | 1 | 10, 0x409) => 5,
                (3, 0 | 1 | 10, l) if l & 0xFF == 9 => 4,
                (3, 0 | 1 | 10, _) => 3,
                (0, ..) => 2,
                (1, 0, _) => 1,
                _ => continue,
            };
            if best.as_ref().is_some_and(|(b, _)| *b >= rank) {
                continue;
            }
            let (Some(len), Some(from)) = (field(4), field(5)) else {
                break;
            };
            let from = store + usize::from(from);
            let Some(bytes) = table.get(from..from + usize::from(len)) else {
                continue;
            };
            let text = if rank == 1 {
                let letter = |b: &u8| match b {
                    0..=0x7F => char::from(*b),
                    0xA8 => '®',
                    0xA9 => '©',
                    0xAA => '™',
                    _ => '?',
                };
                bytes.iter().map(letter).collect()
            } else {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|b| u16::from_be_bytes([b[0], b[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            };
            let text = plain(&text);
            if !text.is_empty() {
                best = Some((rank, text));
            }
        }
        best.map(|(_, text)| text)
    }
}

/// The axes and named styles of a variable font.
fn variations(fvar: &[u8], names: &Names<'_>) -> Option<(Vec<FontAxis>, Vec<FontInstance>)> {
    let from = usize::from(be16(fvar, 4)?);
    let axes = usize::from(be16(fvar, 8)?).min(MAX_AXES);
    let axis_len = usize::from(be16(fvar, 10)?);
    let instances = usize::from(be16(fvar, 12)?).min(MAX_INSTANCES);
    let instance_len = usize::from(be16(fvar, 14)?);
    if axis_len < 20 || (instances > 0 && instance_len < 4 + axes * 4) {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..axes {
        let at = from + i * axis_len;
        let tag: Tag = fvar.get(at..at + 4)?.try_into().ok()?;
        let (min, default, max) = (
            fixed(fvar, at + 4)?,
            fixed(fvar, at + 8)?,
            fixed(fvar, at + 12)?,
        );
        if !(min <= default && default <= max) {
            return None;
        }
        out.push(FontAxis {
            tag: tag_text(tag),
            name: names
                .get(be16(fvar, at + 18)?)
                .unwrap_or_else(|| tag_text(tag)),
            min,
            default,
            max,
            hidden: be16(fvar, at + 16)? & 1 == 1,
        });
    }
    let from = from + axes * axis_len;
    let mut styles = Vec::new();
    for i in 0..instances {
        let at = from + i * instance_len;
        let Some(name) = be16(fvar, at) else {
            break;
        };
        let values: Option<Vec<f32>> = (0..axes).map(|a| fixed(fvar, at + 4 + a * 4)).collect();
        let Some(values) = values else {
            break;
        };
        styles.push(FontInstance {
            name: names
                .get(name)
                .unwrap_or_else(|| format!("Style {}", i + 1)),
            values,
        });
    }
    Some((out, styles))
}

/// The features and scripts of `GSUB` or `GPOS`.
fn layout(table: &[u8], features: &mut Vec<String>, scripts: &mut Vec<String>) -> Option<()> {
    let list = |at: usize, into: &mut Vec<String>| {
        let from = usize::from(be16(table, at)?);
        for i in 0..usize::from(be16(table, from)?) {
            let record = from + 2 + i * 6;
            let tag = tag_text(table.get(record..record + 4)?.try_into().ok()?);
            if into.len() < MAX_FEATURES && !into.contains(&tag) {
                into.push(tag);
            }
        }
        Some(())
    };
    list(4, scripts)?;
    list(6, features)
}

/// What the common features are for, in words.
fn feature_name(tag: &str) -> Option<String> {
    let known = match tag {
        "aalt" => "All alternates",
        "calt" => "Contextual alternates",
        "case" => "Forms for capitals",
        "ccmp" => "Composition",
        "clig" => "Contextual ligatures",
        "cpsp" => "Spacing of capitals",
        "c2sc" => "Small capitals from capitals",
        "dlig" => "Optional ligatures",
        "dnom" => "Denominators",
        "frac" => "Fractions",
        "hist" => "Historical forms",
        "kern" => "Kerning",
        "liga" => "Ligatures",
        "lnum" => "Lining figures",
        "locl" => "Forms of a language",
        "mark" => "Places of marks",
        "mkmk" => "Marks on marks",
        "numr" => "Numerators",
        "onum" => "Oldstyle figures",
        "ordn" => "Ordinals",
        "pnum" => "Proportional figures",
        "rlig" => "Required ligatures",
        "salt" => "Stylistic alternates",
        "sinf" => "Scientific inferiors",
        "smcp" => "Small capitals",
        "subs" => "Subscript",
        "sups" => "Superscript",
        "swsh" => "Swashes",
        "titl" => "Titling forms",
        "tnum" => "Figures of one width",
        "zero" => "Zero with a slash",
        _ => {
            let set = |from: &str| tag.strip_prefix(from)?.parse::<u8>().ok();
            return set("ss")
                .map(|n| format!("Stylistic set {n}"))
                .or_else(|| set("cv").map(|n| format!("Variant {n}")));
        }
    };
    Some(known.into())
}

fn weight_name(weight: u16) -> Option<&'static str> {
    Some(match weight {
        100 => "Thin",
        200 => "Extra light",
        300 => "Light",
        400 => "Regular",
        500 => "Medium",
        600 => "Semibold",
        700 => "Bold",
        800 => "Extra bold",
        900 => "Black",
        _ => return None,
    })
}

/// `400, Regular`.
pub fn weight_text(weight: u16) -> String {
    match weight_name(weight) {
        Some(name) => format!("{weight}, {name}"),
        None => weight.to_string(),
    }
}

fn embedding(fs_type: u16) -> &'static str {
    // The least strict of several counts, as the format says.
    match fs_type & 0xF {
        0 => "may be embedded and installed",
        f if f & 8 != 0 => "may be embedded for editing",
        f if f & 4 != 0 => "may be embedded for viewing and printing",
        _ => "may not be embedded without permission",
    }
}

/// Read a font. Fails only when it is none: what is missing is a warning.
pub fn read(
    tables: &Tables<'_>,
    index: u32,
    budget: &Budget,
) -> Result<(FontEntry, About), ArtifactError> {
    budget.check()?;
    let mut about = About::default();
    let table = |tag: &Tag| tables.get(tag).unwrap_or_default();
    for tag in &tables.missing {
        let text = format!("The table {} lies outside the file.", tag_text(*tag));
        about.warnings.push(text);
    }
    let (head, hhea, os2, post) = (
        table(b"head"),
        table(b"hhea"),
        table(b"OS/2"),
        table(b"post"),
    );
    let names = Names(tables.get(b"name"));
    let glyphs = u32::from(be16(table(b"maxp"), 4).unwrap_or_default());

    let mut undrawn = Vec::new();
    for (tag, what) in [(b"head", "its head"), (b"maxp", "its number of glyphs")] {
        if !tables.has(tag) {
            undrawn.push(what);
        }
    }
    for (tag, what) in [
        (b"glyf", "TrueType"),
        (b"CFF ", "PostScript (CFF)"),
        (b"CFF2", "PostScript (CFF2)"),
        (b"COLR", "in colours (COLR)"),
        (b"SVG ", "in colours (SVG)"),
        (b"CBDT", "pixels in colours (CBDT)"),
        (b"sbix", "pixels in colours (sbix)"),
        (b"EBDT", "pixels"),
    ] {
        if tables.has(tag) {
            about.outlines.push(what);
        }
    }
    if about.outlines.is_empty() {
        undrawn.push("the shapes of its glyphs");
    }
    let undrawn = (!undrawn.is_empty())
        .then(|| format!("The font cannot be drawn: it lacks {}.", undrawn.join(", ")));

    let coverage = match tables.get(b"cmap") {
        Some(cmap) => {
            about.selectors = cmap::selectors(cmap);
            cmap::read(cmap, glyphs, budget)?
        }
        None => None,
    };
    let coverage = coverage.unwrap_or_else(|| {
        about
            .warnings
            .push("The font does not say which characters it has.".into());
        cmap::Coverage::default()
    });
    about.reached = coverage.reached;
    if coverage.cut {
        about.warnings.push(
            "The list of characters names more than Unicode has; the rest is left out.".into(),
        );
    }
    if coverage.symbols {
        about.warnings.push(
            "A symbol font: its characters have places of their own, not those of letters.".into(),
        );
    }

    let (mut features, mut scripts) = (Vec::new(), Vec::new());
    for tag in [b"GSUB", b"GPOS"] {
        if let Some(t) = tables.get(tag)
            && layout(t, &mut features, &mut scripts).is_none()
        {
            let text = format!("The table {} is damaged.", tag_text(*tag));
            about.warnings.push(text);
        }
    }
    features.sort();
    scripts.sort();
    about.scripts = scripts;

    let (axes, instances) = match tables.get(b"fvar") {
        Some(fvar) => variations(fvar, &names).unwrap_or_else(|| {
            about.warnings.push("The list of axes is damaged.".into());
            Default::default()
        }),
        None => Default::default(),
    };

    for (id, label) in NAMES {
        if let Some(text) = names.get(id) {
            about.names.push((label, text));
        }
    }
    let version = be16(os2, 0);
    let chosen = be16(os2, 62).unwrap_or_default();
    let mac_style = be16(head, 44).unwrap_or_default();
    let units = be16(head, 18).unwrap_or_default();
    // A font may ask for its typographic heights rather than the old ones.
    let (ascent, descent, gap) = if chosen & 0x80 != 0 || !tables.has(b"hhea") {
        (bi16(os2, 68), bi16(os2, 70), bi16(os2, 72))
    } else {
        (bi16(hhea, 4), bi16(hhea, 6), bi16(hhea, 8))
    };
    let (ascent, descent, line_gap) = (
        ascent.unwrap_or_default(),
        descent.unwrap_or_default(),
        gap.unwrap_or_default(),
    );
    let tall = version.is_some_and(|v| v >= 2);
    let height = |at| bi16(os2, at).filter(|v| tall && *v != 0);
    for (label, value) in [
        ("Units per em", Some(units.to_string())),
        ("Ascent", Some(ascent.to_string())),
        ("Descent", Some(descent.to_string())),
        ("Line gap", Some(line_gap.to_string())),
        ("Height of x", height(86).map(|v| v.to_string())),
        ("Height of capitals", height(88).map(|v| v.to_string())),
        (
            "Slant",
            fixed(post, 4)
                .filter(|v| *v != 0.0)
                .map(|v| format!("{v}°")),
        ),
        (
            "Width of letters",
            be32(post, 12)
                .filter(|v| *v != 0)
                .map(|_| "all the same".to_owned()),
        ),
    ] {
        if let Some(value) = value {
            about.metrics.push((label, value));
        }
    }
    about.embedding = be16(os2, 8).map(embedding);

    let entry = FontEntry {
        index,
        family: names
            .get(16)
            .or_else(|| names.get(1))
            .unwrap_or_else(|| "Unnamed font".into()),
        style: names.get(17).or_else(|| names.get(2)).unwrap_or_default(),
        weight: be16(os2, 4).unwrap_or(if mac_style & 1 == 1 { 700 } else { 400 }),
        width: be16(os2, 6).filter(|w| (1..=9).contains(w)).unwrap_or(5),
        italic: chosen & 0x201 != 0 || mac_style & 2 != 0,
        units_per_em: units,
        ascent,
        descent,
        line_gap,
        glyphs,
        axes,
        instances,
        features: features
            .into_iter()
            .map(|tag| FontFeature {
                name: feature_name(&tag),
                tag,
            })
            .collect(),
        coverage: coverage.runs.into(),
        undrawn,
    };
    Ok((entry, about))
}
