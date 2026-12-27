//! One model for structured data files: JSON, JSON with comments, YAML
//! and TOML are parsed into the same bounded tree of objects, arrays and
//! scalars, so diagnostics, outline, folding, breadcrumbs, schema
//! validation, completion and hover are written once.
//!
//! Parsing never constructs application objects and never expands YAML
//! aliases: an alias is a node that names its anchor. Every parse is
//! bounded by [`Limits`] (nesting, nodes, problems, stored scalar text)
//! and reports when it stopped early. Offsets are `char` offsets into the
//! text, like the rest of the core.

use std::ops::Range;

pub mod context;
pub mod format;
mod json;
pub mod lines;
pub mod lockfile;
pub mod markdown;
pub mod references;
pub mod schema;
mod service;
mod toml;
mod yaml;

pub use service::{Analysed, StructuredService};

/// The supported structured formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// Strict JSON (RFC 8259): no comments, no trailing commas.
    Json,
    /// JSON with comments: `//` and `/* */` comments and trailing commas
    /// are accepted, as in `tsconfig.json` and editor settings.
    Jsonc,
    Yaml,
    Toml,
    /// Markdown: headings, links and fences, with YAML or TOML front
    /// matter analysed as structure (see [`markdown`]).
    Markdown,
    /// A line-oriented format (ignore files, Git attributes and config,
    /// EditorConfig, Yarn and Gradle lockfiles); see [`lines`].
    Lines(lines::LineFormat),
}

impl Format {
    /// The format of a language id, if it is a structured format.
    pub fn for_language(id: &str) -> Option<Self> {
        Some(match id {
            crate::formats::ids::JSON => Self::Json,
            crate::formats::ids::JSONC => Self::Jsonc,
            crate::formats::ids::YAML => Self::Yaml,
            crate::formats::ids::TOML => Self::Toml,
            crate::formats::ids::MARKDOWN => Self::Markdown,
            other => Self::Lines(lines::LineFormat::for_language(other)?),
        })
    }

    /// Name used as the diagnostics source.
    pub fn source(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Jsonc => "jsonc",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
            Self::Lines(f) => f.source(),
        }
    }
}

/// Bounds of one parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Deepest nesting of objects and arrays.
    pub max_depth: usize,
    /// Most nodes kept; the parse stops (and says so) beyond this.
    pub max_nodes: usize,
    /// Most problems reported.
    pub max_problems: usize,
    /// Longest scalar text kept for validation and hover (chars).
    pub max_scalar: usize,
    /// Most YAML aliases (they are never expanded).
    pub max_aliases: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 128,
            max_nodes: 250_000,
            max_problems: 200,
            max_scalar: 4096,
            max_aliases: 10_000,
        }
    }
}

/// Byte to char offsets of one text (for callers outside this module).
pub struct CharIndex<'a>(CharOffsets<'a>);

impl std::fmt::Debug for CharIndex<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CharIndex").finish_non_exhaustive()
    }
}

impl<'a> CharIndex<'a> {
    pub fn new(text: &'a str) -> Self {
        Self(CharOffsets::new(text))
    }

    pub fn char(&self, byte: usize) -> usize {
        self.0.char(byte)
    }
}

/// Largest text analysed (bytes); bigger files are highlighted only.
pub const MAX_ANALYSIS_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Object,
    Array,
    String,
    Integer,
    Float,
    Bool,
    Null,
    /// A TOML date, time or date-time.
    DateTime,
    /// A YAML alias (`*name`); see [`Node::alias`].
    Alias,
}

impl Kind {
    pub fn is_container(self) -> bool {
        matches!(self, Self::Object | Self::Array)
    }

    /// JSON Schema type name (`integer` is also a `number`).
    pub fn schema_type(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Array => "array",
            Self::String | Self::DateTime => "string",
            Self::Integer => "integer",
            Self::Float => "number",
            Self::Bool => "boolean",
            Self::Null => "null",
            Self::Alias => "alias",
        }
    }
}

/// A key of an object member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: Kind,
    /// Chars of the value (for a TOML table: its header to its last entry).
    pub range: Range<usize>,
    /// The member key when the parent is an object.
    pub key: Option<Key>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Decoded scalar text, up to [`Limits::max_scalar`] chars.
    pub value: Option<String>,
    /// YAML anchor defined on this node (`&name`).
    pub anchor: Option<String>,
    /// YAML alias target name (`*name`).
    pub alias: Option<String>,
    /// YAML tag (`!!str`, `!custom`).
    pub tag: Option<String>,
}

impl Node {
    fn new(kind: Kind, range: Range<usize>) -> Self {
        Self {
            kind,
            range,
            key: None,
            parent: None,
            children: Vec::new(),
            value: None,
            anchor: None,
            alias: None,
            tag: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// A syntax or structure problem (schema problems come from the schema
/// validator, with their own code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
    /// Stable rule code, such as `syntax` or `duplicate-key`.
    pub code: &'static str,
}

/// One segment of a path from a document root.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Segment {
    Key(String),
    Index(usize),
}

/// The analysis of one text.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub nodes: Vec<Node>,
    /// Root node of each document (YAML may hold several).
    pub documents: Vec<usize>,
    pub problems: Vec<Problem>,
    /// A bound was reached: the tree is incomplete.
    pub truncated: bool,
    /// The Markdown model ([`Format::Markdown`] only); `nodes` then hold
    /// the front matter.
    pub markdown: Option<Box<markdown::MarkdownDoc>>,
    /// The entries of a line-oriented format ([`Format::Lines`] only).
    pub lines: Option<Box<lines::LineDoc>>,
}

/// One outline entry (LSP symbol kinds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub detail: Option<String>,
    pub kind: u32,
    pub range: Range<usize>,
    pub selection: Range<usize>,
    pub depth: usize,
}

/// Most outline entries produced.
pub const MAX_SYMBOLS: usize = 5000;
/// Deepest outline level.
pub const MAX_SYMBOL_DEPTH: usize = 32;

/// Parse `text` as `format` within `limits`.
pub fn analyze(format: Format, text: &str, limits: Limits) -> Analysis {
    let mut analysis = match format {
        Format::Json => json::parse(text, false, limits),
        Format::Jsonc => json::parse(text, true, limits),
        Format::Yaml => yaml::parse(text, limits),
        Format::Toml => toml::parse(text, limits),
        Format::Markdown => markdown::parse(text, limits),
        Format::Lines(f) => lines::parse(f, text, limits),
    };
    analysis.problems.truncate(limits.max_problems);
    analysis
}

impl Analysis {
    /// The deepest node whose value or key contains `offset`.
    pub fn node_at(&self, offset: usize) -> Option<usize> {
        let mut best: Option<usize> = None;
        let mut candidates: Vec<usize> = self.documents.clone();
        while let Some(i) = candidates.pop() {
            let node = &self.nodes[i];
            let in_key = node
                .key
                .as_ref()
                .is_some_and(|k| k.range.start <= offset && offset <= k.range.end);
            if in_key || (node.range.start <= offset && offset <= node.range.end) {
                best = Some(i);
                candidates.clear();
                candidates.extend(node.children.iter().copied());
            }
        }
        best
    }

    /// The path from the document root to `node`.
    pub fn path_of(&self, mut node: usize) -> Vec<Segment> {
        let mut path = Vec::new();
        while let Some(parent) = self.nodes[node].parent {
            let p = &self.nodes[parent];
            match (&self.nodes[node].key, p.kind) {
                (Some(key), Kind::Object) => path.push(Segment::Key(key.name.clone())),
                _ => {
                    let index = p.children.iter().position(|&c| c == node).unwrap_or(0);
                    path.push(Segment::Index(index));
                }
            }
            node = parent;
        }
        path.reverse();
        path
    }

    /// The child of an object named `name`.
    pub fn member(&self, node: usize, name: &str) -> Option<usize> {
        self.nodes[node]
            .children
            .iter()
            .copied()
            .find(|&c| self.nodes[c].key.as_ref().is_some_and(|k| k.name == name))
    }

    /// The node defining YAML anchor `name` that is closest before `before`.
    pub fn anchor(&self, name: &str, before: usize) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.anchor.as_deref() == Some(name) && n.range.start <= before)
            .max_by_key(|(_, n)| n.range.start)
            .map(|(i, _)| i)
    }

    /// Follow a YAML alias to the node it names (one step; aliases cannot
    /// refer forward, so this cannot loop).
    pub fn resolve(&self, node: usize) -> usize {
        let n = &self.nodes[node];
        match (&n.alias, n.kind) {
            (Some(name), Kind::Alias) => self.anchor(name, n.range.start).unwrap_or(node),
            _ => node,
        }
    }

    /// Outline: every keyed member (and array element that is a
    /// container), bounded by [`MAX_SYMBOLS`] and [`MAX_SYMBOL_DEPTH`].
    pub fn symbols(&self) -> Vec<Symbol> {
        if let Some(md) = &self.markdown {
            return md.symbols();
        }
        if let Some(lines) = &self.lines {
            return lines.symbols();
        }
        let mut out = Vec::new();
        let many = self.documents.len() > 1;
        for (d, &root) in self.documents.iter().enumerate() {
            let mut depth0 = 0;
            if many {
                let node = &self.nodes[root];
                out.push(Symbol {
                    name: format!("Document {}", d + 1),
                    detail: None,
                    kind: 3,
                    range: node.range.clone(),
                    selection: node.range.start..node.range.start,
                    depth: 0,
                });
                depth0 = 1;
            }
            let mut stack: Vec<(usize, usize)> = self.nodes[root]
                .children
                .iter()
                .rev()
                .map(|&c| (c, depth0))
                .collect();
            while let Some((i, depth)) = stack.pop() {
                if out.len() >= MAX_SYMBOLS {
                    return out;
                }
                let node = &self.nodes[i];
                let parent = node.parent.map(|p| &self.nodes[p]);
                let (name, selection) = match (&node.key, parent.map(|p| p.kind)) {
                    (Some(key), _) => (key.name.clone(), key.range.clone()),
                    (None, Some(Kind::Array)) if node.kind.is_container() => {
                        let index = parent
                            .map(|p| p.children.iter().position(|&c| c == i).unwrap_or(0))
                            .unwrap_or(0);
                        (index.to_string(), node.range.start..node.range.start)
                    }
                    _ => continue,
                };
                let start = selection.start.min(node.range.start);
                out.push(Symbol {
                    name,
                    detail: node
                        .value
                        .as_ref()
                        .map(|v| v.chars().take(80).collect::<String>()),
                    kind: symbol_kind(node.kind),
                    range: start..node.range.end.max(selection.end),
                    selection,
                    depth,
                });
                if depth + 1 < MAX_SYMBOL_DEPTH {
                    stack.extend(node.children.iter().rev().map(|&c| (c, depth + 1)));
                }
            }
        }
        out
    }

    /// Char ranges of containers that can be folded (callers keep the
    /// ones that span lines).
    pub fn folds(&self) -> Vec<Range<usize>> {
        let mut out = self
            .markdown
            .as_ref()
            .map(|m| m.folds())
            .unwrap_or_default();
        out.extend(self.lines.iter().flat_map(|l| l.folds()));
        out.extend(self.structure_folds());
        out
    }

    fn structure_folds(&self) -> Vec<Range<usize>> {
        self.nodes
            .iter()
            .filter(|n| n.kind.is_container() && !n.children.is_empty())
            .map(|n| match &n.key {
                Some(k) if k.range.start < n.range.start => k.range.start..n.range.end,
                _ => n.range.clone(),
            })
            .collect()
    }
}

fn symbol_kind(kind: Kind) -> u32 {
    match kind {
        Kind::Object => 19,
        Kind::Array => 18,
        Kind::String | Kind::DateTime | Kind::Alias => 15,
        Kind::Integer | Kind::Float => 16,
        Kind::Bool => 17,
        Kind::Null => 21,
    }
}

/// Builds the node arena within the limits.
struct Builder {
    analysis: Analysis,
    limits: Limits,
}

impl Builder {
    fn new(limits: Limits) -> Self {
        Self {
            analysis: Analysis::default(),
            limits,
        }
    }

    /// Add a node under `parent`; `None` when the node bound is reached.
    fn push(&mut self, mut node: Node, parent: Option<usize>) -> Option<usize> {
        if self.analysis.nodes.len() >= self.limits.max_nodes {
            if !self.analysis.truncated {
                self.analysis.truncated = true;
                self.problem(
                    node.range.clone(),
                    Severity::Warning,
                    format!(
                        "The file has more than {} values: checks stop here",
                        self.limits.max_nodes
                    ),
                    "too-large",
                );
            }
            return None;
        }
        node.parent = parent;
        if let Some(v) = &mut node.value {
            truncate_chars(v, self.limits.max_scalar);
        }
        let id = self.analysis.nodes.len();
        self.analysis.nodes.push(node);
        match parent {
            Some(p) => self.analysis.nodes[p].children.push(id),
            None => self.analysis.documents.push(id),
        }
        Some(id)
    }

    fn problem(
        &mut self,
        range: Range<usize>,
        severity: Severity,
        message: String,
        code: &'static str,
    ) {
        if self.analysis.problems.len() < self.limits.max_problems {
            self.analysis.problems.push(Problem {
                range,
                severity,
                message,
                code,
            });
        }
    }

    /// Report keys that repeat within each object.
    fn duplicate_keys(&mut self, severity: Severity, ignore: &[&str]) {
        let mut found = Vec::new();
        for node in &self.analysis.nodes {
            if node.kind != Kind::Object || node.children.len() < 2 {
                continue;
            }
            let mut seen = std::collections::HashSet::new();
            for &c in &node.children {
                if let Some(key) = &self.analysis.nodes[c].key
                    && !ignore.contains(&key.name.as_str())
                    && !seen.insert(key.name.as_str())
                {
                    found.push(key.clone());
                }
            }
        }
        for key in found {
            self.problem(
                key.range,
                severity,
                format!("Duplicate key `{}`", key.name),
                "duplicate-key",
            );
        }
    }
}

fn truncate_chars(s: &mut String, max: usize) {
    if let Some((i, _)) = s.char_indices().nth(max) {
        s.truncate(i);
    }
}

/// Converts byte offsets of one text to char offsets (fast for ASCII;
/// otherwise a checkpoint every 64 chars and a short scan).
pub(crate) struct CharOffsets<'a> {
    text: &'a str,
    ascii: bool,
    /// Byte offset of every 64th char.
    checkpoints: Vec<usize>,
}

impl<'a> CharOffsets<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let ascii = text.is_ascii();
        let checkpoints = if ascii {
            Vec::new()
        } else {
            text.char_indices().step_by(64).map(|(b, _)| b).collect()
        };
        Self {
            text,
            ascii,
            checkpoints,
        }
    }

    pub(crate) fn char(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        if self.ascii {
            return byte;
        }
        let block = self
            .checkpoints
            .partition_point(|&b| b <= byte)
            .saturating_sub(1);
        let start = self.checkpoints.get(block).copied().unwrap_or(0);
        let mut chars = block * 64;
        for (b, _) in self.text[start..].char_indices() {
            if start + b >= byte {
                break;
            }
            chars += 1;
        }
        chars
    }

    /// The byte offset of a char offset.
    pub(crate) fn byte(&self, char: usize) -> usize {
        if self.ascii {
            return char.min(self.text.len());
        }
        let Some(&start) = self.checkpoints.get(char / 64) else {
            return self.text.len();
        };
        self.text[start..]
            .char_indices()
            .nth(char % 64)
            .map_or(self.text.len(), |(b, _)| start + b)
    }

    pub(crate) fn range(&self, bytes: Range<usize>) -> Range<usize> {
        self.char(bytes.start)..self.char(bytes.end)
    }
}

#[cfg(test)]
mod tests;
