//! The data of the artifact provider contract: owned values in and out,
//! no handles, no absolute paths, nothing that runs.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::runtime::CancelToken;
use ide_contracts::{AccessClass, ContractVersion, Sensitivity};

/// The contract every artifact provider implements.
pub const CONTRACT_ID: &str = "sorite.artifact.provider";
/// Version of [`crate::ArtifactProvider`] this build implements.
/// 1.1 added pictures ([`Inspection::pictures`],
/// [`crate::ArtifactProvider::picture`]); a provider written for 1.0 has
/// none.
pub const CONTRACT_VERSION: ContractVersion = ContractVersion::new(1, 2);
/// The extension part of built-in provider ids (`sorite.artifacts/archive`).
pub const BUILT_IN_EXTENSION: &str = "sorite.artifacts";

/// Inspecting and opening read an artifact's structure and contents: a
/// content query. Neither writes, runs or loads anything.
pub const INSPECT_ACCESS: AccessClass = AccessClass::Query(Sensitivity::Content);

/// What a provider is given: the artifact's bytes, read by the host within
/// [`Limits::max_input_bytes`], and its file name (never a path).
#[derive(Debug, Clone)]
pub struct ArtifactInput {
    pub name: String,
    pub bytes: Arc<[u8]>,
    /// Files beside the artifact that the provider asked for
    /// ([`crate::ArtifactProvider::companions`]), by name, when they exist
    /// (for example a `.pdb` beside a `.dll`). Read by the host within the
    /// same limits.
    pub companions: Vec<(String, Arc<[u8]>)>,
}

impl ArtifactInput {
    pub fn new(name: impl Into<String>, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            name: name.into(),
            bytes: bytes.into(),
            companions: Vec::new(),
        }
    }

    pub fn companion(&self, name: &str) -> Option<&Arc<[u8]>> {
        self.companions
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, b)| b)
    }
}

/// The start of an artifact, for choosing a provider without reading all
/// of it.
#[derive(Debug, Clone, Copy)]
pub struct Probe<'a> {
    /// File name.
    pub name: &'a str,
    /// Up to the first 512 bytes.
    pub head: &'a [u8],
}

impl Probe<'_> {
    /// Bytes looked at by `sniff`.
    pub const HEAD: usize = 512;

    /// The lowercase file extension, if any.
    pub fn extension(&self) -> Option<String> {
        let (_, ext) = self.name.rsplit_once('.')?;
        Some(ext.to_ascii_lowercase())
    }
}

/// Every bound of one inspection. Inputs, archives, debug information and
/// tool output are untrusted: each limit is enforced, and reaching one
/// ends the work with [`ArtifactError::Limit`] or marks the result
/// truncated, never more work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of an artifact read from disk.
    pub max_input_bytes: u64,
    /// Entries of one archive (checked before its directory is read).
    pub max_entries: u64,
    /// Archives inside archives.
    pub max_nesting: u8,
    /// Expanded size of one entry over its compressed size.
    pub max_ratio: u64,
    /// Expanded size of one entry.
    pub max_entry_bytes: u64,
    /// Expanded bytes over a whole inspection.
    pub max_expanded_bytes: u64,
    /// Tree nodes, symbols and listed documents of one result.
    pub max_items: usize,
    /// Text of one virtual document.
    pub max_document_bytes: usize,
    /// Mappings of one virtual document.
    pub max_mappings: usize,
    /// Wall-clock time of one call.
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 64 * 1024 * 1024,
            max_entries: 20_000,
            max_nesting: 3,
            max_ratio: 200,
            max_entry_bytes: 16 * 1024 * 1024,
            max_expanded_bytes: 256 * 1024 * 1024,
            max_items: 20_000,
            max_document_bytes: 4 * 1024 * 1024,
            max_mappings: 200_000,
            time: Duration::from_secs(10),
        }
    }
}

/// Cancellation, deadline and limits of one call, checked by the provider
/// as it goes.
#[derive(Debug, Clone)]
pub struct Budget {
    pub limits: Limits,
    cancel: CancelToken,
    deadline: Instant,
}

impl Budget {
    pub fn new(limits: Limits, cancel: CancelToken, now: Instant) -> Self {
        Self {
            limits,
            cancel,
            deadline: now + limits.time,
        }
    }

    /// Stop if cancelled or out of time.
    pub fn check(&self) -> Result<(), ArtifactError> {
        if self.cancel.is_cancelled() {
            return Err(ArtifactError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(ArtifactError::TimedOut);
        }
        Ok(())
    }

    /// Time left before the deadline (zero once it has passed).
    pub fn remaining(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }
}

/// How the text of a virtual document came to be. Shown with it, so
/// decompiled or inferred text is never mistaken for the original source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// Stored in the artifact as it is (an archive member).
    Original,
    /// Read from metadata and laid out by Sorite.
    Metadata,
    /// Reconstructed source: may differ from what was compiled.
    Decompiled,
    /// Instructions listed from compiled code.
    Disassembled,
    /// Produced by a tool from the project (generated output).
    Generated,
}

impl Provenance {
    pub fn label(self) -> &'static str {
        match self {
            Provenance::Original => "stored in the artifact",
            Provenance::Metadata => "read from metadata",
            Provenance::Decompiled => "decompiled: not the original source",
            Provenance::Disassembled => "disassembled",
            Provenance::Generated => "generated",
        }
    }
}

/// One node of an artifact's metadata tree, in pre-order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaNode {
    /// Nesting below the top level (0).
    pub depth: u16,
    pub label: String,
    pub detail: Option<String>,
    /// Opens this virtual document.
    pub document: Option<String>,
    /// Something wrong with this node (for example an unsafe path), shown
    /// instead of opening it.
    pub warning: Option<String>,
}

/// A searchable name in an artifact (a type, a module, a function).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactSymbol {
    pub name: String,
    /// `class`, `module`, `assembly`, `function`, …
    pub kind: String,
    /// The virtual document that shows it, when there is one.
    pub document: Option<String>,
    /// Its line there (1-based).
    pub line: Option<u32>,
    /// Why there is no document, when there is none.
    pub unmapped: Option<String>,
}

/// A virtual document the artifact offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentEntry {
    pub key: String,
    pub title: String,
    pub provenance: Provenance,
    /// Made by an external tool rather than by the provider: the host
    /// finds, supervises and bounds it (never the provider).
    pub tool: Option<ToolRequest>,
}

/// An external tool run by the host on the artifact to make a document
/// (for example a decompiler). The host resolves `tool` through the shared
/// toolchain service, copies the artifact to a private temporary folder,
/// runs the tool there with a deadline and bounded output, and shows its
/// standard output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRequest {
    /// The tool id known to the toolchain probes (`ilspycmd`).
    pub tool: String,
    pub args: Vec<ToolArg>,
    /// Language of the output, for highlighting.
    pub language: Option<String>,
    /// Shown when the tool is not installed: what it is and how to get it.
    pub missing: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolArg {
    Text(String),
    /// The path of the temporary copy of the artifact.
    Input,
}

/// A source line and the virtual document line made from it, for going
/// from source to compiled code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAnchor {
    /// The source path as recorded at build time.
    pub path: String,
    pub line: u32,
    pub document: String,
    pub document_line: u32,
}

/// Addresses `start..end` of the image, shown by `document`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressRange {
    pub start: u64,
    pub end: u64,
    pub document: String,
}

/// What one inspection found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inspection {
    /// What the artifact is (`Java archive`, `NuGet package`, …).
    pub kind: String,
    /// Name and value pairs shown first.
    pub summary: Vec<(String, String)>,
    pub nodes: Vec<MetaNode>,
    pub symbols: Vec<ArtifactSymbol>,
    pub documents: Vec<DocumentEntry>,
    /// Problems found and skipped (for example an unsupported entry).
    pub warnings: Vec<String>,
    /// Source lines and where they appear (bounded like mappings).
    pub anchors: Vec<SourceAnchor>,
    /// Machine-code ranges and the document that shows them (native
    /// code; bounded like items).
    pub ranges: Vec<AddressRange>,
    /// A limit was reached: the lists are incomplete.
    pub truncated: bool,
    /// The pictures in it, for artifacts that are images (1.1).
    pub pictures: Vec<PictureEntry>,
    /// The fonts in it, for artifacts that are font files (1.2).
    pub fonts: Vec<FontEntry>,
}

/// Most fonts of one artifact (a collection has several).
pub const MAX_FONTS: usize = 64;
/// Most runs of characters, axes, named styles and features of one font.
pub const MAX_FONT_ITEMS: usize = 200_000;

/// A font that an artifact holds: what a frontend needs to show it. The
/// file itself comes from [`crate::ArtifactProvider::font_file`].
#[derive(Debug, Clone, PartialEq)]
pub struct FontEntry {
    /// Its place in the artifact, for [`crate::ArtifactProvider::font_file`].
    pub index: u32,
    pub family: String,
    pub style: String,
    /// 1 to 1000; 400 is regular.
    pub weight: u16,
    /// 1 to 9, from the narrowest to the widest; 5 is normal.
    pub width: u16,
    pub italic: bool,
    pub units_per_em: u16,
    /// Above and below the baseline, and between lines, in units.
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: i16,
    pub glyphs: u32,
    /// What can be set between two ends, in the file's order.
    pub axes: Vec<FontAxis>,
    pub instances: Vec<FontInstance>,
    pub features: Vec<FontFeature>,
    /// The characters it has: first and last of each run, in order and not
    /// touching.
    pub coverage: Arc<[(u32, u32)]>,
    /// Why it cannot be drawn, when it cannot.
    pub undrawn: Option<String>,
}

impl FontEntry {
    /// Whether the font has a glyph for `c`.
    pub fn has(&self, c: char) -> bool {
        let c = u32::from(c);
        let after = self.coverage.partition_point(|(first, _)| *first <= c);
        after > 0 && self.coverage[after - 1].1 >= c
    }

    fn check(&self) -> bool {
        let items = self.coverage.len() + self.axes.len() + self.instances.len();
        let ordered = |w: &[(u32, u32)]| w[0].1 < w[1].0;
        items + self.features.len() <= MAX_FONT_ITEMS
            && self.coverage.iter().all(|(a, b)| a <= b && *b <= 0x10_FFFF)
            && self.coverage.windows(2).all(ordered)
            && (self.axes.iter()).all(|a| a.min <= a.default && a.default <= a.max)
            && (self.instances.iter()).all(|i| i.values.len() == self.axes.len())
    }
}

/// An axis of a variable font (`wght`, `wdth`).
#[derive(Debug, Clone, PartialEq)]
pub struct FontAxis {
    pub tag: String,
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
    /// The font asks not to offer it to people.
    pub hidden: bool,
}

/// A named style of a variable font: one value for each axis.
#[derive(Debug, Clone, PartialEq)]
pub struct FontInstance {
    pub name: String,
    pub values: Vec<f32>,
}

/// An OpenType feature (`liga`), and what it is for when that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFeature {
    pub tag: String,
    pub name: Option<String>,
}

/// Most pictures of one artifact.
pub const MAX_PICTURES: usize = 256;

/// A picture that an artifact holds (an image file has one, an icon file
/// one for each size).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureEntry {
    pub title: String,
    /// Its own size in pixels.
    pub width: u32,
    pub height: u32,
    /// Why it cannot be drawn, when it cannot.
    pub undrawn: Option<String>,
}

/// Which picture to draw, and how large the drawing may be at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureRequest {
    /// Index in [`Inspection::pictures`].
    pub index: usize,
    /// Longest side of the drawing.
    pub max_side: u32,
    /// Most pixels of the drawing.
    pub max_pixels: u64,
}

impl PictureRequest {
    /// By which whole number a picture of this size is made smaller to fit.
    pub fn reduction(&self, width: u32, height: u32) -> u32 {
        let mut by = 1;
        while width.div_ceil(by) > self.max_side
            || height.div_ceil(by) > self.max_side
            || u64::from(width.div_ceil(by)) * u64::from(height.div_ceil(by)) > self.max_pixels
        {
            by += 1;
        }
        by
    }
}

/// A drawn picture: rows from the top, each pixel red, green, blue and
/// alpha (not multiplied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// One pixel here stands for this many in each direction (1: none was
    /// left out).
    pub reduced: u32,
    /// Pixels of the image that are fully transparent, and partly.
    pub transparent: u64,
    pub partly: u64,
    /// What to know of the drawing (for example that the file ends early).
    pub notes: Vec<String>,
}

impl Picture {
    /// Refuse a drawing that is not what was asked for.
    pub fn check(&self, request: &PictureRequest) -> Result<(), ArtifactError> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        if self.width == 0
            || self.height == 0
            || self.width > request.max_side
            || self.height > request.max_side
            || pixels > request.max_pixels
            || self.reduced == 0
            || self.rgba.len() as u64 != pixels * 4
        {
            return Err(ArtifactError::Provider(
                "the drawing has another size than allowed".into(),
            ));
        }
        Ok(())
    }

    /// The pixel at `x`, `y`.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba.get(at..at + 4)?.try_into().ok()
    }
}

/// What a comparison of two drawings leaves out. Nothing, unless a person
/// chose it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leeway {
    /// The largest difference of one channel that does not count.
    pub channel: u8,
    /// Areas that are not compared: left, top, and the first column and row
    /// after them, in pixels of the drawing.
    pub ignored: Vec<[u32; 4]>,
}

impl Leeway {
    fn ignores(&self, x: usize, y: usize) -> bool {
        let inside = |from: u32, at: usize, to: u32| from as usize <= at && at < to as usize;
        (self.ignored.iter())
            .any(|[left, top, right, below]| inside(*left, x, *right) && inside(*top, y, *below))
    }
}

/// How two drawings differ, pixel by pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureDifference {
    pub pixels: u64,
    pub different: u64,
    /// Pixels that differ and were left out by the [`Leeway`].
    pub left_out: u64,
    /// The largest difference of one channel, 1 to 255 (0: none).
    pub largest: u8,
    /// Where they differ: opaque where a pixel differs, clear elsewhere.
    pub mask: Arc<Picture>,
}

/// Compare two drawings of one size; `None` when the sizes differ. What a
/// fully transparent pixel would have as its colour does not count.
pub fn picture_difference(
    old: &Picture,
    new: &Picture,
    budget: &Budget,
) -> Result<Option<PictureDifference>, ArtifactError> {
    picture_difference_with(old, new, &Leeway::default(), budget)
}

/// [`picture_difference`] with what a person chose to leave out. The
/// largest difference is still that of every pixel outside the ignored
/// areas.
pub fn picture_difference_with(
    old: &Picture,
    new: &Picture,
    leeway: &Leeway,
    budget: &Budget,
) -> Result<Option<PictureDifference>, ArtifactError> {
    if (old.width, old.height, old.reduced) != (new.width, new.height, new.reduced) {
        return Ok(None);
    }
    let mut mask = vec![0; new.rgba.len()];
    let (mut different, mut largest, mut left_out) = (0, 0, 0);
    let row = new.width as usize * 4;
    let rows = old.rgba.chunks(row).zip(new.rgba.chunks(row));
    for (y, ((a, b), out)) in rows.zip(mask.chunks_mut(row)).enumerate() {
        budget.check()?;
        let pixels = a.chunks(4).zip(b.chunks(4)).zip(out.chunks_mut(4));
        for (x, ((a, b), out)) in pixels.enumerate() {
            if a == b || (a[3] == 0 && b[3] == 0) {
                continue;
            }
            if leeway.ignores(x, y) {
                left_out += 1;
                continue;
            }
            let most = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
            let most = most.unwrap_or_default();
            largest = largest.max(most);
            if most <= leeway.channel {
                left_out += 1;
                continue;
            }
            different += 1;
            out.copy_from_slice(&[255; 4]);
        }
    }
    let pixels = u64::from(new.width) * u64::from(new.height);
    Ok(Some(PictureDifference {
        pixels,
        different,
        left_out,
        largest,
        mask: Arc::new(Picture {
            width: new.width,
            height: new.height,
            rgba: mask,
            reduced: new.reduced,
            transparent: pixels - different,
            partly: 0,
            notes: Vec::new(),
        }),
    }))
}

/// Where a line of a virtual document came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingTarget {
    /// Another virtual document of the same artifact.
    Document { key: String, line: u32 },
    /// A source file, as the artifact records it (relative or as built;
    /// the host resolves it inside the workspace or reports it unmapped).
    Source { path: String, line: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    /// Line in this document (1-based).
    pub line: u32,
    pub target: MappingTarget,
}

/// A read-only document made from an artifact. There is no operation that
/// edits or saves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDocument {
    pub key: String,
    pub title: String,
    /// Language id for highlighting, when known.
    pub language: Option<String>,
    pub text: String,
    pub provenance: Provenance,
    /// Sorted by line.
    pub mappings: Vec<Mapping>,
    /// Why lines have no mapping, when none do.
    pub unmapped: Option<String>,
    /// The text was cut at [`Limits::max_document_bytes`].
    pub truncated: bool,
    /// Machine-code address of each instruction line, sorted by line
    /// (native disassembly; empty otherwise). The way from a debugger's
    /// instruction pointer to a line.
    pub addresses: Vec<(u32, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactError {
    /// No provider reads this artifact, or this provider cannot.
    Unsupported(String),
    /// The input is damaged or not what it claims.
    Malformed(String),
    /// A bound was reached.
    Limit(String),
    Cancelled,
    TimedOut,
    /// No such document or entry.
    NotFound(String),
    /// The provider failed (an error, a panic or a result out of bounds).
    Provider(String),
}

impl fmt::Display for ArtifactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArtifactError::Unsupported(why) => write!(f, "not supported: {why}"),
            ArtifactError::Malformed(why) => write!(f, "damaged or unreadable: {why}"),
            ArtifactError::Limit(why) => write!(f, "limit reached: {why}"),
            ArtifactError::Cancelled => f.write_str("cancelled"),
            ArtifactError::TimedOut => f.write_str("took too long"),
            ArtifactError::NotFound(what) => write!(f, "not found: {what}"),
            ArtifactError::Provider(why) => write!(f, "the inspector failed: {why}"),
        }
    }
}

impl std::error::Error for ArtifactError {}

impl Inspection {
    /// Refuse a result larger than the limits allow (a provider is checked,
    /// not trusted).
    pub fn check(&self, limits: &Limits) -> Result<(), ArtifactError> {
        if self.anchors.len() > limits.max_mappings {
            return Err(ArtifactError::Provider(format!(
                "the result has {} source anchors, more than allowed",
                self.anchors.len()
            )));
        }
        if self.ranges.len() > limits.max_items || self.ranges.iter().any(|r| r.start >= r.end) {
            return Err(ArtifactError::Provider(
                "the result's address ranges are too many or empty".into(),
            ));
        }
        if self.pictures.len() > MAX_PICTURES {
            return Err(ArtifactError::Provider(format!(
                "the result has {} pictures, more than allowed",
                self.pictures.len()
            )));
        }
        if self.fonts.len() > MAX_FONTS || !self.fonts.iter().all(FontEntry::check) {
            return Err(ArtifactError::Provider(
                "the result's fonts are too many or contradict themselves".into(),
            ));
        }
        let items = self.nodes.len() + self.symbols.len() + self.documents.len();
        if items > limits.max_items.saturating_mul(3) || self.summary.len() > limits.max_items {
            return Err(ArtifactError::Provider(format!(
                "the result has {items} items, more than allowed"
            )));
        }
        let text: usize = self
            .nodes
            .iter()
            .map(|n| n.label.len() + n.detail.as_ref().map_or(0, String::len))
            .chain(self.symbols.iter().map(|s| s.name.len()))
            .chain(self.summary.iter().map(|(k, v)| k.len() + v.len()))
            .sum();
        if text > limits.max_document_bytes.saturating_mul(4) {
            return Err(ArtifactError::Provider(
                "the result's text is larger than allowed".into(),
            ));
        }
        Ok(())
    }
}

impl VirtualDocument {
    /// Refuse a document larger than the limits allow, or with mappings out
    /// of order or past its end.
    pub fn check(&self, limits: &Limits) -> Result<(), ArtifactError> {
        if self.text.len() > limits.max_document_bytes {
            return Err(ArtifactError::Provider(format!(
                "the document has {} bytes, more than {}",
                self.text.len(),
                limits.max_document_bytes
            )));
        }
        if self.mappings.len() > limits.max_mappings {
            return Err(ArtifactError::Provider(
                "the document has more mappings than allowed".into(),
            ));
        }
        let lines = u32::try_from(self.text.lines().count().max(1)).unwrap_or(u32::MAX);
        if self.mappings.windows(2).any(|w| w[0].line > w[1].line)
            || self.mappings.iter().any(|m| m.line == 0 || m.line > lines)
        {
            return Err(ArtifactError::Provider(
                "the document's mappings are out of order or past its end".into(),
            ));
        }
        if self.addresses.len() > limits.max_mappings
            || self.addresses.windows(2).any(|w| w[0].0 >= w[1].0)
            || self.addresses.iter().any(|(l, _)| *l == 0 || *l > lines)
        {
            return Err(ArtifactError::Provider(
                "the document's addresses are too many, out of order or past its end".into(),
            ));
        }
        Ok(())
    }

    /// The mapping of `line`, if any.
    pub fn mapping(&self, line: u32) -> Option<&Mapping> {
        let i = self.mappings.partition_point(|m| m.line < line);
        self.mappings.get(i).filter(|m| m.line == line)
    }
}
