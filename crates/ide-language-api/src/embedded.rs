//! Embedded languages (ADR 0096, P4-023): a region of a host document
//! holding text in another language, the virtual text it stands for, and
//! the source map between the two.
//!
//! Positions are UTF-8 byte offsets into the host text and into the
//! virtual text. Conversions to characters, UTF-16 units or lines happen
//! only at provider boundaries, never here.
//!
//! A source map is **not** bijective: an escape maps several host bytes
//! to fewer virtual bytes, a hidden run (the `" + "` between concatenated
//! literals) has no virtual text, and a placeholder for host interpolation
//! is opaque. Mapping a position answers whether it is exact, snapped to
//! one side by its [`Affinity`], or unmappable.

use std::ops::Range;

use crate::LanguageId;

/// How a region was recognised, highest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegionSource {
    /// An explicit annotation in the host (`// language=sql`, a Markdown
    /// fence's info string).
    Annotation,
    /// The host's semantic provider says the literal flows into an API
    /// parameter of known kind.
    Semantic,
    /// A host extension's syntactic rule. Always labelled as syntactic
    /// wherever it is shown.
    Syntactic,
}

impl RegionSource {
    /// Lower is stronger.
    pub fn rank(self) -> u8 {
        match self {
            RegionSource::Annotation => 0,
            RegionSource::Semantic => 1,
            RegionSource::Syntactic => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RegionSource::Annotation => "annotation",
            RegionSource::Semantic => "semantic",
            RegionSource::Syntactic => "syntactic",
        }
    }
}

/// Where a region came from (ADR 0096 amendment 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub source: RegionSource,
    /// The contributor: a provider id, or `builtin:<name>` for a rule the
    /// core carries itself.
    pub contributor: String,
    /// The contributor's activation generation (0 for built-in rules).
    pub activation: u64,
    /// The host document revision the region was taken from.
    pub host_revision: u64,
}

/// The language a region holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub language: LanguageId,
    /// A dialect where the language has them (`postgresql`, `pcre`).
    pub dialect: Option<String>,
}

/// One piece of a source map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    /// The same bytes on both sides.
    Verbatim,
    /// An escape: the host spelling decodes to the virtual bytes.
    Escape,
    /// Host bytes with no virtual text (between concatenated literals).
    Hidden,
    /// A host interpolation hole and the opaque placeholder standing for
    /// it. Never a parameter of the target language (amendment 3).
    Placeholder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub kind: SegmentKind,
    pub host: Range<usize>,
    pub virt: Range<usize>,
}

/// Which side a position inside an escape or hidden run snaps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affinity {
    Start,
    End,
}

/// A mapped position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapped {
    /// The position corresponds exactly.
    Exact(usize),
    /// The position is inside an escape or a hidden run; this is the edge
    /// its affinity chose.
    Snapped(usize),
    /// Inside a placeholder, or outside the region.
    Unmappable,
}

impl Mapped {
    /// The exact position only.
    pub fn exact(self) -> Option<usize> {
        match self {
            Mapped::Exact(at) => Some(at),
            _ => None,
        }
    }

    /// An exact or snapped position.
    pub fn any(self) -> Option<usize> {
        match self {
            Mapped::Exact(at) | Mapped::Snapped(at) => Some(at),
            Mapped::Unmappable => None,
        }
    }
}

/// Why a source map is not well formed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MapError {
    #[error("segments are not contiguous at host {host} / virtual {virt}")]
    Gap { host: usize, virt: usize },
    #[error("a verbatim segment has different lengths on its two sides")]
    Verbatim,
    #[error("an empty segment")]
    Empty,
}

/// Piecewise spans between host and virtual text, contiguous on both
/// sides and in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMap {
    segments: Vec<Segment>,
}

impl SourceMap {
    /// Host bytes `host` that are the virtual text unchanged.
    pub fn identity(host: Range<usize>) -> Self {
        let mut map = SourceMapBuilder::new(host.start);
        map.push(SegmentKind::Verbatim, host.len(), host.len());
        map.finish()
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The host range the map covers.
    pub fn host(&self) -> Range<usize> {
        match (self.segments.first(), self.segments.last()) {
            (Some(a), Some(b)) => a.host.start..b.host.end,
            _ => 0..0,
        }
    }

    /// The length of the virtual text.
    pub fn virtual_len(&self) -> usize {
        self.segments.last().map_or(0, |s| s.virt.end)
    }

    /// Check that segments are contiguous, non-empty, and that verbatim
    /// ones have equal lengths.
    pub fn validate(&self) -> Result<(), MapError> {
        let mut host = self.host().start;
        let mut virt = 0;
        for s in &self.segments {
            if s.host.start != host || s.virt.start != virt {
                return Err(MapError::Gap { host, virt });
            }
            if s.host.is_empty() && s.virt.is_empty() {
                return Err(MapError::Empty);
            }
            if s.kind == SegmentKind::Verbatim && s.host.len() != s.virt.len() {
                return Err(MapError::Verbatim);
            }
            host = s.host.end;
            virt = s.virt.end;
        }
        Ok(())
    }

    /// A virtual offset in the host.
    pub fn to_host(&self, virt: usize, affinity: Affinity) -> Mapped {
        self.map(virt, affinity, |s| (s.virt.clone(), s.host.clone()))
    }

    /// A host offset in the virtual text.
    pub fn to_virtual(&self, host: usize, affinity: Affinity) -> Mapped {
        self.map(host, affinity, |s| (s.host.clone(), s.virt.clone()))
    }

    fn map(
        &self,
        at: usize,
        affinity: Affinity,
        sides: impl Fn(&Segment) -> (Range<usize>, Range<usize>),
    ) -> Mapped {
        // Segments are contiguous. At a boundary every touching segment
        // agrees, except around a run that is empty on the `from` side (a
        // hidden run seen from the virtual text), where the position is
        // before or after the run: the affinity chooses.
        let mut edge: Option<(usize, usize)> = None;
        for segment in &self.segments {
            let (from, to) = sides(segment);
            if at < from.start {
                break;
            }
            if at > from.end {
                continue;
            }
            if at == from.start || at == from.end {
                let here = if at == from.start { to.start } else { to.end };
                let (lo, hi) = edge.unwrap_or((here, here));
                edge = Some((lo.min(here), hi.max(here)));
                continue;
            }
            return match segment.kind {
                SegmentKind::Verbatim => Mapped::Exact(to.start + (at - from.start)),
                SegmentKind::Placeholder => Mapped::Unmappable,
                SegmentKind::Escape | SegmentKind::Hidden => Mapped::Snapped(match affinity {
                    Affinity::Start => to.start,
                    Affinity::End => to.end,
                }),
            };
        }
        match (edge, affinity) {
            (Some((lo, _)), Affinity::Start) => Mapped::Exact(lo),
            (Some((_, hi)), Affinity::End) => Mapped::Exact(hi),
            (None, _) => Mapped::Unmappable,
        }
    }

    /// A virtual range in the host, when both ends map exactly and no
    /// placeholder is cut. A range that covers a placeholder whole maps.
    /// Ends next to a hidden run stay on the range's side of it.
    pub fn range_to_host(&self, virt: Range<usize>) -> Option<Range<usize>> {
        // Inward at a hidden run, so an edit leaves it alone; an insertion
        // goes before it.
        let (first, last) = if virt.is_empty() {
            (Affinity::Start, Affinity::Start)
        } else {
            (Affinity::End, Affinity::Start)
        };
        let start = self.to_host(virt.start, first).exact()?;
        let end = self.to_host(virt.end, last).exact()?;
        (start <= end).then_some(start..end)
    }

    /// A virtual range in the host for display (highlighting, diagnostics):
    /// ends inside escapes snap outwards; `None` if an end is inside a
    /// placeholder or outside the region.
    pub fn range_to_host_display(&self, virt: Range<usize>) -> Option<Range<usize>> {
        let start = self.to_host(virt.start, Affinity::Start).any()?;
        let end = self.to_host(virt.end, Affinity::End).any()?;
        (start <= end).then_some(start..end)
    }

    /// Whether `virt` overlaps a placeholder's inside, or spans a hidden
    /// run (an edit there could not be written back). A range that only
    /// ends at a hidden run stays on its own side of it
    /// ([`Self::range_to_host`]), so it does not count.
    pub fn crosses_opaque(&self, virt: Range<usize>) -> bool {
        self.segments.iter().any(|s| match s.kind {
            SegmentKind::Placeholder => virt.start < s.virt.end && s.virt.start < virt.end,
            SegmentKind::Hidden => virt.start < s.virt.start && s.virt.start < virt.end,
            _ => false,
        })
    }
}

/// Builds a [`SourceMap`] left to right.
#[derive(Debug)]
pub struct SourceMapBuilder {
    host: usize,
    virt: usize,
    segments: Vec<Segment>,
}

impl SourceMapBuilder {
    /// A map whose host text starts at `host_start`.
    pub fn new(host_start: usize) -> Self {
        Self {
            host: host_start,
            virt: 0,
            segments: Vec::new(),
        }
    }

    /// The next `host_len` host bytes, standing for `virt_len` virtual
    /// bytes. Adjacent verbatim pieces merge; empty pieces are ignored.
    pub fn push(&mut self, kind: SegmentKind, host_len: usize, virt_len: usize) {
        if host_len == 0 && virt_len == 0 {
            return;
        }
        let host = self.host..self.host + host_len;
        let virt = self.virt..self.virt + virt_len;
        self.host = host.end;
        self.virt = virt.end;
        if kind == SegmentKind::Verbatim
            && let Some(last) = self.segments.last_mut()
            && last.kind == SegmentKind::Verbatim
        {
            last.host.end = host.end;
            last.virt.end = virt.end;
            return;
        }
        self.segments.push(Segment { kind, host, virt });
    }

    pub fn finish(self) -> SourceMap {
        SourceMap {
            segments: self.segments,
        }
    }
}

/// A region of a host document in another language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedRegion {
    /// The host bytes the region covers (the map's host range).
    pub host: Range<usize>,
    /// The whole literal or block holding it, delimiters included (equal
    /// to `host` when there are none, as for a Markdown fence's content).
    pub literal: Range<usize>,
    pub target: Target,
    /// The decoded text the target language's providers see.
    pub text: String,
    pub map: SourceMap,
    pub provenance: Provenance,
    /// 0 for a region of a real document, 1 inside a region's text, and
    /// so on up to [`EmbeddedLimits::max_depth`].
    pub depth: u8,
}

/// Bounds on regions (ADR 0096 decision 5 and amendment 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedLimits {
    /// Regions kept per host document (per visible range for
    /// highlighting).
    pub max_regions: usize,
    /// Largest region, in host bytes.
    pub max_region_bytes: usize,
    /// Decoded bytes kept per host document.
    pub max_decoded_bytes: usize,
    /// Deepest nesting; inner regions past it are ignored.
    pub max_depth: u8,
}

impl EmbeddedLimits {
    pub const DEFAULT: Self = Self {
        max_regions: 512,
        max_region_bytes: 64 * 1024,
        max_decoded_bytes: 4 * 1024 * 1024,
        max_depth: 2,
    };
}

/// What [`select`] left out, so the status can say so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Lost to an overlapping region of higher precedence.
    pub overlapping: usize,
    /// Over a size, count or nesting limit. Past the count limit, a
    /// finder may count annotations it did not decode, some of which
    /// would not have made a region.
    pub over_limit: usize,
}

/// Keep regions deterministically (amendment 6): bounded by `limits`;
/// where two overlap, the higher-precedence source wins, then the earlier
/// start, then the longer span. The result is in host order.
pub fn select(
    regions: Vec<EmbeddedRegion>,
    limits: &EmbeddedLimits,
) -> (Vec<EmbeddedRegion>, Dropped) {
    let mut dropped = Dropped::default();
    let mut candidates: Vec<EmbeddedRegion> = regions
        .into_iter()
        .filter(|r| {
            let ok = r.host.len() <= limits.max_region_bytes
                && r.depth <= limits.max_depth
                && r.map.host() == r.host
                && r.map.virtual_len() == r.text.len()
                && r.map.validate().is_ok();
            if !ok {
                dropped.over_limit += 1;
            }
            ok
        })
        .collect();
    candidates.sort_by(|a, b| {
        (
            a.provenance.source.rank(),
            a.host.start,
            std::cmp::Reverse(a.host.len()),
        )
            .cmp(&(
                b.provenance.source.rank(),
                b.host.start,
                std::cmp::Reverse(b.host.len()),
            ))
    });
    let mut kept: Vec<EmbeddedRegion> = Vec::new();
    let mut decoded = 0usize;
    for region in candidates {
        let overlaps = kept
            .iter()
            .any(|k| region.host.start < k.host.end && k.host.start < region.host.end);
        if overlaps {
            dropped.overlapping += 1;
        } else if kept.len() >= limits.max_regions
            || decoded + region.text.len() > limits.max_decoded_bytes
        {
            dropped.over_limit += 1;
        } else {
            decoded += region.text.len();
            kept.push(region);
        }
    }
    kept.sort_by_key(|r| r.host.start);
    (kept, dropped)
}

/// A literal decoded: its virtual text and the map from the literal's
/// content (between its delimiters) to that text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    pub map: SourceMap,
    /// The host spelling of each interpolation hole, in order.
    pub holes: Vec<String>,
}

/// The spelling of the placeholder for the `n`th hole (from 0) in the
/// target language: opaque, never a target-language parameter.
pub type PlaceholderSpelling<'a> = &'a dyn Fn(usize) -> String;

/// A host language's string literals (ADR 0096 decision 3): decoding
/// with a source map, and encoding text for an edit. Owned by the host
/// language's extension; pure, bounded by the literal's size, and reading
/// nothing outside `literal` (edits are checked by decoding the literal
/// on its own).
pub trait LiteralCodec: Send + Sync + std::fmt::Debug {
    /// The host grammar's node kinds of the string literals this codec
    /// reads (Tree-sitter names, such as `string_literal`).
    fn literal_kinds(&self) -> &'static [&'static str];

    /// Decode the literal at `host[literal]` (delimiters and prefixes
    /// included). The map's host side is in `host` offsets. `Err` for a
    /// literal kind this codec does not support, which is then not a
    /// region.
    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String>;

    /// The host spelling of `text` inserted into the content of the
    /// literal at `host[literal]`. `Err` when the literal's kind cannot
    /// hold it (a raw string that would be closed early).
    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String>;
}

/// The placeholder spelling used for host interpolation holes: an
/// identifier-like word that no target language reads as a parameter.
pub fn default_placeholder(n: usize) -> String {
    format!("__hole{n}__")
}

/// An explicit annotation (`language=sql`, optionally `dialect=postgresql`)
/// in a comment's text, comment markers included. `Some(None)` for
/// `language=none`, which turns detection off for the literal.
pub fn parse_annotation(comment: &str) -> Option<Option<Target>> {
    let mut body = comment.trim();
    for open in ["///", "//!", "//", "/**", "/*", "#", "--"] {
        if let Some(rest) = body.strip_prefix(open) {
            body = rest;
            break;
        }
    }
    let body = body.trim_end().trim_end_matches("*/").trim();
    let mut words = body.split_whitespace();
    let language = words.next()?.strip_prefix("language=")?;
    if language.is_empty()
        || language.len() > 64
        || !language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return None;
    }
    let mut dialect = None;
    for word in words {
        match word.strip_prefix("dialect=") {
            Some(d) if !d.is_empty() && d.len() <= 64 => dialect = Some(d.to_ascii_lowercase()),
            _ => return None,
        }
    }
    let language = language.to_ascii_lowercase();
    if language == "none" {
        return Some(None);
    }
    Some(Some(Target {
        language: LanguageId::new(&language),
        dialect,
    }))
}

/// A provider with the [`crate::provider::ProviderRole::Literals`] role
/// and nothing else, serving one codec.
#[derive(Debug)]
pub struct LiteralsProvider {
    id: crate::provider::ProviderId,
    codec: std::sync::Arc<dyn LiteralCodec>,
}

impl LiteralsProvider {
    /// `id` must be a valid provider id (bundled ids are).
    pub fn new(id: &str, codec: std::sync::Arc<dyn LiteralCodec>) -> Self {
        Self {
            id: crate::provider::ProviderId::parse(id).expect("bundled provider ids are valid"),
            codec,
        }
    }
}

impl crate::provider::LanguageProvider for LiteralsProvider {
    fn id(&self) -> &crate::provider::ProviderId {
        &self.id
    }

    fn roles(&self) -> &[crate::provider::ProviderRole] {
        &[crate::provider::ProviderRole::Literals]
    }

    fn literal_codec(&self) -> Option<std::sync::Arc<dyn LiteralCodec>> {
        Some(std::sync::Arc::clone(&self.codec))
    }
}

/// Why an edit to a region's text was not written back.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditRefusal {
    #[error("the file changed since the region was taken")]
    Stale,
    #[error("the edit touches an interpolation or the text between literals")]
    Opaque,
    #[error("the edit's range does not map into the literal exactly")]
    Unmapped,
    #[error("the literal cannot hold the new text: {0}")]
    Encode(String),
    #[error("the edited literal would not be valid: {0}")]
    Invalid(String),
}

/// The literal a region was decoded from, in the host as it is now.
#[derive(Clone, Copy)]
pub struct HostLiteral<'a> {
    /// The whole host text.
    pub text: &'a str,
    /// The host's current revision.
    pub revision: u64,
    /// The literal, delimiters included.
    pub literal: &'a Range<usize>,
    pub codec: &'a dyn LiteralCodec,
    pub placeholder: PlaceholderSpelling<'a>,
}

impl std::fmt::Debug for HostLiteral<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostLiteral")
            .field("revision", &self.revision)
            .field("literal", &self.literal)
            .field("codec", &self.codec)
            .finish_non_exhaustive()
    }
}

/// Map an edit of `region`'s virtual text back into the host (ADR 0096
/// decision 4, amendment 7): only at the revision the region was taken
/// from, never across a placeholder or hidden run, encoded by the host
/// codec, and validated by decoding the reconstructed literal again:
/// the same delimiters, the expected virtual text, every hole intact.
/// Returns the host range and replacement.
pub fn edit_to_host(
    host: &HostLiteral<'_>,
    region: &EmbeddedRegion,
    virt: Range<usize>,
    new_text: &str,
) -> Result<(Range<usize>, String), EditRefusal> {
    let mut mapped = edits_to_host(host, region, &[(virt, new_text.to_owned())])?;
    Ok(mapped.remove(0))
}

/// Several edits of one region's virtual text (non-overlapping, any
/// order), mapped and validated together as [`edit_to_host`] does for
/// one: the rebuilt literal must decode to the text with every edit
/// applied. Returns host edits in text order; all or nothing.
pub fn edits_to_host(
    host: &HostLiteral<'_>,
    region: &EmbeddedRegion,
    edits: &[(Range<usize>, String)],
) -> Result<Vec<(Range<usize>, String)>, EditRefusal> {
    let HostLiteral {
        text: host,
        revision: host_revision,
        literal,
        codec,
        placeholder,
    } = *host;
    let literal = literal.clone();
    if region.provenance.host_revision != host_revision {
        return Err(EditRefusal::Stale);
    }
    let mut edits: Vec<(Range<usize>, String)> = edits.to_vec();
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    if edits.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        return Err(EditRefusal::Unmapped);
    }
    let mut mapped = Vec::with_capacity(edits.len());
    for (virt, new_text) in &edits {
        if virt.start > virt.end
            || virt.end > region.text.len()
            || !region.text.is_char_boundary(virt.start)
            || !region.text.is_char_boundary(virt.end)
        {
            return Err(EditRefusal::Unmapped);
        }
        if region.map.crosses_opaque(virt.clone()) {
            return Err(EditRefusal::Opaque);
        }
        let range = region
            .map
            .range_to_host(virt.clone())
            .ok_or(EditRefusal::Unmapped)?;
        if range.start < literal.start || range.end > literal.end {
            return Err(EditRefusal::Unmapped);
        }
        let encoded = codec
            .encode(host, literal.clone(), new_text)
            .map_err(EditRefusal::Encode)?;
        mapped.push((range, encoded));
    }
    if mapped.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        return Err(EditRefusal::Unmapped);
    }
    // Codecs read only the literal itself, so the check decodes the
    // literal on its own: its cost follows the literal, not the file.
    let original = host
        .get(literal.clone())
        .ok_or_else(|| EditRefusal::Invalid("the literal is not in the text".into()))?;
    let before = codec
        .decode(original, 0..original.len(), placeholder)
        .map_err(EditRefusal::Invalid)?;
    if before.text != region.text {
        return Err(EditRefusal::Stale);
    }
    // The edited literal, decoded again.
    let mut rebuilt = String::with_capacity(original.len());
    let mut at = literal.start;
    for (range, encoded) in &mapped {
        rebuilt.push_str(&host[at..range.start]);
        rebuilt.push_str(encoded);
        at = range.end;
    }
    rebuilt.push_str(&host[at..literal.end]);
    if rebuilt.is_empty() {
        return Err(EditRefusal::Invalid("the literal would vanish".into()));
    }
    let after = codec
        .decode(&rebuilt, 0..rebuilt.len(), placeholder)
        .map_err(EditRefusal::Invalid)?;
    let mut expected = String::with_capacity(region.text.len());
    let mut at = 0;
    for (virt, new_text) in &edits {
        expected.push_str(&region.text[at..virt.start]);
        expected.push_str(new_text);
        at = virt.end;
    }
    expected.push_str(&region.text[at..]);
    if after.text != expected {
        return Err(EditRefusal::Invalid(
            "it would not decode to the edited text".into(),
        ));
    }
    if after.holes != before.holes {
        return Err(EditRefusal::Invalid("an interpolation would change".into()));
    }
    Ok(mapped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `"a\tb{x}c" + "d"` as a host literal at offset 10:
    /// `a` verbatim, `\t` escape, `b` verbatim, `{x}` placeholder `$1`,
    /// `c` verbatim, `" + "` hidden, `d` verbatim.
    fn sample() -> SourceMap {
        let mut b = SourceMapBuilder::new(10);
        b.push(SegmentKind::Verbatim, 1, 1); // a      host 10..11 virt 0..1
        b.push(SegmentKind::Escape, 2, 1); // \t       host 11..13 virt 1..2
        b.push(SegmentKind::Verbatim, 1, 1); // b      host 13..14 virt 2..3
        b.push(SegmentKind::Placeholder, 3, 2); // {x} host 14..17 virt 3..5
        b.push(SegmentKind::Verbatim, 1, 1); // c      host 17..18 virt 5..6
        b.push(SegmentKind::Hidden, 5, 0); // " + "    host 18..23 virt 6..6
        b.push(SegmentKind::Verbatim, 1, 1); // d      host 23..24 virt 6..7
        b.finish()
    }

    #[test]
    fn boundaries_round_trip_and_the_map_is_valid() {
        let map = sample();
        assert_eq!(map.validate(), Ok(()));
        assert_eq!(map.host(), 10..24);
        assert_eq!(map.virtual_len(), 7);
        for s in map.segments() {
            for (h, v) in [(s.host.start, s.virt.start), (s.host.end, s.virt.end)] {
                assert_eq!(
                    map.to_virtual(h, Affinity::Start),
                    Mapped::Exact(v),
                    "{s:?}"
                );
                // A virtual boundary shared by a hidden run maps to one of
                // its host edges, both exact.
                let back = map.to_host(v, Affinity::Start).exact().unwrap();
                assert_eq!(map.to_virtual(back, Affinity::Start), Mapped::Exact(v));
            }
        }
        // Inside verbatim text, every byte round-trips.
        assert_eq!(map.to_host(0, Affinity::Start), Mapped::Exact(10));
        assert_eq!(map.to_virtual(10, Affinity::End), Mapped::Exact(0));
    }

    #[test]
    fn escapes_snap_by_affinity_and_placeholders_are_unmappable() {
        let map = sample();
        // Host 12 is inside `\t`.
        assert_eq!(map.to_virtual(12, Affinity::Start), Mapped::Snapped(1));
        assert_eq!(map.to_virtual(12, Affinity::End), Mapped::Snapped(2));
        // Inside `{x}` on either side.
        assert_eq!(map.to_virtual(15, Affinity::Start), Mapped::Unmappable);
        assert_eq!(map.to_host(4, Affinity::End), Mapped::Unmappable);
        // Inside the hidden run.
        assert_eq!(map.to_virtual(20, Affinity::Start), Mapped::Snapped(6));
        // The virtual position at the hidden run is before or after it.
        assert_eq!(map.to_host(6, Affinity::Start), Mapped::Exact(18));
        assert_eq!(map.to_host(6, Affinity::End), Mapped::Exact(23));
        assert_eq!(map.range_to_host(5..6), Some(17..18));
        assert_eq!(map.range_to_host(6..7), Some(23..24));
        assert_eq!(map.range_to_host(6..6), Some(18..18));
        // Outside the region.
        assert_eq!(map.to_virtual(9, Affinity::Start), Mapped::Unmappable);
        assert_eq!(map.to_host(8, Affinity::Start), Mapped::Unmappable);
        // Ranges: a range over the whole placeholder maps; one into it not.
        assert_eq!(map.range_to_host(2..6), Some(13..18));
        assert_eq!(map.range_to_host(4..6), None);
        assert_eq!(map.range_to_host_display(1..2), Some(11..13));
        assert!(map.crosses_opaque(4..5));
        assert!(map.crosses_opaque(5..7), "an edit over the hidden run");
        assert!(!map.crosses_opaque(0..3));
        // Ranges that only end at the hidden run stay on their side.
        assert!(!map.crosses_opaque(5..6));
        assert!(!map.crosses_opaque(6..7));
        assert!(!map.crosses_opaque(6..6));
    }

    #[test]
    fn malformed_maps_are_reported() {
        let bad = SourceMap {
            segments: vec![
                Segment {
                    kind: SegmentKind::Verbatim,
                    host: 0..2,
                    virt: 0..2,
                },
                Segment {
                    kind: SegmentKind::Verbatim,
                    host: 3..4,
                    virt: 2..3,
                },
            ],
        };
        assert!(matches!(bad.validate(), Err(MapError::Gap { .. })));
        let bad = SourceMap {
            segments: vec![Segment {
                kind: SegmentKind::Verbatim,
                host: 0..2,
                virt: 0..3,
            }],
        };
        assert_eq!(bad.validate(), Err(MapError::Verbatim));
    }

    fn region(source: RegionSource, host: Range<usize>, depth: u8) -> EmbeddedRegion {
        EmbeddedRegion {
            host: host.clone(),
            literal: host.clone(),
            target: Target {
                language: LanguageId::new("sql"),
                dialect: None,
            },
            text: "x".repeat(host.len()),
            map: SourceMap::identity(host),
            provenance: Provenance {
                source,
                contributor: "test".into(),
                activation: 1,
                host_revision: 1,
            },
            depth,
        }
    }

    #[test]
    fn annotations_are_explicit_and_strict() {
        let sql = |d: Option<&str>| {
            Some(Some(Target {
                language: LanguageId::new("sql"),
                dialect: d.map(str::to_owned),
            }))
        };
        assert_eq!(parse_annotation("// language=sql"), sql(None));
        assert_eq!(
            parse_annotation("# language=SQL dialect=PostgreSQL"),
            sql(Some("postgresql"))
        );
        assert_eq!(parse_annotation("/* language=sql */"), sql(None));
        assert_eq!(parse_annotation("-- language=none"), Some(None));
        for no in [
            "// SELECT * FROM t",
            "// language=",
            "// language=sql please",
            "// the language=sql",
        ] {
            assert_eq!(parse_annotation(no), None, "{no}");
        }
    }

    #[test]
    fn overlaps_and_limits_are_resolved_deterministically() {
        let limits = EmbeddedLimits {
            max_regions: 3,
            max_region_bytes: 100,
            max_decoded_bytes: 1000,
            max_depth: 2,
        };
        let regions = vec![
            region(RegionSource::Syntactic, 0..10, 0),
            region(RegionSource::Annotation, 5..8, 0), // wins over 0..10
            region(RegionSource::Syntactic, 20..30, 0),
            region(RegionSource::Syntactic, 20..25, 0), // shorter, loses
            region(RegionSource::Semantic, 40..41, 0),
            region(RegionSource::Syntactic, 50..51, 0), // over the count
            region(RegionSource::Syntactic, 60..300, 0), // too large
            region(RegionSource::Syntactic, 70..71, 3), // too deep
        ];
        let forward = select(regions.clone(), &limits);
        let mut reversed = regions;
        reversed.reverse();
        let backward = select(reversed, &limits);
        assert_eq!(forward, backward, "input order does not matter");
        let (kept, dropped) = forward;
        let hosts: Vec<Range<usize>> = kept.iter().map(|r| r.host.clone()).collect();
        assert_eq!(hosts, [5..8, 20..30, 40..41]);
        assert_eq!(
            dropped,
            Dropped {
                overlapping: 2,
                over_limit: 3
            }
        );
    }
}
