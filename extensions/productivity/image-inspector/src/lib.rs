//! Image Inspector (P4E-037): what an image file says of itself (size,
//! colours, transparency, frames, colour profile, camera metadata), and its
//! pixels where this build draws the format.
//!
//! [`ImageProvider`] is an artifact provider like those for archives and
//! assemblies: the host reads the file within its limits and hands over the
//! bytes. Every byte is untrusted. Headers are read with bounds, lists and
//! texts are cut, expanded data has a ceiling, and pixels go row by row
//! into a drawing whose size the caller sets, so a small file that claims a
//! huge picture costs time up to the deadline and no memory.
//!
//! What can name a place or a person (the position, the owner, serial
//! numbers, a whole XMP packet) is never in the summary or the list. It is
//! said that it is there, and it is read when its document is opened.

#![forbid(unsafe_code)]

mod bmp;
mod canvas;
mod exif;
mod gif;
mod jpeg;
mod png;
mod read;
mod webp;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, DocumentEntry, Inspection, MetaNode,
    Picture, PictureEntry, PictureRequest, Probe, Provenance, VirtualDocument,
};

/// The document with what can name a place or a person.
pub const PRIVATE: &str = "private";
/// The size of a file as the summary writes it.
pub fn file_size(bytes: u64) -> String {
    read::size(bytes)
}

/// The XMP packet as it is stored.
pub const XMP: &str = "xmp";
/// The local id of the provider.
pub const PROVIDER: &str = "images";

/// Most texts of one file that are listed.
const MAX_TEXTS: usize = 64;
/// Longest text that is shown of one value.
const MAX_TEXT: usize = 300;
/// Most that one compressed text, profile or packet may expand to.
const MAX_EXPANDED: usize = 1024 * 1024;
/// Largest picture that is drawn, in pixels of the file.
pub const MAX_PIXELS: u64 = 100_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    Ico,
    Cur,
}

impl Format {
    fn of(name: &str, head: &[u8]) -> Option<Self> {
        let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        let named = |of: &str| extension.as_deref() == Some(of);
        if head.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
            Some(Self::WebP)
        } else if head.starts_with(b"BM") && (named("bmp") || named("dib")) {
            Some(Self::Bmp)
        } else if head.starts_with(&[0, 0, 1, 0]) && named("ico") {
            Some(Self::Ico)
        } else if head.starts_with(&[0, 0, 2, 0]) && named("cur") {
            Some(Self::Cur)
        } else {
            None
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Self::Png => "PNG image",
            Self::Jpeg => "JPEG image",
            Self::Gif => "GIF image",
            Self::WebP => "WebP image",
            Self::Bmp => "BMP image",
            Self::Ico => "Windows icon",
            Self::Cur => "Windows cursor",
        }
    }
}

/// What a format's reader found.
#[derive(Debug, Default)]
struct Found {
    /// What the file is made for, and its main facts, in order.
    summary: Vec<(String, String)>,
    pictures: Vec<PictureEntry>,
    /// Texts in the file: name and value.
    texts: Vec<(String, String)>,
    warnings: Vec<String>,
    /// The colour profile.
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
    xmp: Option<Vec<u8>>,
    truncated: bool,
}

impl Found {
    fn fact(&mut self, name: &str, value: impl Into<String>) {
        self.summary.push((name.to_owned(), value.into()));
    }

    fn size(&mut self, width: u32, height: u32) {
        self.fact("Size", format!("{width} × {height} pixels"));
    }

    fn picture(&mut self, width: u32, height: u32, undrawn: Option<String>) {
        self.pictures.push(PictureEntry {
            title: "Picture".into(),
            width,
            height,
            undrawn: undrawn.or_else(|| too_large(width, height)),
        });
    }

    fn text(&mut self, name: &[u8], value: &[u8]) {
        if self.texts.len() < MAX_TEXTS {
            self.texts.push((read::plain(name), read::plain(value)));
        } else {
            self.truncated = true;
        }
    }

    fn animation(&mut self, frames: u64, milliseconds: u64, loops: Option<u64>) {
        let mut text = format!("{frames} frames");
        if milliseconds > 0 {
            text.push_str(&format!(", {:.2} s", milliseconds as f64 / 1000.0));
        }
        text.push_str(&match loops {
            Some(0) => ", repeats without end".to_owned(),
            Some(1) | None => ", plays once".to_owned(),
            Some(n) => format!(", plays {n} times"),
        });
        self.fact("Animation", text);
    }
}

fn too_large(width: u32, height: u32) -> Option<String> {
    (u64::from(width) * u64::from(height) > MAX_PIXELS).then(|| {
        format!(
            "Pictures of more than {} million pixels are not drawn.",
            MAX_PIXELS / 1_000_000
        )
    })
}

fn undrawn(format: &str) -> Option<String> {
    Some(format!("This build does not draw {format} pictures."))
}

/// Reads PNG, JPEG, GIF, WebP, BMP, ICO and CUR files; draws PNG, BMP, ICO
/// and CUR.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageProvider;

impl ImageProvider {
    fn format(input: &ArtifactInput) -> Result<Format, ArtifactError> {
        let head = &input.bytes[..input.bytes.len().min(Probe::HEAD)];
        Format::of(&input.name, head)
            .ok_or_else(|| ArtifactError::Unsupported("this is no image that it reads".into()))
    }

    fn found(input: &ArtifactInput, budget: &Budget) -> Result<(Format, Found), ArtifactError> {
        let format = Self::format(input)?;
        let bytes = &input.bytes[..];
        let found = match format {
            Format::Png => png::facts(bytes, budget),
            Format::Jpeg => jpeg::facts(bytes, budget),
            Format::Gif => gif::facts(bytes, budget),
            Format::WebP => webp::facts(bytes, budget),
            Format::Bmp => bmp::facts(bytes),
            Format::Ico | Format::Cur => bmp::icon_facts(bytes, budget),
        }?;
        Ok((format, found))
    }
}

impl ArtifactProvider for ImageProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn label(&self) -> &str {
        "Images"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        Format::of(probe.name, probe.head).is_some()
    }

    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError> {
        let (format, mut found) = Self::found(input, budget)?;
        found.fact("File size", read::size(input.bytes.len() as u64));
        let mut nodes = Vec::new();
        let mut documents = Vec::new();
        let node = |depth, label: &str, detail: String, document: Option<&str>| MetaNode {
            depth,
            label: label.to_owned(),
            detail: Some(detail).filter(|d| !d.is_empty()),
            document: document.map(str::to_owned),
            warning: None,
        };
        if let Some(icc) = &found.icc {
            nodes.push(node(0, "Colour profile", read::profile(icc), None));
        }
        let mut private = 0;
        if let Some(bytes) = &found.exif {
            match exif::read(bytes) {
                Ok(data) => {
                    nodes.push(node(0, "Camera metadata (EXIF)", String::new(), None));
                    for (name, value) in &data.values {
                        nodes.push(node(1, name, value.clone(), None));
                    }
                    if data.others > 0 {
                        let text = format!("{}, not listed here", data.others);
                        nodes.push(node(1, "Other values", text, None));
                    }
                    private = data.private.len();
                }
                Err(why) => found.warnings.push(format!("The EXIF data: {why}")),
            }
        }
        if private > 0 {
            let values = if private == 1 { "value" } else { "values" };
            nodes.push(node(
                0,
                "Place and person",
                format!("{private} {values}, open to see"),
                Some(PRIVATE),
            ));
            documents.push(entry(PRIVATE, "Place and person", Provenance::Metadata));
        }
        if let Some(xmp) = &found.xmp {
            let text = format!("{}, open to see", read::size(xmp.len() as u64));
            nodes.push(node(0, "XMP metadata", text, Some(XMP)));
            documents.push(entry(XMP, "XMP metadata", Provenance::Original));
        }
        if !found.texts.is_empty() {
            nodes.push(node(0, "Texts", String::new(), None));
            for (name, value) in &found.texts {
                nodes.push(node(1, name, value.clone(), None));
            }
        }
        Ok(Inspection {
            kind: format.kind().into(),
            summary: found.summary,
            nodes,
            documents,
            warnings: found.warnings,
            truncated: found.truncated,
            pictures: found.pictures,
            ..Inspection::default()
        })
    }

    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        let (_, found) = Self::found(input, budget)?;
        let none = || ArtifactError::NotFound(format!("no document {key}"));
        let (title, language, text, provenance) = match key {
            PRIVATE => {
                let bytes = found.exif.ok_or_else(none)?;
                let data = exif::read(&bytes).map_err(ArtifactError::Malformed)?;
                let lines = data.private.iter().map(|(n, v)| format!("{n}: {v}\n"));
                (
                    "Place and person",
                    None,
                    lines.collect::<String>(),
                    Provenance::Metadata,
                )
            }
            XMP => (
                "XMP metadata",
                Some("xml".to_owned()),
                String::from_utf8_lossy(&found.xmp.ok_or_else(none)?).into_owned(),
                Provenance::Original,
            ),
            _ => return Err(none()),
        };
        Ok(VirtualDocument {
            key: key.to_owned(),
            title: title.into(),
            language,
            text,
            provenance,
            mappings: Vec::new(),
            unmapped: None,
            truncated: false,
            addresses: Vec::new(),
        })
    }

    fn picture(
        &self,
        input: &ArtifactInput,
        request: &PictureRequest,
        budget: &Budget,
    ) -> Result<Picture, ArtifactError> {
        let format = Self::format(input)?;
        let bytes = &input.bytes[..];
        match format {
            Format::Png if request.index == 0 => png::draw(bytes, request, budget),
            Format::Bmp if request.index == 0 => bmp::draw(bytes, request, budget),
            Format::Ico | Format::Cur => bmp::draw_icon(bytes, request, budget),
            _ => Err(ArtifactError::Unsupported(format!(
                "this build does not draw this {}",
                format.kind()
            ))),
        }
    }
}

fn entry(key: &str, title: &str, provenance: Provenance) -> DocumentEntry {
    DocumentEntry {
        key: key.into(),
        title: title.into(),
        provenance,
        tool: None,
    }
}
