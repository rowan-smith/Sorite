//! EditorConfig (<https://editorconfig.org>): the properties that apply to
//! a file, from every `.editorconfig` between the file and the nearest one
//! marked `root = true`. Closer files win over farther ones and later
//! sections over earlier ones; `unset` removes a property.
//!
//! Sorite applies `indent_style`, `indent_size`, `tab_width`,
//! `end_of_line` (LF and CRLF), `trim_trailing_whitespace` and
//! `insert_final_newline`. Properties it cannot honour (`charset` other
//! than UTF-8, `end_of_line = cr`) are reported, never applied halfway.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Largest `.editorconfig` read.
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Most folders searched upwards.
const MAX_DEPTH: usize = 64;
/// Largest `{a..b}` range expanded in a section glob.
const MAX_RANGE: i64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyle {
    Space,
    Tab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndOfLine {
    Lf,
    Crlf,
}

/// The properties that apply to one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorConfig {
    pub indent_style: Option<IndentStyle>,
    /// Columns per indentation level.
    pub indent_size: Option<u32>,
    pub tab_width: Option<u32>,
    pub end_of_line: Option<EndOfLine>,
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
    pub max_line_length: Option<u32>,
    /// The `.editorconfig` files read, farthest first.
    pub files: Vec<PathBuf>,
    /// Properties found but not applied, with why.
    pub unsupported: Vec<String>,
}

impl EditorConfig {
    /// Whether any file contributed a property.
    pub fn is_empty(&self) -> bool {
        self.indent_style.is_none()
            && self.indent_size.is_none()
            && self.tab_width.is_none()
            && self.end_of_line.is_none()
            && self.trim_trailing_whitespace.is_none()
            && self.insert_final_newline.is_none()
            && self.max_line_length.is_none()
            && self.unsupported.is_empty()
    }
}

/// One parsed `.editorconfig`.
#[derive(Debug, Clone, Default)]
struct File {
    root: bool,
    sections: Vec<(String, Vec<(String, String)>)>,
}

fn parse(text: &str) -> File {
    let mut file = File::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            file.sections.push((inner.to_owned(), Vec::new()));
            continue;
        }
        let Some((key, value)) = line.split_once(['=', ':']) else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().to_owned();
        match file.sections.last_mut() {
            Some((_, props)) => props.push((key, value)),
            None if key == "root" => file.root = value.eq_ignore_ascii_case("true"),
            None => {}
        }
    }
    file
}

/// An EditorConfig glob as an anchored regular expression: `*` stays in
/// one folder, `**` crosses folders (anywhere in a name), `?` is one
/// char, `[...]`/`[!...]` a class, `{a,b}` alternatives and `{n..m}` a
/// numeric range (at most [`MAX_RANGE`] numbers; wider never matches).
fn glob_regex(glob: &str) -> Option<String> {
    let chars: Vec<char> = glob.chars().collect();
    let mut out = String::from("^");
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if i + 1 < chars.len() => {
                out.push_str(&regex::escape(&chars[i + 1].to_string()));
                i += 1;
            }
            '*' if chars.get(i + 1) == Some(&'*') => {
                out.push_str(".*");
                i += 1;
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => match chars[i + 1..].iter().position(|&c| c == ']') {
                Some(len) if len > 0 => {
                    let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                    let (neg, body) = match inner.strip_prefix(['!', '^']) {
                        Some(b) => (true, b.to_owned()),
                        None => (false, inner.clone()),
                    };
                    let body = body.replace('\\', "\\\\").replace('[', "\\[");
                    out.push('[');
                    if neg {
                        out.push('^');
                    }
                    out.push_str(&body);
                    out.push(']');
                    i += len + 1;
                }
                _ => out.push_str("\\["),
            },
            '{' => {
                let close = chars[i + 1..].iter().position(|&c| c == '}');
                let inner: Option<String> =
                    close.map(|len| chars[i + 1..i + 1 + len].iter().collect());
                let range = inner.as_deref().and_then(|t| {
                    let (a, b) = t.split_once("..")?;
                    Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))
                });
                if let (Some(len), Some((a, b))) = (close, range) {
                    let (lo, hi) = (a.min(b), a.max(b));
                    if hi - lo > MAX_RANGE {
                        return None;
                    }
                    let numbers: Vec<String> = (lo..=hi).map(|n| n.to_string()).collect();
                    out.push_str(&format!("(?:{})", numbers.join("|")));
                    i += len + 1;
                } else if inner.as_deref().is_some_and(|t| t.contains(',')) {
                    depth += 1;
                    out.push_str("(?:");
                } else {
                    out.push_str("\\{");
                }
            }
            ',' if depth > 0 => out.push('|'),
            '}' if depth > 0 => {
                depth -= 1;
                out.push(')');
            }
            c => out.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    if depth > 0 {
        return None;
    }
    out.push('$');
    Some(out)
}

/// Whether a section glob matches `relative` (the file's path from the
/// `.editorconfig` folder, `/`-separated).
fn section_matches(section: &str, relative: &str) -> bool {
    // Without a slash a glob matches the name in any folder; with one it
    // is relative to the `.editorconfig` folder.
    let glob = if section.contains('/') {
        section.trim_start_matches('/').to_owned()
    } else {
        format!("**/{section}")
    };
    let Some(pattern) = glob_regex(&glob) else {
        return false;
    };
    // `**/x` also matches `x` at the top.
    let pattern = pattern.replacen("^.*/", "^(?:.*/)?", 1);
    regex::Regex::new(&pattern).is_ok_and(|r| r.is_match(relative))
}

/// The properties for `file`, reading `.editorconfig` files upwards from
/// its folder until one says `root = true` (or [`MAX_DEPTH`] folders).
pub fn resolve(file: &Path) -> EditorConfig {
    let mut found: Vec<(PathBuf, File)> = Vec::new();
    let mut dir = file.parent();
    let mut depth = 0;
    while let Some(d) = dir {
        depth += 1;
        if depth > MAX_DEPTH {
            break;
        }
        let candidate = d.join(".editorconfig");
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && meta.len() <= MAX_FILE_BYTES
            && let Ok(text) = std::fs::read_to_string(&candidate)
        {
            let parsed = parse(&text);
            let root = parsed.root;
            found.push((candidate, parsed));
            if root {
                break;
            }
        }
        dir = d.parent();
    }
    let mut props: BTreeMap<String, String> = BTreeMap::new();
    let mut files = Vec::new();
    for (path, parsed) in found.into_iter().rev() {
        let base = path.parent().unwrap_or(Path::new(""));
        let Ok(relative) = file.strip_prefix(base) else {
            continue;
        };
        let relative: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let relative = relative.join("/");
        let mut used = false;
        for (section, entries) in &parsed.sections {
            if section_matches(section, &relative) {
                used = true;
                for (k, v) in entries {
                    props.insert(k.clone(), v.clone());
                }
            }
        }
        if used {
            files.push(path);
        }
    }
    let mut out = EditorConfig {
        files,
        ..EditorConfig::default()
    };
    let get = |k: &str| {
        props
            .get(k)
            .map(|v| v.to_ascii_lowercase())
            .filter(|v| v != "unset")
    };
    let number = |v: &str| v.parse::<u32>().ok().filter(|n| (1..=64).contains(n));
    let flag = |v: &str| match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    out.indent_style = match get("indent_style").as_deref() {
        Some("space") => Some(IndentStyle::Space),
        Some("tab") => Some(IndentStyle::Tab),
        _ => None,
    };
    out.tab_width = get("tab_width").as_deref().and_then(number);
    out.indent_size = match get("indent_size").as_deref() {
        Some("tab") => out.tab_width.or(Some(4)),
        Some(v) => number(v),
        None if out.indent_style == Some(IndentStyle::Tab) => out.tab_width,
        None => None,
    };
    if out.tab_width.is_none() {
        out.tab_width = out.indent_size;
    }
    match get("end_of_line").as_deref() {
        Some("lf") => out.end_of_line = Some(EndOfLine::Lf),
        Some("crlf") => out.end_of_line = Some(EndOfLine::Crlf),
        Some(other) => out.unsupported.push(format!(
            "end_of_line = {other} is not applied (Sorite writes LF or CRLF)"
        )),
        None => {}
    }
    out.trim_trailing_whitespace = get("trim_trailing_whitespace").as_deref().and_then(flag);
    out.insert_final_newline = get("insert_final_newline").as_deref().and_then(flag);
    out.max_line_length = get("max_line_length")
        .as_deref()
        .and_then(|v| v.parse().ok());
    match get("charset").as_deref() {
        None | Some("utf-8") | Some("utf-8-bom") => {}
        Some(other) => out.unsupported.push(format!(
            "charset = {other} is not applied (Sorite reads and writes UTF-8)"
        )),
    }
    out
}

/// The edits that `trim_trailing_whitespace` and `insert_final_newline`
/// make before a save: (char range, replacement) pairs, in order.
pub fn save_edits(config: &EditorConfig, text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut edits = Vec::new();
    let mut chars = 0usize;
    if config.trim_trailing_whitespace == Some(true) {
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let kept = body.trim_end_matches([' ', '\t']);
            let start = chars + kept.chars().count();
            let end = chars + body.chars().count();
            if start < end {
                edits.push((start..end, String::new()));
            }
            chars += line.chars().count();
        }
    } else {
        chars = text.chars().count();
    }
    if config.insert_final_newline == Some(true) && !text.is_empty() && !text.ends_with('\n') {
        edits.push((chars..chars, "\n".into()));
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(section_matches("*", "a.rs"));
        assert!(section_matches("*", "src/a.rs"));
        assert!(section_matches("*.{rs,py}", "src/x.py"));
        assert!(!section_matches("*.{rs,py}", "src/x.js"));
        assert!(section_matches("src/*.rs", "src/a.rs"));
        assert!(!section_matches("src/*.rs", "src/deep/a.rs"));
        assert!(section_matches("src/**.rs", "src/deep/a.rs"));
        assert!(section_matches("/Makefile", "Makefile"));
        assert!(!section_matches("/Makefile", "sub/Makefile"));
        assert!(section_matches("file{1..3}.txt", "file2.txt"));
        assert!(!section_matches("file{1..3}.txt", "file4.txt"));
        assert!(!section_matches("f{1..99999}", "f1"));
        assert!(section_matches("[ab].c", "b.c"));
        assert!(!section_matches("[!ab].c", "b.c"));
        assert!(section_matches("*.{js,{c,h}pp}", "x.hpp"));
        assert!(section_matches("a\\*b", "a*b"));
        assert!(!section_matches("a\\*b", "axb"));
    }

    #[test]
    fn hierarchy_precedence_and_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ws/sub")).unwrap();
        // Above the root file: never read.
        std::fs::write(root.join(".editorconfig"), "[*]\nindent_size = 8\n").unwrap();
        std::fs::write(
            root.join("ws/.editorconfig"),
            "root = true\n[*]\nindent_style = space\nindent_size = 4\nend_of_line = lf\n\
             [*.md]\ntrim_trailing_whitespace = false\n[Makefile]\nindent_style = tab\n",
        )
        .unwrap();
        std::fs::write(
            root.join("ws/sub/.editorconfig"),
            "[*.rs]\nindent_size = 2\ninsert_final_newline = true\ntrim_trailing_whitespace = true\n\
             charset = latin1\n[*.txt]\nend_of_line = cr\nindent_size = unset\n",
        )
        .unwrap();
        let rs = resolve(&root.join("ws/sub/a.rs"));
        assert_eq!(rs.indent_style, Some(IndentStyle::Space));
        assert_eq!(rs.indent_size, Some(2));
        assert_eq!(rs.tab_width, Some(2));
        assert_eq!(rs.end_of_line, Some(EndOfLine::Lf));
        assert_eq!(rs.insert_final_newline, Some(true));
        assert_eq!(rs.files.len(), 2);
        assert_eq!(rs.unsupported.len(), 1);
        assert!(rs.unsupported[0].contains("latin1"));
        let txt = resolve(&root.join("ws/sub/a.txt"));
        assert_eq!(txt.indent_size, None, "unset");
        // `cr` overrides `lf` but cannot be applied: reported, not guessed.
        assert_eq!(txt.end_of_line, None);
        assert!(
            txt.unsupported
                .iter()
                .any(|u| u.contains("end_of_line = cr"))
        );
        let make = resolve(&root.join("ws/Makefile"));
        assert_eq!(make.indent_style, Some(IndentStyle::Tab));
        assert_eq!(make.indent_size, Some(4));
        let none = resolve(&root.join("elsewhere.rs"));
        assert_eq!(none.indent_size, Some(8));
    }

    #[test]
    fn save_edits_trim_and_final_newline() {
        let config = EditorConfig {
            trim_trailing_whitespace: Some(true),
            insert_final_newline: Some(true),
            ..EditorConfig::default()
        };
        let text = "a  \n\tb\t\r\né \nend";
        let edits = save_edits(&config, text);
        assert_eq!(
            edits,
            [
                (1..3, String::new()),
                (6..7, String::new()),
                (10..11, String::new()),
                (15..15, "\n".into())
            ]
        );
        assert!(save_edits(&EditorConfig::default(), text).is_empty());
    }
}
