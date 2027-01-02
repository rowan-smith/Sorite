//! Inspected artifacts as read-only editor tabs (Phase 3 021 to 025,
//! adopted natively after checkpoint B): what one artifact's tab shows and
//! where its lines lead. The core inspects, makes the documents, maps
//! lines and compares; this module only keeps what the person picked
//! (the open document, the filter, a comparison) and turns the core's
//! answers into rows and labels. No toolkit types.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::Ide;
use ide_core::artifacts::{
    ArtifactEntry, ArtifactId, ArtifactTarget, ArtifactView, BuildProfile, Comparison,
    DocumentView, Inspection, ListingKindInfo, ListingRequest, MetaNode, VirtualDocument,
};
use ide_editor_view::{LineDeco, LineMarks, Mark, MarkShape, Rgba, Source};

/// At most this many tree rows and symbols are listed; the filter finds
/// the rest.
pub const MAX_ROWS: usize = 2_000;

/// What one artifact tab keeps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// The virtual document shown, by key.
    pub document: Option<String>,
    /// A document to show once the file is inspected, instead of the first.
    pub wanted: Option<String>,
    /// Filters the tree and the symbols (case-insensitive substring).
    pub filter: String,
    /// A line to bring into view once the document is ready (1-based).
    pub reveal: Option<u32>,
    /// The last thing that could not be followed, shown above the text.
    pub notice: Option<String>,
    /// A comparison with another artifact: its name and the result.
    pub comparison: Option<(String, Result<Comparison, String>)>,
    /// How its picture is shown, for an image.
    pub look: super::images::Look,
    /// How its font is shown, for a font file.
    pub font: super::fonts::Look,
}

/// Where following a line leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// Another document of the same artifact, now shown.
    Shown,
    /// A source file in the workspace (1-based line).
    Source(PathBuf, u32),
    /// Nowhere, and why (also kept as the page's notice).
    Unmapped(String),
}

/// The pages of the artifacts open in tabs.
#[derive(Debug, Default)]
pub struct Pages {
    pages: HashMap<ArtifactId, Page>,
}

impl Pages {
    pub fn page(&mut self, id: ArtifactId) -> &mut Page {
        self.pages.entry(id).or_default()
    }

    pub fn get(&self, id: ArtifactId) -> Option<&Page> {
        self.pages.get(&id)
    }

    /// The tab closed: forget what it kept.
    pub fn forget(&mut self, id: ArtifactId) {
        self.pages.remove(&id);
    }

    /// Show the first document once the inspection is ready, asking the
    /// core to make it. Called each frame; does nothing once a document
    /// is chosen.
    pub fn settle(&mut self, ide: &mut Ide, id: ArtifactId) {
        let first = match ide.artifact(id).and_then(ArtifactEntry::inspection) {
            // An image shows its picture; its documents wait for a click.
            Some(inspection) if !inspection.pictures.is_empty() => return,
            // So does a font.
            Some(inspection) if !inspection.fonts.is_empty() => return,
            Some(inspection) => first_document(inspection),
            None => return,
        };
        let page = self.page(id);
        if let Some(key) = page.wanted.take() {
            open_document(ide, page, id, &key);
            return;
        }
        if page.document.is_some() {
            return;
        }
        if let Some(key) = first {
            open_document(ide, page, id, &key);
        }
    }
}

/// Inspect `path` and return its artifact, for a tab.
pub fn inspect(ide: &mut Ide, path: &Path) -> Result<ArtifactId, String> {
    ide.inspect_artifact(path)
}

/// Make listing `kind` of `source` (`profile` only when the kind has
/// profiles), for a tab.
pub fn listing(
    ide: &mut Ide,
    source: &Path,
    kind: &ListingKindInfo,
    profile: BuildProfile,
) -> Result<ArtifactId, String> {
    ide.generate_listing(source, ListingRequest::new(kind.id.clone(), profile))
}

/// The listings `source` can have, each with the profiles to offer:
/// `(label, kind, profile)`.
pub fn listing_choices(ide: &Ide, source: &Path) -> Vec<(String, ListingKindInfo, BuildProfile)> {
    let mut out = Vec::new();
    for kind in ide.listing_kinds(source) {
        if kind.profiles {
            for (profile, name) in [
                (BuildProfile::Debug, "debug"),
                (BuildProfile::Release, "release"),
            ] {
                out.push((format!("{} ({name})", kind.label), kind.clone(), profile));
            }
        } else {
            out.push((kind.label.clone(), kind, BuildProfile::Debug));
        }
    }
    out
}

/// The first document an inspection offers: the first tree node that
/// opens one, else the first listed.
pub fn first_document(inspection: &Inspection) -> Option<String> {
    inspection
        .nodes
        .iter()
        .find_map(|n| n.document.clone())
        .or_else(|| inspection.documents.first().map(|d| d.key.clone()))
}

/// Show document `key` of `id` in `page`, asking the core to make it when
/// it has not yet (or failed before).
pub fn open_document(ide: &mut Ide, page: &mut Page, id: ArtifactId, key: &str) {
    page.document = Some(key.to_owned());
    page.notice = None;
    let needed = match ide.artifact(id).and_then(|e| e.document(key)) {
        None | Some(DocumentView::Failed(_)) => true,
        Some(DocumentView::Loading | DocumentView::Ready(_)) => false,
    };
    if needed && let Err(why) = ide.open_artifact_document(id, key) {
        page.notice = Some(why);
    }
}

/// Follow line `line` (1-based) of the page's document.
pub fn follow(ide: &mut Ide, page: &mut Page, id: ArtifactId, line: u32) -> Follow {
    let Some(key) = page.document.clone() else {
        return Follow::Unmapped("No document is shown.".into());
    };
    let target = ide
        .artifact_target(id, &key, line)
        .unwrap_or_else(ArtifactTarget::Unmapped);
    follow_target(ide, page, id, target)
}

/// Follow symbol `index` of the inspection.
pub fn follow_symbol(ide: &mut Ide, page: &mut Page, id: ArtifactId, index: usize) -> Follow {
    let target = ide
        .artifact_symbol_target(id, index)
        .unwrap_or_else(ArtifactTarget::Unmapped);
    follow_target(ide, page, id, target)
}

fn follow_target(ide: &mut Ide, page: &mut Page, id: ArtifactId, target: ArtifactTarget) -> Follow {
    match target {
        ArtifactTarget::Document { key, line } => {
            open_document(ide, page, id, &key);
            page.reveal = Some(line.max(1));
            Follow::Shown
        }
        ArtifactTarget::Source { path, line } => Follow::Source(path, line),
        ArtifactTarget::Unmapped(why) => {
            page.notice = Some(why.clone());
            Follow::Unmapped(why)
        }
    }
}

/// Compare `id` with `other` (the older one) and keep the result.
pub fn compare(ide: &Ide, page: &mut Page, other: ArtifactId, id: ArtifactId) {
    let name = ide
        .artifact(other)
        .map_or_else(|| "another artifact".to_owned(), |e| e.name.clone());
    page.comparison = Some((name, ide.compare_artifacts(other, id)));
    page.look.against = Some(other);
    page.look.differences = false;
    page.font.against = Some(other);
}

/// The other inspected artifacts `id` can be compared with: `(id, name)`.
pub fn comparable(ide: &Ide, id: ArtifactId) -> Vec<(ArtifactId, String)> {
    ide.artifacts()
        .iter()
        .filter(|e| e.id != id && e.inspection().is_some() && e.listing.is_none())
        .map(|e| (e.id, e.name.clone()))
        .collect()
}

/// What the tab says about the inspection itself: `None` when it is
/// ready and current.
pub fn status(entry: &ArtifactEntry) -> Option<String> {
    let state = match &entry.view {
        ArtifactView::Queued => Some("Waiting to be inspected…".to_owned()),
        ArtifactView::Inspecting => Some("Inspecting…".to_owned()),
        ArtifactView::Ready(_) => None,
        ArtifactView::Failed(why) => Some(format!("Could not be inspected: {why}")),
        ArtifactView::Cancelled => Some("Inspection cancelled.".to_owned()),
    };
    match (state, entry.stale) {
        (Some(s), true) => Some(format!("{s} The file changed since.")),
        (None, true) => {
            Some("The file changed after it was inspected: this shows the earlier contents.".into())
        }
        (s, false) => s,
    }
}

/// The line under the tab's title: kind and provider.
pub fn subtitle(entry: &ArtifactEntry) -> String {
    let kind = entry
        .inspection()
        .map(|i| i.kind.clone())
        .unwrap_or_default();
    match (&entry.provider, kind.is_empty()) {
        (Some((_, label)), false) => format!("{kind} · read by {label}"),
        (Some((_, label)), true) => format!("read by {label}"),
        (None, false) => kind,
        (None, true) => String::new(),
    }
}

/// One row of the artifact's tree, after filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub index: usize,
    pub depth: u16,
    pub label: String,
    pub detail: Option<String>,
    pub document: Option<String>,
    pub warning: Option<String>,
}

/// The tree rows matching `filter` (with the rows above them, so a match
/// keeps its place), at most [`MAX_ROWS`]; and whether some were left out.
pub fn rows(inspection: &Inspection, filter: &str) -> (Vec<Row>, bool) {
    let needle = filter.trim().to_lowercase();
    let row = |i: usize, n: &MetaNode| Row {
        index: i,
        depth: n.depth,
        label: n.label.clone(),
        detail: n.detail.clone(),
        document: n.document.clone(),
        warning: n.warning.clone(),
    };
    let mut out = Vec::new();
    if needle.is_empty() {
        for (i, n) in inspection.nodes.iter().enumerate().take(MAX_ROWS) {
            out.push(row(i, n));
        }
        return (out, inspection.nodes.len() > MAX_ROWS);
    }
    // Pre-order: the rows above a match are the last row of each smaller
    // depth before it.
    let mut path: Vec<usize> = Vec::new();
    let mut shown: Vec<bool> = vec![false; inspection.nodes.len()];
    let mut more = false;
    for (i, n) in inspection.nodes.iter().enumerate() {
        path.truncate(usize::from(n.depth));
        if n.label.to_lowercase().contains(&needle) {
            for &p in path.iter().chain(std::iter::once(&i)) {
                if !shown[p] {
                    if out.len() == MAX_ROWS {
                        more = true;
                        break;
                    }
                    shown[p] = true;
                    out.push(row(p, &inspection.nodes[p]));
                }
            }
        }
        path.push(i);
    }
    (out, more)
}

/// The symbols matching `filter`, as `(index, name, kind)`, at most
/// [`MAX_ROWS`].
pub fn symbols(inspection: &Inspection, filter: &str) -> Vec<(usize, String, String)> {
    let needle = filter.trim().to_lowercase();
    inspection
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, s)| needle.is_empty() || s.name.to_lowercase().contains(&needle))
        .take(MAX_ROWS)
        .map(|(i, s)| (i, s.name.clone(), s.kind.clone()))
        .collect()
}

/// The page's document as the core holds it.
pub fn shown_document(entry: &ArtifactEntry, page: &Page) -> Option<DocumentView> {
    entry.document(page.document.as_deref()?).cloned()
}

/// What the header above a document says: its title, where its text
/// comes from, and notes (cut, unmapped).
pub fn document_notes(doc: &VirtualDocument) -> Vec<String> {
    let mut out = vec![format!("{} ({})", doc.title, doc.provenance.label())];
    if doc.truncated {
        out.push("The text was cut at the size limit.".into());
    }
    match (&doc.unmapped, doc.mappings.is_empty()) {
        (Some(why), true) => out.push(format!("Lines are not mapped: {why}")),
        (_, false) => out.push(
            "Marked lines lead elsewhere: double-click one, or put the caret on it and choose Follow Line."
                .into(),
        ),
        (None, true) => {}
    }
    out
}

/// A virtual document as the editor view draws it: read-only lines, with
/// a mark beside each line that leads somewhere.
#[derive(Debug)]
pub struct DocumentSource {
    doc: Arc<VirtualDocument>,
    starts: Vec<usize>,
    mark: Rgba,
}

impl DocumentSource {
    pub fn new(doc: Arc<VirtualDocument>, mark: Rgba) -> Self {
        let mut starts = vec![0];
        starts.extend(doc.text.match_indices('\n').map(|(i, _)| i + 1));
        if starts.len() > 1 && *starts.last().unwrap_or(&0) == doc.text.len() {
            starts.pop();
        }
        Self { doc, starts, mark }
    }

    pub fn document(&self) -> &VirtualDocument {
        &self.doc
    }

    /// One line, without its line break.
    pub fn line(&self, i: usize) -> &str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).map_or(self.doc.text.len(), |&e| e);
        self.doc.text[start..end].trim_end_matches(['\n', '\r'])
    }

    /// Whether line `i` (0-based) leads somewhere.
    pub fn mapped(&self, i: usize) -> bool {
        let line = u32::try_from(i + 1).unwrap_or(u32::MAX);
        self.doc
            .mappings
            .binary_search_by_key(&line, |m| m.line)
            .is_ok()
    }
}

impl Source for DocumentSource {
    fn revision(&self) -> u64 {
        // A document never changes: a new one is a new source.
        self.doc.text.len() as u64
    }

    fn len_lines(&self) -> usize {
        self.starts.len()
    }

    fn line_len(&self, line: usize) -> usize {
        self.line(line).len()
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        out.push_str(&self.line(line)[range]);
    }

    fn decorate(&self, _line: usize, _range: Range<usize>, _out: &mut LineDeco) {}

    fn marks(&self, line: usize, out: &mut LineMarks) {
        if self.mapped(line) {
            out.gutter.push(Mark {
                shape: MarkShape::Bar,
                color: self.mark,
                column: ide_editor_view::EDGE_COLUMN,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(depth: u16, label: &str) -> MetaNode {
        MetaNode {
            depth,
            label: label.into(),
            detail: None,
            document: None,
            warning: None,
        }
    }

    #[test]
    fn a_filter_keeps_the_rows_above_each_match() {
        let inspection = Inspection {
            nodes: vec![
                node(0, "com"),
                node(1, "shop"),
                node(2, "Cart.class"),
                node(2, "Item.class"),
                node(0, "META-INF"),
                node(1, "MANIFEST.MF"),
            ],
            ..Inspection::default()
        };
        let (all, more) = rows(&inspection, "");
        assert_eq!(all.len(), 6);
        assert!(!more);
        let (found, _) = rows(&inspection, "cart");
        let labels: Vec<&str> = found.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["com", "shop", "Cart.class"]);
        let (found, _) = rows(&inspection, "class");
        let labels: Vec<&str> = found.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["com", "shop", "Cart.class", "Item.class"]);
    }

    #[test]
    fn a_document_source_marks_mapped_lines() {
        use ide_core::artifacts::{Mapping, MappingTarget, Provenance};
        let doc = VirtualDocument {
            key: "k".into(),
            title: "Cart".into(),
            language: None,
            text: "a\nb\nc\n".into(),
            provenance: Provenance::Disassembled,
            mappings: vec![Mapping {
                line: 2,
                target: MappingTarget::Source {
                    path: "Cart.java".into(),
                    line: 7,
                },
            }],
            unmapped: None,
            truncated: false,
            addresses: Vec::new(),
        };
        let src = DocumentSource::new(Arc::new(doc), [1, 2, 3, 255]);
        assert_eq!(src.len_lines(), 3);
        assert_eq!(src.line(1), "b");
        assert!(!src.mapped(0) && src.mapped(1) && !src.mapped(2));
        let mut marks = LineMarks::default();
        src.marks(1, &mut marks);
        assert_eq!(marks.gutter.len(), 1);
        assert!(document_notes(src.document())[0].contains("disassembled"));
    }
}
