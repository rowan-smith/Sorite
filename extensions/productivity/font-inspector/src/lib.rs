//! Font Inspector (P4E-038): what a font file says of itself, and which
//! characters it has. Drawing is the frontend's, with the text engine that
//! draws everything else; [`FontProvider`] hands it the plain font.
//!
//! An artifact provider like those for archives and images: the host reads
//! the file within its limits and hands over the bytes. Every byte is
//! untrusted. Places are checked before they are read, lists and texts are
//! cut, and the unpacked size of a WOFF file has a ceiling.

#![forbid(unsafe_code)]

mod cmap;
mod face;
mod sfnt;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, FontEntry, Inspection, MetaNode, Probe,
    VirtualDocument,
};
use sfnt::{Container, Tables};

/// The local id of the provider.
pub const PROVIDER: &str = "fonts";

/// Most tables that are listed by name.
const MAX_LISTED: usize = 64;

/// Reads TrueType, OpenType, collections and WOFF. Of WOFF2 it reads the
/// beginning only: its tables are packed with Brotli.
#[derive(Debug, Default, Clone, Copy)]
pub struct FontProvider;

fn none() -> ArtifactError {
    ArtifactError::Unsupported("this is no font that it reads".into())
}

const WOFF2: &str = "WOFF2 files are packed with Brotli, which this build does not read. Open the TTF, OTF or WOFF file of the same font.";

/// The plain font, or fonts, of a file.
fn plain<'a>(
    input: &'a ArtifactInput,
    budget: &Budget,
) -> Result<(Container, Cow<'a, [u8]>), ArtifactError> {
    let container = Container::of(&input.bytes).ok_or_else(none)?;
    let bytes = match container {
        Container::Plain | Container::Collection => Cow::Borrowed(&input.bytes[..]),
        Container::Woff => {
            let limit = budget.limits.max_input_bytes;
            Cow::Owned(sfnt::unpack_woff(&input.bytes, limit, budget)?)
        }
        Container::Woff2 => return Err(ArtifactError::Unsupported(WOFF2.into())),
    };
    Ok((container, bytes))
}

/// The characters of a font by script: name, how many, of how many that
/// Unicode has (the version that `ide-text` knows). `coverage` is in order.
/// What belongs to several scripts comes last.
pub fn by_script(coverage: &[(u32, u32)]) -> Vec<(&'static str, u32, u32)> {
    let mut found: BTreeMap<&'static str, (u32, u32)> = BTreeMap::new();
    let mut rest = coverage;
    for (first, last, script) in ide_text::unicode::script_runs() {
        let (have, of) = found.entry(script).or_default();
        *of += last - first + 1;
        while let Some((a, b)) = rest.first() {
            if *a <= last && *b >= first {
                *have += (*b).min(last) - (*a).max(first) + 1;
            }
            if *b > last {
                break;
            }
            rest = &rest[1..];
        }
    }
    let mut out: Vec<_> = (found.into_iter())
        .filter(|(_, (have, _))| *have > 0)
        .map(|(name, (have, of))| (name, have, of))
        .collect();
    let shared = |name: &str| matches!(name, "Common" | "Inherited" | "Unknown");
    out.sort_by_key(|(name, have, _)| (shared(name), std::cmp::Reverse(*have)));
    out
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn size(bytes: u64) -> String {
    let all = grouped(bytes);
    if bytes < 1024 {
        format!("{all} bytes")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB ({all} bytes)", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB ({all} bytes)", bytes as f64 / 1_048_576.0)
    }
}

/// How many characters of `coverage` there are.
pub fn characters(coverage: &[(u32, u32)]) -> u32 {
    coverage.iter().map(|(a, b)| b - a + 1).sum()
}

fn summary(font: &FontEntry, about: &face::About) -> Vec<(String, String)> {
    let mut out = vec![("Family".to_owned(), font.family.clone())];
    let mut fact = |name: &str, value: String| {
        if !value.is_empty() {
            out.push((name.to_owned(), value));
        }
    };
    fact("Style", font.style.clone());
    fact("Weight", face::weight_text(font.weight));
    fact("Characters", grouped(characters(&font.coverage).into()));
    let more = font.glyphs.saturating_sub(about.reached);
    fact(
        "Glyphs",
        match more {
            0 => grouped(font.glyphs.into()),
            _ => format!(
                "{}, {} without a character",
                grouped(font.glyphs.into()),
                grouped(more.into())
            ),
        },
    );
    fact("Shapes", about.outlines.join(", "));
    fact("Embedding", about.embedding.unwrap_or_default().to_owned());
    out
}

/// The list of one font, `depth` levels in.
fn nodes(font: &FontEntry, about: &face::About, tables: &Tables<'_>, depth: u16) -> Vec<MetaNode> {
    let mut out = Vec::new();
    let mut node = |more: u16, label: &str, detail: String| {
        out.push(MetaNode {
            depth: depth + more,
            label: label.to_owned(),
            detail: Some(detail).filter(|d| !d.is_empty()),
            document: None,
            warning: None,
        });
    };
    if !font.axes.is_empty() {
        node(0, "Axes", String::new());
        for axis in &font.axes {
            let text = format!("{} to {}, {} unless set", axis.min, axis.max, axis.default);
            node(1, &format!("{} ({})", axis.name, axis.tag), text);
        }
    }
    if !font.instances.is_empty() {
        node(0, "Named styles", grouped(font.instances.len() as u64));
        for instance in &font.instances {
            let values: Vec<String> = (font.axes.iter().zip(&instance.values))
                .map(|(axis, value)| format!("{} {value}", axis.tag))
                .collect();
            node(1, &instance.name, values.join(", "));
        }
    }
    if !font.coverage.is_empty() {
        node(0, "Characters by script", String::new());
        for (name, have, of) in by_script(&font.coverage) {
            let text = format!("{} of {}", grouped(have.into()), grouped(of.into()));
            node(1, name, text);
        }
        if about.selectors > 0 {
            node(1, "Variation selectors", about.selectors.to_string());
        }
    }
    if !font.features.is_empty() {
        node(0, "Features", grouped(font.features.len() as u64));
        for feature in &font.features {
            node(1, &feature.tag, feature.name.clone().unwrap_or_default());
        }
    }
    if !about.scripts.is_empty() {
        node(0, "Scripts with rules", about.scripts.join(", "));
    }
    node(0, "Measures", String::new());
    for (label, value) in &about.metrics {
        node(1, label, value.clone());
    }
    if !about.names.is_empty() {
        node(0, "Names", String::new());
        for (label, value) in &about.names {
            node(1, label, value.clone());
        }
    }
    node(0, "Tables", String::new());
    for (tag, len) in tables.iter().take(MAX_LISTED) {
        node(1, &sfnt::tag_text(tag), size(len as u64));
    }
    out
}

impl ArtifactProvider for FontProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn label(&self) -> &str {
        "Fonts"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        let named = probe.extension().is_some_and(|e| {
            matches!(e.as_str(), "ttf" | "otf" | "ttc" | "otc" | "woff" | "woff2")
        });
        named && Container::of(probe.head).is_some()
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        let file_size = ("File size".to_owned(), size(input.bytes.len() as u64));
        if Container::of(&input.bytes) == Some(Container::Woff2) {
            return Ok(Inspection {
                kind: "WOFF2 font".into(),
                summary: vec![file_size],
                warnings: vec![WOFF2.into()],
                ..Inspection::default()
            });
        }
        let (container, bytes) = plain(input, budget)?;
        let (starts, count) = match container {
            Container::Collection => sfnt::collection(&bytes).ok_or_else(none)?,
            _ => (vec![0], 1),
        };
        let mut out = Inspection::default();
        for (index, start) in starts.iter().enumerate() {
            let Some(tables) = Tables::read(&bytes, *start) else {
                let text = format!(
                    "Font {} of the collection lies outside the file.",
                    index + 1
                );
                out.warnings.push(text);
                continue;
            };
            let (font, about) = face::read(&tables, index as u32, budget)?;
            out.warnings.extend(about.warnings.iter().cloned());
            let depth = u16::from(container == Container::Collection);
            if out.fonts.is_empty() {
                out.kind = match (container, &tables.flavour) {
                    (Container::Woff, _) => "WOFF font",
                    (Container::Collection, _) => "Font collection",
                    (_, b"OTTO") => "OpenType font",
                    _ => "TrueType font",
                }
                .into();
                out.summary = summary(&font, &about);
            }
            if depth == 1 {
                out.nodes.push(MetaNode {
                    depth: 0,
                    label: format!("{} {}", font.family, font.style).trim().to_owned(),
                    detail: None,
                    document: None,
                    warning: None,
                });
            }
            out.nodes.extend(nodes(&font, &about, &tables, depth));
            out.fonts.push(font);
        }
        if out.fonts.is_empty() {
            return Err(ArtifactError::Malformed(
                "it has no font that can be read".into(),
            ));
        }
        if container == Container::Collection {
            out.summary.insert(0, ("Fonts".into(), count.to_string()));
            out.truncated |= count > starts.len();
        }
        out.summary.push(file_size);
        Ok(out)
    }

    fn document(
        &self,
        _: &ArtifactInput,
        key: &str,
        _: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        Err(ArtifactError::NotFound(format!("no document {key}")))
    }

    fn font_file(
        &self,
        input: &ArtifactInput,
        index: u32,
        budget: &Budget,
    ) -> Result<Arc<[u8]>, ArtifactError> {
        let (container, bytes) = plain(input, budget)?;
        if container == Container::Collection {
            let (starts, _) = sfnt::collection(&bytes).ok_or_else(none)?;
            let tables = starts
                .get(index as usize)
                .and_then(|start| Tables::read(&bytes, *start))
                .ok_or_else(none)?;
            return Ok(sfnt::alone(&tables, budget.limits.max_input_bytes)?.into());
        }
        Ok(match bytes {
            Cow::Borrowed(_) => Arc::clone(&input.bytes),
            Cow::Owned(bytes) => bytes.into(),
        })
    }
}
