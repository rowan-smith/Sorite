//! Markdown: headings and their anchors, links and images, fenced code,
//! front matter, lint rules and a safe preview.
//!
//! Front matter (YAML between `---` lines, TOML between `+++` lines) is
//! parsed with the structured parsers, with ranges moved to the Markdown
//! text, so schema validation, completion and hover work on it as on any
//! YAML or TOML file. Prose is never validated against a schema.
//!
//! The preview is HTML that Sorite writes itself from parser events: raw
//! HTML in the source is shown as text, links carry their target in a
//! data attribute (the page decides what a click does), and images are
//! placeholders, so a preview never runs script and never fetches
//! anything.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use pulldown_cmark::{
    CodeBlockKind, Event, HeadingLevel, MetadataBlockKind, Options, Parser, Tag, TagEnd,
};

use super::{Analysis, CharOffsets, Format, Limits, Problem, Severity, Symbol, analyze};

/// Most headings, links and fences kept (each).
pub const MAX_ITEMS: usize = 10_000;
/// Largest text rendered as a preview (bytes).
pub const MAX_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
/// Most local paths checked by one lint pass.
const MAX_PATH_CHECKS: usize = 1000;
/// Most other Markdown files read for anchor checks by one lint pass.
const MAX_ANCHOR_FILES: usize = 32;
/// Largest other Markdown file read for anchor checks (bytes).
const MAX_ANCHOR_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// The fragment that links to it (`#anchor`), GitHub style.
    pub anchor: String,
    /// Chars of the heading.
    pub range: Range<usize>,
    /// Zero-based line of the heading.
    pub line: usize,
    /// Chars of the section: the heading up to the next heading of the
    /// same or a higher level.
    pub section: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Link,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    pub dest: String,
    /// Chars of the whole link.
    pub range: Range<usize>,
    /// Chars of the destination text when it is written inline, else the
    /// whole link (reference links point at a definition).
    pub dest_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fence {
    /// First word of the info string.
    pub language: Option<String>,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontMatter {
    /// [`Format::Yaml`] or [`Format::Toml`].
    pub format: Format,
    /// Chars of the block, delimiters included.
    pub block: (usize, usize),
    /// Chars of the content between the delimiters.
    pub content: (usize, usize),
}

impl FrontMatter {
    pub fn content(&self) -> Range<usize> {
        self.content.0..self.content.1
    }

    pub fn block(&self) -> Range<usize> {
        self.block.0..self.block.1
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkdownDoc {
    pub headings: Vec<Heading>,
    pub links: Vec<Link>,
    pub fences: Vec<Fence>,
    pub front_matter: Option<FrontMatter>,
    /// Anchors that HTML in the text sets (`<a id="x">`, `<a name="x">`).
    pub anchors: Vec<String>,
    /// An item bound was reached.
    pub truncated: bool,
}

impl MarkdownDoc {
    /// Whether `anchor` names a heading, or a place that HTML in the text
    /// names (case-insensitive, like browsers resolving GitHub anchors).
    pub fn has_anchor(&self, anchor: &str) -> bool {
        let anchor = anchor.to_lowercase();
        self.headings.iter().any(|h| h.anchor == anchor)
            || self.anchors.iter().any(|a| a.to_lowercase() == anchor)
    }

    pub(crate) fn symbols(&self) -> Vec<Symbol> {
        let mut out = Vec::new();
        if let Some(front) = &self.front_matter {
            out.push(Symbol {
                name: "Front matter".into(),
                detail: Some(front.format.source().into()),
                kind: 19,
                range: front.block(),
                selection: front.block.0..front.block.0,
                depth: 0,
            });
        }
        let mut levels: Vec<u8> = Vec::new();
        for h in &self.headings {
            while levels.last().is_some_and(|&l| l >= h.level) {
                levels.pop();
            }
            out.push(Symbol {
                name: h.text.clone(),
                detail: Some(format!("h{}", h.level)),
                kind: 15,
                range: h.section.clone(),
                selection: h.range.clone(),
                depth: levels.len(),
            });
            levels.push(h.level);
        }
        out
    }

    pub(crate) fn folds(&self) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = self.headings.iter().map(|h| h.section.clone()).collect();
        out.extend(self.fences.iter().map(|f| f.range.clone()));
        out.extend(self.front_matter.iter().map(FrontMatter::block));
        out
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
}

/// The GitHub anchor of a heading text: lower case, punctuation removed,
/// spaces turned into hyphens.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// Analyse a Markdown text: the Markdown model plus the front matter's
/// structure (ranges in the Markdown text).
pub(crate) fn parse(text: &str, limits: Limits) -> Analysis {
    let offsets = CharOffsets::new(text);
    let mut doc = MarkdownDoc::default();
    let mut heading: Option<(u8, Range<usize>, String, Option<String>)> = None;
    let mut metadata: Option<(MetadataBlockKind, Range<usize>)> = None;
    let mut front_bytes: Option<(Format, Range<usize>, Range<usize>)> = None;
    let mut used: HashMap<String, usize> = HashMap::new();
    // Lines are counted forward as headings arrive in text order.
    let (mut line_byte, mut line) = (0usize, 0usize);
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                heading = Some((
                    heading_level(level),
                    range,
                    String::new(),
                    id.map(|i| i.to_string()),
                ));
            }
            Event::Text(t) | Event::Code(t) if heading.is_some() => {
                if let Some((_, _, text, _)) = &mut heading {
                    text.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, range, title, id)) = heading.take() else {
                    continue;
                };
                if doc.headings.len() >= MAX_ITEMS {
                    doc.truncated = true;
                    continue;
                }
                let anchor = match id {
                    Some(id) => id,
                    None => {
                        let base = slug(&title);
                        let n = used.entry(base.clone()).or_insert(0);
                        let anchor = if *n == 0 {
                            base.clone()
                        } else {
                            format!("{base}-{n}")
                        };
                        *n += 1;
                        anchor
                    }
                };
                line += text[line_byte..range.start.max(line_byte)]
                    .matches('\n')
                    .count();
                line_byte = line_byte.max(range.start);
                let range = offsets.range(trim_newline(&text[range.clone()], range));
                doc.headings.push(Heading {
                    line,
                    level,
                    text: title.trim().to_owned(),
                    anchor,
                    section: range.clone(),
                    range,
                });
            }
            Event::Start(Tag::Link { ref dest_url, .. })
            | Event::Start(Tag::Image { ref dest_url, .. }) => {
                if doc.links.len() >= MAX_ITEMS {
                    doc.truncated = true;
                    continue;
                }
                let kind = if matches!(event, Event::Start(Tag::Image { .. })) {
                    LinkKind::Image
                } else {
                    LinkKind::Link
                };
                let dest_bytes = inline_destination(text, &range, dest_url);
                doc.links.push(Link {
                    kind,
                    dest: dest_url.to_string(),
                    range: offsets.range(range.clone()),
                    dest_range: offsets.range(dest_bytes.unwrap_or(range)),
                });
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                if doc.fences.len() >= MAX_ITEMS {
                    doc.truncated = true;
                    continue;
                }
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(|w| w.trim_matches(|c| c == '{' || c == '}').to_owned())
                        .filter(|w| !w.is_empty()),
                    CodeBlockKind::Indented => None,
                };
                doc.fences.push(Fence {
                    language,
                    range: offsets.range(trim_newline(&text[range.clone()], range)),
                });
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                for name in html_anchors(&html) {
                    if doc.anchors.len() >= MAX_ITEMS {
                        doc.truncated = true;
                        break;
                    }
                    doc.anchors.push(name.to_owned());
                }
            }
            Event::Start(Tag::MetadataBlock(kind)) => metadata = Some((kind, range)),
            Event::Text(_) if metadata.is_some() => {
                if let Some((kind, block)) = &metadata {
                    let format = match kind {
                        MetadataBlockKind::YamlStyle => Format::Yaml,
                        MetadataBlockKind::PlusesStyle => Format::Toml,
                    };
                    front_bytes = Some((format, block.clone(), range));
                }
            }
            Event::End(TagEnd::MetadataBlock(_)) => {
                if let Some((kind, block)) = metadata.take()
                    && front_bytes.is_none()
                {
                    // An empty block: no content event.
                    let format = match kind {
                        MetadataBlockKind::YamlStyle => Format::Yaml,
                        MetadataBlockKind::PlusesStyle => Format::Toml,
                    };
                    let at = text[block.clone()]
                        .find('\n')
                        .map_or(block.end, |i| block.start + i + 1);
                    front_bytes = Some((format, block, at..at));
                }
            }
            _ => {}
        }
    }
    // Sections run to the next heading of the same or a higher level.
    let end = offsets.char(text.trim_end().len());
    for i in 0..doc.headings.len() {
        let level = doc.headings[i].level;
        let stop = doc.headings[i + 1..]
            .iter()
            .find(|h| h.level <= level)
            .map_or(end, |h| h.range.start);
        let start = doc.headings[i].range.start;
        doc.headings[i].section = start..stop.max(doc.headings[i].range.end);
        // A section ends before the blank lines that precede the next one.
        let section_text_end = trailing_trim(text, &offsets, start, doc.headings[i].section.end);
        doc.headings[i].section.end = section_text_end.max(doc.headings[i].range.end);
    }
    let mut analysis = match &front_bytes {
        Some((format, _, content)) => {
            let shifted = offsets.char(content.start);
            let mut sub = analyze(*format, &text[content.clone()], limits);
            shift(&mut sub, shifted);
            sub
        }
        None => Analysis::default(),
    };
    doc.front_matter = front_bytes.map(|(format, block, content)| {
        let block = offsets.range(trim_newline(&text[block.clone()], block));
        let content = offsets.range(content);
        FrontMatter {
            format,
            block: (block.start, block.end),
            content: (content.start, content.end),
        }
    });
    analysis.markdown = Some(Box::new(doc));
    analysis
}

/// The values of `id` and `name` in a piece of HTML.
fn html_anchors(html: &str) -> impl Iterator<Item = &str> {
    (html.split([' ', '\n', '\t']).skip(1)).filter_map(|part| {
        let value = part
            .strip_prefix("id=")
            .or_else(|| part.strip_prefix("name="))?;
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        value[1..].split(quote).next().filter(|v| !v.is_empty())
    })
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// `range` without a trailing line break (block ranges include it).
fn trim_newline(slice: impl AsRef<str>, range: Range<usize>) -> Range<usize> {
    let s = slice.as_ref();
    let trimmed = s.trim_end_matches(['\n', '\r']).len();
    range.start..range.start + trimmed.min(range.len())
}

/// The end of `start..end` (chars) without trailing whitespace.
fn trailing_trim(text: &str, offsets: &CharOffsets, start: usize, end: usize) -> usize {
    let start_b = offsets.byte(start);
    let end_b = offsets.byte(end);
    let trimmed = text[start_b..end_b].trim_end().len();
    offsets.char(start_b + trimmed)
}

/// Where an inline link's destination is written: after the last `](`.
fn inline_destination(text: &str, range: &Range<usize>, dest: &str) -> Option<Range<usize>> {
    if dest.is_empty() {
        return None;
    }
    let slice = text.get(range.clone())?;
    let open = slice.rfind("](")? + 2;
    let at = slice[open..].find(dest)? + open;
    Some(range.start + at..range.start + at + dest.len())
}

/// Move every range of a front-matter analysis by `by` chars.
fn shift(analysis: &mut Analysis, by: usize) {
    let move_range = |r: &mut Range<usize>| *r = r.start + by..r.end + by;
    for node in &mut analysis.nodes {
        move_range(&mut node.range);
        if let Some(key) = &mut node.key {
            move_range(&mut key.range);
        }
    }
    for problem in &mut analysis.problems {
        move_range(&mut problem.range);
    }
}

/// Where relative links resolve: the document's folder, inside its
/// workspace folder. Links that leave the workspace folder are not
/// checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkBase {
    pub dir: PathBuf,
    pub root: PathBuf,
}

impl LinkBase {
    /// The file a local destination names, if it stays inside the root.
    pub fn resolve(&self, path: &str) -> Option<PathBuf> {
        let joined = match path.strip_prefix('/') {
            Some(rest) => self.root.join(rest),
            None => self.dir.join(path),
        };
        let mut out = PathBuf::new();
        for part in joined.components() {
            match part {
                Component::ParentDir => {
                    if !out.pop() {
                        return None;
                    }
                }
                Component::CurDir => {}
                other => out.push(other),
            }
        }
        out.starts_with(&self.root).then_some(out)
    }
}

/// A destination split into its local path and fragment; `None` for
/// external destinations (with a scheme, or protocol-relative).
pub fn local_destination(dest: &str) -> Option<(String, Option<String>)> {
    let has_scheme = {
        let mut chars = dest.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && dest.split_once(':').is_some_and(|(scheme, _)| {
                scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                        && !scheme.contains(['/', '#', '?'])
                        // A Windows drive letter is a path, not a scheme.
                        && scheme.len() > 1
            })
    };
    if has_scheme || dest.starts_with("//") {
        return None;
    }
    let (path, fragment) = match dest.split_once('#') {
        Some((p, f)) => (p, Some(percent_decode(f))),
        None => (dest, None),
    };
    let path = path.split('?').next().unwrap_or("");
    Some((percent_decode(path), fragment))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(s.get(i + 1..i + 3).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Headings of another Markdown file, for anchor checks and completion.
/// Bounded by size; `None` when unreadable.
pub fn anchors_of_file(path: &Path) -> Option<Vec<Heading>> {
    read_file(path).map(|m| m.headings)
}

fn read_file(path: &Path) -> Option<MarkdownDoc> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_ANCHOR_FILE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let analysis = parse(&text, Limits::default());
    analysis.markdown.map(|m| *m)
}

fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx"))
}

/// What a check of links has seen of other files, for the next document.
#[derive(Debug)]
pub struct LinkChecks {
    /// Most local paths, and most Markdown files read for their anchors.
    /// Links beyond them are not judged.
    limits: (usize, usize),
    there: HashMap<PathBuf, bool>,
    files: HashMap<PathBuf, Option<MarkdownDoc>>,
    /// Links that were not judged because of the limits.
    pub skipped: usize,
}

impl LinkChecks {
    pub fn new(paths: usize, files: usize) -> Self {
        Self {
            limits: (paths, files),
            there: HashMap::new(),
            files: HashMap::new(),
            skipped: 0,
        }
    }

    /// `doc` is the file `path` as it is now, perhaps not saved.
    pub fn know(&mut self, path: PathBuf, doc: MarkdownDoc) {
        self.there.insert(path.clone(), true);
        self.files.insert(path, Some(doc));
    }

    fn exists(&mut self, path: &Path) -> Option<bool> {
        if let Some(there) = self.there.get(path) {
            return Some(*there);
        }
        if self.there.len() >= self.limits.0 {
            self.skipped += 1;
            return None;
        }
        let there = path.exists();
        self.there.insert(path.to_path_buf(), there);
        Some(there)
    }

    /// Whether the file has the anchor; `None` when that is not known.
    fn has_anchor(&mut self, path: &Path, anchor: &str) -> Option<bool> {
        if !self.files.contains_key(path) {
            if self.files.len() >= self.limits.1 {
                self.skipped += 1;
                return None;
            }
            self.files.insert(path.to_path_buf(), read_file(path));
        }
        let doc = self.files.get(path)?.as_ref()?;
        Some(doc.truncated || doc.has_anchor(anchor))
    }
}

/// Markdown lint rules: broken local links and images, missing anchors
/// (in this file and in linked Markdown files), empty links and heading
/// levels that skip. File checks need `base`; without it only rules
/// within the text run.
pub fn lint(doc: &MarkdownDoc, base: Option<&LinkBase>) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut previous: Option<u8> = None;
    for h in &doc.headings {
        if let Some(p) = previous
            && h.level > p + 1
        {
            out.push(Problem {
                range: h.range.clone(),
                severity: Severity::Info,
                message: format!("Heading level jumps from h{p} to h{}", h.level),
                code: "markdown-heading-increment",
            });
        }
        previous = Some(h.level);
    }
    let mut checks = LinkChecks::new(MAX_PATH_CHECKS, MAX_ANCHOR_FILES);
    let links = broken_links(doc, base, &mut checks);
    out.extend(links.into_iter().map(|(_, problem)| problem));
    out
}

/// The links of `doc` that lead nowhere, each with its number in
/// [`MarkdownDoc::links`].
pub fn broken_links(
    doc: &MarkdownDoc,
    base: Option<&LinkBase>,
    checks: &mut LinkChecks,
) -> Vec<(usize, Problem)> {
    let mut out = Vec::new();
    for (n, link) in doc.links.iter().enumerate() {
        let what = match link.kind {
            LinkKind::Link => "link",
            LinkKind::Image => "image",
        };
        let mut wrong = |range: &Range<usize>, message: String, code: &'static str| {
            let problem = Problem {
                range: range.clone(),
                severity: Severity::Warning,
                message,
                code,
            };
            out.push((n, problem));
        };
        if link.dest.trim().is_empty() {
            let message = format!("The {what} has no destination");
            wrong(&link.range, message, "markdown-empty-link");
            continue;
        }
        let Some((path, fragment)) = local_destination(&link.dest) else {
            continue;
        };
        let fragment = fragment.filter(|f| !f.is_empty());
        if path.is_empty() {
            if let Some(fragment) = fragment
                && !doc.has_anchor(&fragment)
            {
                let message = format!("No heading with the anchor `#{fragment}` in this file");
                wrong(&link.dest_range, message, "markdown-missing-anchor");
            }
            continue;
        }
        let Some(target) = base.and_then(|b| b.resolve(&path)) else {
            continue;
        };
        match checks.exists(&target) {
            None => continue,
            Some(false) => {
                let message = format!("No file or folder `{path}` (relative to this file)");
                wrong(&link.dest_range, message, "markdown-broken-link");
                continue;
            }
            Some(true) => {}
        }
        if let Some(fragment) = fragment
            && is_markdown_path(&target)
            && checks.has_anchor(&target, &fragment) == Some(false)
        {
            let message = format!("No heading with the anchor `#{fragment}` in `{path}`");
            wrong(&link.dest_range, message, "markdown-missing-anchor");
        }
    }
    out
}

/// A rendered preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Safe HTML: only elements and attributes Sorite writes. Block
    /// elements carry `data-src`, the char offset of their source, for
    /// scroll and click synchronisation.
    pub html: String,
    /// The text was over [`MAX_PREVIEW_BYTES`]: only its start is shown.
    pub truncated: bool,
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

fn class_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+'))
        .take(32)
        .collect()
}

/// Render `text` as safe HTML.
pub fn render_preview(text: &str) -> Preview {
    let truncated = text.len() > MAX_PREVIEW_BYTES;
    let text = if truncated {
        let mut end = MAX_PREVIEW_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };
    let offsets = CharOffsets::new(text);
    let mut out = String::with_capacity(text.len() * 2);
    let mut anchors: HashMap<String, usize> = HashMap::new();
    // Heading text is collected first so its anchor can go on the tag.
    let mut heading: Option<(u8, usize, Option<String>, String)> = None;
    let mut image_depth = 0usize;
    let mut in_metadata = false;
    let mut table_head = false;
    let mut alignments: Vec<pulldown_cmark::Alignment> = Vec::new();
    let mut cell = 0usize;
    let block = |out: &mut String, tag: &str, at: usize, extra: &str| {
        out.push('<');
        out.push_str(tag);
        out.push_str(" data-src=\"");
        out.push_str(&at.to_string());
        out.push('"');
        out.push_str(extra);
        out.push('>');
    };
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        let at = offsets.char(range.start);
        if in_metadata {
            if matches!(event, Event::End(TagEnd::MetadataBlock(_))) {
                in_metadata = false;
            }
            continue;
        }
        if let Some((_, _, _, buf)) = &mut heading {
            match &event {
                Event::End(TagEnd::Heading(_)) => {}
                _ => {
                    render_inline(buf, &event, &mut image_depth);
                    continue;
                }
            }
        }
        if image_depth > 0 {
            match &event {
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(TagEnd::Image) => {
                    image_depth -= 1;
                    if image_depth == 0 {
                        out.push_str("</span>");
                    }
                }
                Event::Text(t) | Event::Code(t) => escape(&mut out, t),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                heading = Some((
                    heading_level(level),
                    at,
                    id.map(|i| i.to_string()),
                    String::new(),
                ));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, at, id, buf)) = heading.take() {
                    let plain = strip_tags(&buf);
                    let anchor = id.unwrap_or_else(|| {
                        let base = slug(&plain);
                        let n = anchors.entry(base.clone()).or_insert(0);
                        let a = if *n == 0 {
                            base.clone()
                        } else {
                            format!("{base}-{n}")
                        };
                        *n += 1;
                        a
                    });
                    let mut extra = String::from(" id=\"");
                    escape(&mut extra, &anchor);
                    extra.push('"');
                    block(&mut out, &format!("h{level}"), at, &extra);
                    out.push_str(&buf);
                    out.push_str(&format!("</h{level}>\n"));
                }
            }
            Event::Start(Tag::Paragraph) => block(&mut out, "p", at, ""),
            Event::End(TagEnd::Paragraph) => out.push_str("</p>\n"),
            Event::Start(Tag::BlockQuote(_)) => block(&mut out, "blockquote", at, ""),
            Event::End(TagEnd::BlockQuote(_)) => out.push_str("</blockquote>\n"),
            Event::Start(Tag::CodeBlock(kind)) => {
                let class = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(class_token)
                        .filter(|c| !c.is_empty())
                        .map(|c| format!(" class=\"language-{c}\""))
                        .unwrap_or_default(),
                    CodeBlockKind::Indented => String::new(),
                };
                block(&mut out, "pre", at, "");
                out.push_str(&format!("<code{class}>"));
            }
            Event::End(TagEnd::CodeBlock) => out.push_str("</code></pre>\n"),
            Event::Start(Tag::HtmlBlock) => block(&mut out, "pre", at, " class=\"md-html\""),
            Event::End(TagEnd::HtmlBlock) => out.push_str("</pre>\n"),
            Event::Start(Tag::List(Some(n))) => {
                block(&mut out, "ol", at, &format!(" start=\"{n}\""));
            }
            Event::Start(Tag::List(None)) => block(&mut out, "ul", at, ""),
            Event::End(TagEnd::List(true)) => out.push_str("</ol>\n"),
            Event::End(TagEnd::List(false)) => out.push_str("</ul>\n"),
            Event::Start(Tag::Item) => block(&mut out, "li", at, ""),
            Event::End(TagEnd::Item) => out.push_str("</li>\n"),
            Event::Start(Tag::FootnoteDefinition(name)) => {
                let mut extra = String::from(" class=\"md-footnote\" id=\"fn-");
                escape(&mut extra, &name);
                extra.push('"');
                block(&mut out, "div", at, &extra);
                out.push_str("<sup>");
                escape(&mut out, &name);
                out.push_str("</sup> ");
            }
            Event::End(TagEnd::FootnoteDefinition) => out.push_str("</div>\n"),
            Event::Start(Tag::Table(aligns)) => {
                alignments = aligns;
                block(&mut out, "table", at, "");
            }
            Event::End(TagEnd::Table) => out.push_str("</tbody></table>\n"),
            Event::Start(Tag::TableHead) => {
                table_head = true;
                cell = 0;
                out.push_str("<thead><tr>");
            }
            Event::End(TagEnd::TableHead) => {
                table_head = false;
                out.push_str("</tr></thead><tbody>\n");
            }
            Event::Start(Tag::TableRow) => {
                cell = 0;
                block(&mut out, "tr", at, "");
            }
            Event::End(TagEnd::TableRow) => out.push_str("</tr>\n"),
            Event::Start(Tag::TableCell) => {
                let align = match alignments.get(cell) {
                    Some(pulldown_cmark::Alignment::Left) => " class=\"md-left\"",
                    Some(pulldown_cmark::Alignment::Center) => " class=\"md-center\"",
                    Some(pulldown_cmark::Alignment::Right) => " class=\"md-right\"",
                    _ => "",
                };
                out.push_str(if table_head { "<th" } else { "<td" });
                out.push_str(align);
                out.push('>');
            }
            Event::End(TagEnd::TableCell) => {
                cell += 1;
                out.push_str(if table_head { "</th>" } else { "</td>" });
            }
            Event::Start(Tag::MetadataBlock(_)) => in_metadata = true,
            Event::Rule => {
                block(&mut out, "hr", at, "");
                out.push('\n');
            }
            Event::Start(Tag::DefinitionList) => block(&mut out, "dl", at, ""),
            Event::End(TagEnd::DefinitionList) => out.push_str("</dl>\n"),
            Event::Start(Tag::DefinitionListTitle) => block(&mut out, "dt", at, ""),
            Event::End(TagEnd::DefinitionListTitle) => out.push_str("</dt>\n"),
            Event::Start(Tag::DefinitionListDefinition) => block(&mut out, "dd", at, ""),
            Event::End(TagEnd::DefinitionListDefinition) => out.push_str("</dd>\n"),
            Event::Html(html) => escape(&mut out, &html),
            other => render_inline(&mut out, &other, &mut image_depth),
        }
    }
    Preview {
        html: out,
        truncated,
    }
}

/// Inline events (also used inside headings).
fn render_inline(out: &mut String, event: &Event, image_depth: &mut usize) {
    match event {
        Event::Text(t) => escape(out, t),
        Event::Code(t) => {
            out.push_str("<code>");
            escape(out, t);
            out.push_str("</code>");
        }
        Event::InlineMath(t) | Event::DisplayMath(t) => {
            out.push_str("<code class=\"md-math\">");
            escape(out, t);
            out.push_str("</code>");
        }
        Event::InlineHtml(t) | Event::Html(t) => {
            out.push_str("<code class=\"md-html\">");
            escape(out, t);
            out.push_str("</code>");
        }
        Event::SoftBreak => out.push('\n'),
        Event::HardBreak => out.push_str("<br>"),
        Event::FootnoteReference(name) => {
            out.push_str("<sup><a data-href=\"#fn-");
            escape(out, name);
            out.push_str("\">");
            escape(out, name);
            out.push_str("</a></sup>");
        }
        Event::TaskListMarker(done) => out.push_str(if *done {
            "<input type=\"checkbox\" disabled checked> "
        } else {
            "<input type=\"checkbox\" disabled> "
        }),
        Event::Start(Tag::Emphasis) => out.push_str("<em>"),
        Event::End(TagEnd::Emphasis) => out.push_str("</em>"),
        Event::Start(Tag::Strong) => out.push_str("<strong>"),
        Event::End(TagEnd::Strong) => out.push_str("</strong>"),
        Event::Start(Tag::Strikethrough) => out.push_str("<del>"),
        Event::End(TagEnd::Strikethrough) => out.push_str("</del>"),
        Event::Start(Tag::Superscript) => out.push_str("<sup>"),
        Event::End(TagEnd::Superscript) => out.push_str("</sup>"),
        Event::Start(Tag::Subscript) => out.push_str("<sub>"),
        Event::End(TagEnd::Subscript) => out.push_str("</sub>"),
        Event::Start(Tag::Link {
            dest_url, title, ..
        }) => {
            out.push_str("<a data-href=\"");
            escape(out, dest_url);
            out.push('"');
            let shown = if title.is_empty() { dest_url } else { title };
            out.push_str(" title=\"");
            escape(out, shown);
            out.push_str("\">");
        }
        Event::End(TagEnd::Link) => out.push_str("</a>"),
        Event::Start(Tag::Image {
            dest_url, title, ..
        }) => {
            // Never loaded: the preview fetches nothing.
            *image_depth += 1;
            out.push_str("<span class=\"md-image\" data-image=\"");
            escape(out, dest_url);
            out.push_str("\" title=\"");
            escape(out, if title.is_empty() { dest_url } else { title });
            out.push_str("\">");
        }
        Event::End(TagEnd::Image) => {
            *image_depth = image_depth.saturating_sub(1);
            out.push_str("</span>");
        }
        _ => {}
    }
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(text: &str) -> (Analysis, MarkdownDoc) {
        let a = parse(text, Limits::default());
        let m = *a.markdown.clone().unwrap();
        (a, m)
    }

    #[test]
    fn headings_anchors_and_sections() {
        let text = "# Intro\n\ntext\n\n## Set up\n\nmore\n\n## Set up\n\n# Next {#custom}\n";
        let (a, m) = md(text);
        let anchors: Vec<&str> = m.headings.iter().map(|h| h.anchor.as_str()).collect();
        assert_eq!(anchors, ["intro", "set-up", "set-up-1", "custom"]);
        let intro = &m.headings[0];
        assert_eq!(&text[intro.range.clone()], "# Intro");
        assert_eq!(
            &text[intro.section.clone()],
            "# Intro\n\ntext\n\n## Set up\n\nmore\n\n## Set up"
        );
        let names: Vec<(String, usize)> =
            a.symbols().into_iter().map(|s| (s.name, s.depth)).collect();
        assert_eq!(
            names,
            [
                ("Intro".into(), 0),
                ("Set up".into(), 1),
                ("Set up".into(), 1),
                ("Next".into(), 0)
            ]
        );
        assert!(m.has_anchor("Set-Up"));
        let lines: Vec<usize> = m.headings.iter().map(|h| h.line).collect();
        assert_eq!(lines, [0, 4, 8, 10]);
    }

    #[test]
    fn links_images_fences_and_front_matter() {
        let text = "---\ntitle: Hi\ntags: [a]\n---\n\n# T\n\n[doc](docs/a.md#x) ![pic](i.png \"t\")\n\n```rust\nfn x() {}\n```\n";
        let (a, m) = md(text);
        let front = m.front_matter.unwrap();
        assert_eq!(front.format, Format::Yaml);
        assert_eq!(&text[front.content()], "title: Hi\ntags: [a]\n");
        assert_eq!(&text[front.block()], "---\ntitle: Hi\ntags: [a]\n---");
        // Front matter structure is in the analysis, at Markdown offsets.
        let title = a
            .nodes
            .iter()
            .find(|n| n.key.as_ref().is_some_and(|k| k.name == "title"))
            .unwrap();
        assert_eq!(&text[title.range.clone()], "Hi");
        assert_eq!(m.links.len(), 2);
        assert_eq!(&text[m.links[0].dest_range.clone()], "docs/a.md#x");
        assert_eq!(m.links[1].kind, LinkKind::Image);
        assert_eq!(&text[m.links[1].dest_range.clone()], "i.png");
        assert_eq!(m.fences[0].language.as_deref(), Some("rust"));
        assert_eq!(&text[m.fences[0].range.clone()], "```rust\nfn x() {}\n```");
        assert!(a.folds().contains(&front.block()));
        let toml = "+++\ntitle = \"x\"\n+++\nbody\n";
        let (a, m) = md(toml);
        assert_eq!(m.front_matter.unwrap().format, Format::Toml);
        assert!(
            a.nodes
                .iter()
                .any(|n| n.key.as_ref().is_some_and(|k| k.name == "title"))
        );
        let bad = "---\na: [\n---\n";
        let (a, _) = md(bad);
        assert!(
            a.problems
                .iter()
                .any(|p| p.severity == Severity::Error && p.range.start >= 4)
        );
    }

    #[test]
    fn destinations() {
        assert_eq!(local_destination("https://x.y/a"), None);
        assert_eq!(local_destination("mailto:a@b"), None);
        assert_eq!(local_destination("//cdn/x"), None);
        assert_eq!(
            local_destination("a%20b.md?x=1#Sec%20t"),
            Some(("a b.md".into(), Some("Sec t".into())))
        );
        assert_eq!(
            local_destination("#top"),
            Some((String::new(), Some("top".into())))
        );
        assert_eq!(local_destination("C:/x.md"), Some(("C:/x.md".into(), None)));
        let base = LinkBase {
            dir: PathBuf::from("/w/docs"),
            root: PathBuf::from("/w"),
        };
        assert_eq!(
            base.resolve("../README.md"),
            Some(PathBuf::from("/w/README.md"))
        );
        assert_eq!(base.resolve("/src/x"), Some(PathBuf::from("/w/src/x")));
        assert_eq!(base.resolve("../../etc/passwd"), None);
    }

    #[test]
    fn html_sets_anchors_and_a_check_remembers_files() {
        let text = "<a id=\"Here\"></a>\n\nA <span class='x' name='there'>b</span> [c](#here) \
                    [d](#THERE) [e](#gone) <p data-id=\"no\">\n";
        let (_, m) = md(text);
        assert_eq!(m.anchors, ["Here", "there"]);
        let mut checks = LinkChecks::new(1, 1);
        let found = broken_links(&m, None, &mut checks);
        assert_eq!(found.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [2]);

        let dir = tempfile::tempdir().unwrap();
        let base = LinkBase {
            dir: dir.path().to_path_buf(),
            root: dir.path().to_path_buf(),
        };
        // Not saved yet, and still an answer.
        checks.know(dir.path().join("a.md"), m);
        let (_, links) = md("[a](a.md#here) [b](a.md#gone) [c](b.md)\n");
        let found = broken_links(&links, Some(&base), &mut checks);
        assert_eq!(found.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1]);
        assert_eq!(checks.skipped, 1, "a second file is over the limit");
    }

    #[test]
    fn lint_rules() {
        let dir = std::env::temp_dir().join(format!("sorite-md-lint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/other.md"), "# Present\n").unwrap();
        std::fs::write(dir.join("img.png"), b"x").unwrap();
        let text = "# A\n\n### Skip\n\n[ok](docs/other.md#present) [bad](docs/missing.md) \
                    [anchor](docs/other.md#absent) [self](#a) [nope](#zzz) ![i](img.png) \
                    ![j](gone.png) [web](https://example.com/x) [out](../../outside.md) []()\n";
        let (_, m) = md(text);
        let base = LinkBase {
            dir: dir.clone(),
            root: dir.clone(),
        };
        let problems = lint(&m, Some(&base));
        let got: Vec<(&str, &str)> = problems
            .iter()
            .map(|p| (p.code, &text[p.range.clone()]))
            .collect();
        assert_eq!(
            got,
            [
                ("markdown-heading-increment", "### Skip"),
                ("markdown-broken-link", "docs/missing.md"),
                ("markdown-missing-anchor", "docs/other.md#absent"),
                ("markdown-missing-anchor", "#zzz"),
                ("markdown-broken-link", "gone.png"),
                ("markdown-empty-link", "[]()"),
            ]
        );
        // Without a base only in-text rules run.
        assert_eq!(lint(&m, None).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_is_inert_and_synchronised() {
        let text = "---\nsecret: x\n---\n# Title <b>\n\n<script>alert(1)</script>\n\nSee [a](javascript:alert(1)) and ![p](https://x/p.png) <img src=x onerror=y>.\n\n| a | b |\n|:--|--:|\n| 1 | 2 |\n\n- [x] done\n\n```js\"><script>\nx\n```\n";
        let p = render_preview(text);
        assert!(!p.truncated);
        let html = p.html;
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains(" href="), "only data-href: {html}");
        assert!(
            !html.contains("secret"),
            "front matter is not shown: {html}"
        );
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("<h1 data-src=\"18\" id=\"title-b\">Title <code class=\"md-html\">&lt;b&gt;</code></h1>"), "{html}");
        assert!(html.contains("data-href=\"javascript:alert(1)\""));
        assert!(html.contains("<span class=\"md-image\" data-image=\"https://x/p.png\""));
        assert!(html.contains("<th class=\"md-left\">a</th><th class=\"md-right\">b</th>"));
        assert!(html.contains("<input type=\"checkbox\" disabled checked>"));
        assert!(
            html.contains("<code class=\"language-jsscript\">"),
            "{html}"
        );
        let big = "x".repeat(MAX_PREVIEW_BYTES + 10);
        assert!(render_preview(&big).truncated);
    }
}
