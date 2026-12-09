//! Line-oriented supporting formats: ignore files (`.gitignore`,
//! `.ignore`, `.dockerignore`), `.gitattributes`, Git config files
//! (`.gitmodules`, `.gitconfig`), `.editorconfig`, `yarn.lock` (both the
//! v1 dialect and Yarn Berry's YAML-like dialect) and `gradle.lockfile`.
//!
//! Each line stands on its own, so highlighting is a pure function of a
//! line (no parse tree to keep) and the analysis is one pass. Ignore files
//! get no diagnostics: Git accepts every line, so any "invalid" or
//! "redundant" warning would be a guess.

use std::ops::Range;

use super::{Analysis, CharOffsets, Limits, Problem, Severity, Symbol};
use crate::syntax::HighlightClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineFormat {
    Ignore,
    Attributes,
    /// Git's INI dialect (`.gitmodules`, `.gitconfig`).
    GitConfig,
    EditorConfig,
    YarnLock,
    GradleLock,
}

impl LineFormat {
    pub fn for_language(id: &str) -> Option<Self> {
        use crate::formats::ids;
        Some(match id {
            ids::GITIGNORE => Self::Ignore,
            ids::GITATTRIBUTES => Self::Attributes,
            ids::GITCONFIG => Self::GitConfig,
            ids::EDITORCONFIG => Self::EditorConfig,
            ids::YARN_LOCK => Self::YarnLock,
            ids::GRADLE_LOCK => Self::GradleLock,
            _ => return None,
        })
    }

    pub fn source(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::Attributes => "gitattributes",
            Self::GitConfig => "gitconfig",
            Self::EditorConfig => "editorconfig",
            Self::YarnLock => "yarn.lock",
            Self::GradleLock => "gradle.lockfile",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// `[section]` (INI) or a lock entry header.
    Section,
    /// `key = value` (INI) or an indented lock field.
    Key,
    /// An ignore or attributes pattern line.
    Pattern,
    /// A locked package (`yarn.lock`, `gradle.lockfile`).
    Package,
}

/// One meaningful line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: EntryKind,
    /// Section name, key, pattern or package name.
    pub name: String,
    /// Key value, attributes, or package version.
    pub value: Option<String>,
    /// Zero-based line.
    pub line: usize,
    /// Chars of the line's content (without the line break).
    pub range: Range<usize>,
    /// Chars of the name.
    pub name_range: Range<usize>,
    /// Chars of the value.
    pub value_range: Option<Range<usize>>,
    /// For sections and lock entries: chars up to the end of the block.
    pub block_end: usize,
    /// For lock entries: where the package comes from (`resolved`).
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineDoc {
    pub entries: Vec<Entry>,
    /// `yarn.lock`: `# yarn lockfile v1` or Berry's `__metadata` version.
    pub format_version: Option<String>,
    pub truncated: bool,
}

/// Most entries kept.
pub const MAX_ENTRIES: usize = 200_000;

pub(crate) fn parse(format: LineFormat, text: &str, limits: Limits) -> Analysis {
    let offsets = CharOffsets::new(text);
    let mut doc = LineDoc::default();
    let mut problems = Vec::new();
    let mut byte = 0usize;
    // Open block (section or lock entry) index.
    let mut open: Option<usize> = None;
    for (line_no, raw) in text.split_inclusive('\n').enumerate() {
        let start = byte;
        byte += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        if doc.entries.len() >= MAX_ENTRIES {
            doc.truncated = true;
            break;
        }
        let trimmed = line.trim();
        let char_range = |from: usize, to: usize| offsets.range(start + from..start + to);
        if trimmed.is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        match format {
            LineFormat::Ignore | LineFormat::Attributes => {
                if trimmed.starts_with('#') {
                    continue;
                }
                let (pattern_end, value) = match format {
                    LineFormat::Attributes => split_pattern(line, indent),
                    _ => (line.trim_end().len(), None),
                };
                let value_range = value.map(|(a, b)| char_range(a, b));
                doc.entries.push(Entry {
                    kind: EntryKind::Pattern,
                    name: line[indent..pattern_end].to_owned(),
                    value: value.map(|(a, b)| line[a..b].to_owned()),
                    line: line_no,
                    range: char_range(0, line.len()),
                    name_range: char_range(indent, pattern_end),
                    value_range,
                    block_end: 0,
                    source: None,
                });
            }
            LineFormat::GitConfig | LineFormat::EditorConfig => {
                if trimmed.starts_with('#') || trimmed.starts_with(';') {
                    continue;
                }
                let range = char_range(0, line.len());
                if trimmed.starts_with('[') {
                    let Some(close) = line.rfind(']') else {
                        problems.push(Problem {
                            range,
                            severity: Severity::Error,
                            message: "Section header without `]`".into(),
                            code: "syntax",
                        });
                        continue;
                    };
                    let open_at = line.find('[').unwrap_or(indent);
                    open = Some(doc.entries.len());
                    doc.entries.push(Entry {
                        kind: EntryKind::Section,
                        name: line[open_at + 1..close].trim().to_owned(),
                        value: None,
                        line: line_no,
                        range: range.clone(),
                        name_range: char_range(open_at + 1, close),
                        value_range: None,
                        block_end: range.end,
                        source: None,
                    });
                    continue;
                }
                let (key_end, value) = match line.find(['=', ':']) {
                    Some(eq)
                        if format == LineFormat::EditorConfig || line.as_bytes()[eq] == b'=' =>
                    {
                        let v_start =
                            eq + 1 + (line[eq + 1..].len() - line[eq + 1..].trim_start().len());
                        let v_end = value_end(line, v_start);
                        (line[..eq].trim_end().len(), Some((v_start, v_end)))
                    }
                    // Git config allows a bare key (boolean true).
                    _ if format == LineFormat::GitConfig => (line.trim_end().len(), None),
                    _ => {
                        problems.push(Problem {
                            range,
                            severity: Severity::Error,
                            message: "Expected `name = value`".into(),
                            code: "syntax",
                        });
                        continue;
                    }
                };
                doc.entries.push(Entry {
                    kind: EntryKind::Key,
                    name: line[indent..key_end].to_owned(),
                    value: value.map(|(a, b)| unquote(&line[a..b])),
                    line: line_no,
                    range: range.clone(),
                    name_range: char_range(indent, key_end),
                    value_range: value.map(|(a, b)| char_range(a, b)),
                    block_end: range.end,
                    source: None,
                });
                if let Some(o) = open {
                    doc.entries[o].block_end = range.end;
                }
            }
            LineFormat::YarnLock => {
                if trimmed.starts_with('#') {
                    if trimmed.contains("yarn lockfile v") {
                        doc.format_version = trimmed.rsplit(' ').next().map(str::to_owned);
                    }
                    continue;
                }
                let range = char_range(0, line.len());
                if indent == 0 {
                    let header = line.trim_end().trim_end_matches(':');
                    let first = header
                        .split(", ")
                        .next()
                        .unwrap_or(header)
                        .trim_matches('"');
                    let name = package_name(first);
                    open = Some(doc.entries.len());
                    let kind = if first == "__metadata" {
                        EntryKind::Section
                    } else {
                        EntryKind::Package
                    };
                    doc.entries.push(Entry {
                        kind,
                        name,
                        value: None,
                        line: line_no,
                        range: range.clone(),
                        name_range: char_range(0, header.len()),
                        value_range: None,
                        block_end: range.end,
                        source: None,
                    });
                    continue;
                }
                let Some(o) = open else { continue };
                doc.entries[o].block_end = range.end;
                // `version "1.2.3"` (v1) or `version: 1.2.3` (Berry), at
                // the entry's first indentation level only.
                let body = line.trim_start();
                let (key, rest) = match body.split_once([' ', ':']) {
                    Some((k, r)) => (k, r.trim_start_matches(':').trim()),
                    None => continue,
                };
                let value = unquote(rest);
                match key {
                    "version" if doc.entries[o].kind == EntryKind::Section => {
                        doc.format_version = Some(value);
                    }
                    "version" if doc.entries[o].value.is_none() => {
                        let v_start = line.len() - rest.len();
                        doc.entries[o].value = Some(value);
                        doc.entries[o].value_range = Some(char_range(v_start, line.len()));
                    }
                    "resolved" | "resolution" if doc.entries[o].source.is_none() => {
                        doc.entries[o].source = Some(value);
                    }
                    _ => {}
                }
            }
            LineFormat::GradleLock => {
                if trimmed.starts_with('#') {
                    continue;
                }
                let range = char_range(0, line.len());
                let (coordinates, configurations) = line.split_once('=').unwrap_or((line, ""));
                if coordinates == "empty" {
                    continue;
                }
                let mut parts = coordinates.rsplitn(2, ':');
                let (Some(version), Some(name)) = (parts.next(), parts.next()) else {
                    problems.push(Problem {
                        range,
                        severity: Severity::Error,
                        message: "Expected `group:artifact:version=configurations`".into(),
                        code: "syntax",
                    });
                    continue;
                };
                doc.entries.push(Entry {
                    kind: EntryKind::Package,
                    name: name.to_owned(),
                    value: Some(version.to_owned()),
                    line: line_no,
                    range: range.clone(),
                    name_range: char_range(0, name.len()),
                    value_range: Some(char_range(name.len() + 1, coordinates.len())),
                    block_end: range.end,
                    source: (!configurations.is_empty()).then(|| configurations.to_owned()),
                });
            }
        }
        if problems.len() >= limits.max_problems {
            break;
        }
    }
    Analysis {
        problems,
        lines: Some(Box::new(doc)),
        ..Analysis::default()
    }
}

/// `.gitattributes`: the pattern (possibly quoted) and the attributes.
fn split_pattern(line: &str, indent: usize) -> (usize, Option<(usize, usize)>) {
    let rest = &line[indent..];
    let pattern_len = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.find('"').map_or(rest.len(), |i| i + 2)
    } else {
        rest.find([' ', '\t']).unwrap_or(rest.len())
    };
    let end = indent + pattern_len;
    let after = &line[end..];
    let attrs = after.trim();
    if attrs.is_empty() {
        return (end, None);
    }
    let a = end + (after.len() - after.trim_start().len());
    (end, Some((a, a + attrs.len())))
}

/// End of an INI value: before a trailing comment that follows whitespace.
fn value_end(line: &str, from: usize) -> usize {
    let bytes = line.as_bytes();
    let mut quoted = false;
    for i in from..bytes.len() {
        match bytes[i] {
            b'"' => quoted = !quoted,
            b'#' | b';' if !quoted && i > from && bytes[i - 1].is_ascii_whitespace() => {
                return from + line[from..i].trim_end().len();
            }
            _ => {}
        }
    }
    from + line[from..].trim_end().len()
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
        .to_owned()
}

/// `@scope/name@^1.0.0` -> `@scope/name`; `lodash@npm:^4` -> `lodash`.
fn package_name(spec: &str) -> String {
    match spec[1.min(spec.len())..].find('@') {
        Some(at) => spec[..at + 1].to_owned(),
        None => spec.to_owned(),
    }
}

impl LineDoc {
    pub(crate) fn symbols(&self) -> Vec<Symbol> {
        let mut out = Vec::new();
        let mut in_section = false;
        for e in &self.entries {
            let (kind, depth, detail) = match e.kind {
                EntryKind::Section => {
                    in_section = true;
                    (5, 0, None)
                }
                EntryKind::Key => (7, usize::from(in_section), e.value.clone()),
                EntryKind::Package => (4, 0, e.value.clone()),
                EntryKind::Pattern => continue,
            };
            out.push(Symbol {
                name: e.name.clone(),
                detail,
                kind,
                range: e.range.start..e.block_end.max(e.range.end),
                selection: e.name_range.clone(),
                depth,
            });
            if out.len() >= super::MAX_SYMBOLS {
                break;
            }
        }
        out
    }

    pub(crate) fn folds(&self) -> Vec<Range<usize>> {
        self.entries
            .iter()
            .filter(|e| {
                matches!(e.kind, EntryKind::Section | EntryKind::Package)
                    && e.block_end > e.range.end
            })
            .map(|e| e.range.start..e.block_end)
            .collect()
    }
}

/// Highlight one line (byte ranges within it).
pub fn highlight_line(format: LineFormat, line: &str) -> Vec<(Range<usize>, HighlightClass)> {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if trimmed.is_empty() {
        return out;
    }
    let comment = match format {
        LineFormat::GitConfig | LineFormat::EditorConfig => trimmed.starts_with(['#', ';']),
        _ => trimmed.starts_with('#'),
    };
    if comment {
        out.push((indent..line.len(), HighlightClass::Comment));
        return out;
    }
    match format {
        LineFormat::Ignore => pattern_spans(line, indent, line.trim_end().len(), &mut out),
        LineFormat::Attributes => {
            let (end, attrs) = split_pattern(line, indent);
            pattern_spans(line, indent, end, &mut out);
            if let Some((a, b)) = attrs {
                let mut at = a;
                for word in line[a..b].split_whitespace() {
                    let pos = at + line[at..].find(word).unwrap_or(0);
                    at = pos + word.len();
                    let (sign, name) = match word.as_bytes()[0] {
                        b'-' | b'!' => (1, &word[1..]),
                        _ => (0, word),
                    };
                    if sign == 1 {
                        out.push((pos..pos + 1, HighlightClass::Operator));
                    }
                    let name_end = name.find('=').map_or(word.len(), |i| sign + i);
                    out.push((pos + sign..pos + name_end, HighlightClass::Property));
                    if name_end < word.len() {
                        out.push((pos + name_end..pos + name_end + 1, HighlightClass::Operator));
                        out.push((pos + name_end + 1..pos + word.len(), HighlightClass::String));
                    }
                }
            }
        }
        LineFormat::GitConfig | LineFormat::EditorConfig => {
            if trimmed.starts_with('[') {
                let close = line.rfind(']').unwrap_or(line.len().saturating_sub(1));
                out.push((indent..indent + 1, HighlightClass::Punctuation));
                section_spans(line, indent + 1, close, &mut out);
                if close < line.len() {
                    out.push((close..close + 1, HighlightClass::Punctuation));
                }
                return out;
            }
            let eq = match format {
                LineFormat::EditorConfig => line.find(['=', ':']),
                _ => line.find('='),
            };
            let key_end = eq.map_or(line.trim_end().len(), |e| line[..e].trim_end().len());
            out.push((indent..key_end, HighlightClass::Property));
            if let Some(eq) = eq {
                out.push((eq..eq + 1, HighlightClass::Operator));
                let v_start = eq + 1 + (line[eq + 1..].len() - line[eq + 1..].trim_start().len());
                let v_end = value_end(line, v_start);
                let value = &line[v_start..v_end];
                let class = match value.to_ascii_lowercase().as_str() {
                    "true" | "false" | "yes" | "no" | "on" | "off" | "unset" => {
                        HighlightClass::Constant
                    }
                    v if v.parse::<f64>().is_ok() => HighlightClass::Number,
                    _ => HighlightClass::String,
                };
                if v_start < v_end {
                    out.push((v_start..v_end, class));
                }
                let rest = line[v_end..].trim_start();
                if rest.starts_with(['#', ';']) {
                    let c = line.len() - rest.len();
                    out.push((c..line.trim_end().len(), HighlightClass::Comment));
                }
            }
        }
        LineFormat::YarnLock => {
            if indent == 0 {
                out.push((0..line.trim_end().len(), HighlightClass::Label));
            } else {
                let key_end = indent + trimmed.find([' ', ':']).unwrap_or(trimmed.len());
                out.push((indent..key_end, HighlightClass::Property));
                let rest_start = key_end
                    + (line[key_end..].len()
                        - line[key_end..].trim_start_matches([' ', ':']).len());
                if rest_start < line.trim_end().len() {
                    out.push((rest_start..line.trim_end().len(), HighlightClass::String));
                }
            }
        }
        LineFormat::GradleLock => {
            let (coords, _) = line.split_once('=').unwrap_or((line, ""));
            match coords.rfind(':') {
                Some(c) => {
                    out.push((0..c, HighlightClass::Type));
                    out.push((c + 1..coords.len(), HighlightClass::Number));
                }
                None => out.push((0..coords.len(), HighlightClass::Keyword)),
            }
            if coords.len() < line.len() {
                out.push((coords.len()..coords.len() + 1, HighlightClass::Operator));
                out.push((
                    coords.len() + 1..line.trim_end().len(),
                    HighlightClass::Label,
                ));
            }
        }
    }
    out.retain(|(r, _)| r.start < r.end && r.end <= line.len());
    out
}

/// `[section "subsection"]`: the name and a quoted subsection.
fn section_spans(
    line: &str,
    from: usize,
    to: usize,
    out: &mut Vec<(Range<usize>, HighlightClass)>,
) {
    let inner = &line[from..to];
    match inner.find('"') {
        Some(q) => {
            out.push((
                from..from + inner[..q].trim_end().len(),
                HighlightClass::Type,
            ));
            out.push((from + q..to, HighlightClass::String));
        }
        None => out.push((from..to, HighlightClass::Type)),
    }
}

/// An ignore pattern: `!` negation, `\` escapes, glob characters and a
/// trailing `/` (directories only) stand out.
fn pattern_spans(
    line: &str,
    from: usize,
    to: usize,
    out: &mut Vec<(Range<usize>, HighlightClass)>,
) {
    let bytes = line.as_bytes();
    let mut i = from;
    let mut text_start = from;
    let flush = |out: &mut Vec<(Range<usize>, HighlightClass)>, a: usize, b: usize| {
        if a < b {
            out.push((a..b, HighlightClass::String));
        }
    };
    if bytes.get(i) == Some(&b'!') {
        out.push((i..i + 1, HighlightClass::Operator));
        i += 1;
        text_start = i;
    }
    while i < to {
        match bytes[i] {
            b'\\' if i + 1 < to => {
                flush(out, text_start, i);
                out.push((i..i + 2, HighlightClass::Escape));
                i += 2;
                text_start = i;
            }
            b'*' | b'?' => {
                flush(out, text_start, i);
                let n = if bytes.get(i + 1) == Some(&b'*') {
                    2
                } else {
                    1
                };
                out.push((i..i + n, HighlightClass::Operator));
                i += n;
                text_start = i;
            }
            b'[' => {
                flush(out, text_start, i);
                let close = line[i..to].find(']').map_or(i + 1, |c| i + c + 1);
                out.push((i..close, HighlightClass::Operator));
                i = close;
                text_start = i;
            }
            b'/' if i + 1 == to => {
                flush(out, text_start, i);
                out.push((i..i + 1, HighlightClass::Punctuation));
                i += 1;
                text_start = i;
            }
            _ => i += line[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    flush(out, text_start, to);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(format: LineFormat, text: &str) -> (Analysis, LineDoc) {
        let a = parse(format, text, Limits::default());
        let d = *a.lines.clone().unwrap();
        (a, d)
    }

    #[test]
    fn ignore_and_attribute_lines() {
        let text = "# build\ntarget/\n!keep.txt\n\\#literal\n*.log\n";
        let (a, d) = lines(LineFormat::Ignore, text);
        assert!(a.problems.is_empty());
        let names: Vec<&str> = d.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["target/", "!keep.txt", "\\#literal", "*.log"]);
        let spans = highlight_line(LineFormat::Ignore, "!a/**/b[0-9]?.\\*/");
        let classes: Vec<(&str, HighlightClass)> = spans
            .iter()
            .map(|(r, c)| (&"!a/**/b[0-9]?.\\*/"[r.clone()], *c))
            .collect();
        assert_eq!(
            classes,
            [
                ("!", HighlightClass::Operator),
                ("a/", HighlightClass::String),
                ("**", HighlightClass::Operator),
                ("/b", HighlightClass::String),
                ("[0-9]", HighlightClass::Operator),
                ("?", HighlightClass::Operator),
                (".", HighlightClass::String),
                ("\\*", HighlightClass::Escape),
                ("/", HighlightClass::Punctuation),
            ]
        );
        let (_, d) = lines(
            LineFormat::Attributes,
            "*.sh text eol=lf\n\"a b.bin\" -diff binary\n",
        );
        assert_eq!(d.entries[0].name, "*.sh");
        assert_eq!(d.entries[0].value.as_deref(), Some("text eol=lf"));
        assert_eq!(d.entries[1].name, "\"a b.bin\"");
        let spans = highlight_line(LineFormat::Attributes, "*.sh -diff eol=lf");
        assert!(spans.contains(&(5..6, HighlightClass::Operator)));
        assert!(spans.contains(&(6..10, HighlightClass::Property)));
        assert!(spans.contains(&(14..15, HighlightClass::Operator)));
        assert!(spans.contains(&(15..17, HighlightClass::String)));
    }

    #[test]
    fn ini_sections_keys_and_errors() {
        let text = "root = true\n\n[*.{rs,py}]\nindent_style = space ; note\nindent_size = 4\n\n[Makefile]\nindent_style = tab\nbroken line\n";
        let (a, d) = lines(LineFormat::EditorConfig, text);
        assert_eq!(a.problems.len(), 1);
        assert_eq!(&text[a.problems[0].range.clone()], "broken line");
        let names: Vec<(String, usize)> =
            a.symbols().into_iter().map(|s| (s.name, s.depth)).collect();
        assert_eq!(
            names,
            [
                ("root".into(), 0),
                ("*.{rs,py}".into(), 0),
                ("indent_style".into(), 1),
                ("indent_size".into(), 1),
                ("Makefile".into(), 0),
                ("indent_style".into(), 1)
            ]
        );
        assert_eq!(d.entries[2].value.as_deref(), Some("space"));
        assert!(a.folds().contains(&(13..68)), "{:?}", a.folds());
        let modules = "[submodule \"lib\"]\n\tpath = vendor/lib\n\turl = https://x/lib.git\n";
        let (_, d) = lines(LineFormat::GitConfig, modules);
        assert_eq!(d.entries[0].name, "submodule \"lib\"");
        assert_eq!(d.entries[1].value.as_deref(), Some("vendor/lib"));
        let spans = highlight_line(LineFormat::GitConfig, "[submodule \"lib\"]");
        assert!(spans.contains(&(1..10, HighlightClass::Type)));
        assert!(spans.contains(&(11..16, HighlightClass::String)));
    }

    #[test]
    fn yarn_and_gradle_lockfiles() {
        let v1 = "# yarn lockfile v1\n\n\"@babel/core@^7.0.0\", \"@babel/core@^7.1.0\":\n  version \"7.2.0\"\n  resolved \"https://registry/x.tgz\"\n  dependencies:\n    debug \"^4\"\n\nlodash@^4.17.0:\n  version \"4.17.21\"\n";
        let (a, d) = lines(LineFormat::YarnLock, v1);
        assert_eq!(d.format_version.as_deref(), Some("v1"));
        let p: Vec<(&str, Option<&str>)> = d
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.value.as_deref()))
            .collect();
        assert_eq!(
            p,
            [("@babel/core", Some("7.2.0")), ("lodash", Some("4.17.21"))]
        );
        assert_eq!(
            d.entries[0].source.as_deref(),
            Some("https://registry/x.tgz")
        );
        assert_eq!(a.folds().len(), 2);
        let berry = "__metadata:\n  version: 6\n\n\"lodash@npm:^4.17.21\":\n  version: 4.17.21\n  resolution: \"lodash@npm:4.17.21\"\n";
        let (_, d) = lines(LineFormat::YarnLock, berry);
        assert_eq!(d.format_version.as_deref(), Some("6"));
        assert_eq!(d.entries[1].name, "lodash");
        assert_eq!(d.entries[1].value.as_deref(), Some("4.17.21"));
        let gradle = "# comment\ncom.google:guava:32.0.0-jre=compileClasspath,runtimeClasspath\nempty=annotationProcessor\nbroken\n";
        let (a, d) = lines(LineFormat::GradleLock, gradle);
        assert_eq!(d.entries.len(), 1);
        assert_eq!(d.entries[0].name, "com.google:guava");
        assert_eq!(d.entries[0].value.as_deref(), Some("32.0.0-jre"));
        assert_eq!(a.problems.len(), 1);
    }
}
