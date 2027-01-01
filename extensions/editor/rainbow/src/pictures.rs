//! Icon Preview (`sorite.icon-preview/pictures`, P4E-032): where a file
//! names an SVG file, and where it writes an `<svg>` itself.
//!
//! It decides from the text of the line alone. Whether there is such a file,
//! and what it shows, is the host's part: it looks only where the text
//! points, and draws nothing when nothing is there.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, PictureSource, ScanContext, ScanProvider, ScanState,
    SwatchPlace, Unresolved,
};

pub const ID: &str = "sorite.icon-preview/pictures";

const SAMPLE: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#3b82f6\" stroke-width=\"2\">\n  <path d=\"M3 11 12 3l9 8v10H3z\"/>\n</svg>\n";

/// Longest path read, in bytes.
const MAX_PATH: usize = 512;
/// Most pictures of one line.
const MAX_LINE: usize = 8;

#[derive(Debug, Default)]
pub struct Pictures;

impl ScanProvider for Pictures {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        // A path in a plain text is often only an example or a log line.
        language != "plaintext"
    }

    fn reads_pictures(&self) -> bool {
        true
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("html", SAMPLE))
    }

    fn initial(&self, _: &ScanContext) -> ScanState {
        ScanState::default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        _: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let Some(out) = out else {
            return Ok(());
        };
        let mut found = Vec::new();
        if cx.bool("files", true) {
            files(line.text, &mut found);
        }
        if cx.bool("markup", true) && writes_markup(cx.language) {
            markup(line.text, &mut found);
        }
        found.sort_by_key(|(at, ..)| *at);
        found.truncate(MAX_LINE);
        let place = match cx.text("place").as_deref() {
            Some("gutter") => SwatchPlace::Gutter,
            Some("both") => SwatchPlace::Both,
            _ => SwatchPlace::Text,
        };
        // Bytes to characters, once along the line.
        let (mut byte, mut chars) = (0, line.start);
        for (at, len, source) in found {
            chars += line.text[byte..at].chars().count();
            byte = at;
            let count = line.text[at..at + len].chars().count();
            out.push(ComputedDecoration {
                range: chars..chars + count,
                kind: ComputedKind::Picture { source, place },
            });
        }
        Ok(())
    }
}

/// Languages in which `<svg` begins an element.
fn writes_markup(language: &str) -> bool {
    matches!(
        language,
        "html"
            | "svg"
            | "xml"
            | "vue"
            | "svelte"
            | "astro"
            | "razor"
            | "markdown"
            | "javascript"
            | "javascriptreact"
            | "typescriptreact"
    )
}

type Found = Vec<(usize, usize, PictureSource)>;

/// The paths of the line that end in `.svg`.
fn files(text: &str, found: &mut Found) {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(dot) = find(&bytes[from..], b".svg").map(|i| from + i) {
        let end = dot + 4;
        from = end;
        // `.svgz`, `.svg.ts`, `icon.svg_old`: another name.
        let after = bytes.get(end);
        if after.is_some_and(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b'$') || *b >= 0x80
        }) {
            continue;
        }
        let low = dot.saturating_sub(MAX_PATH);
        let opener = bytes[low..dot]
            .iter()
            .rposition(|b| matches!(b, b'"' | b'\'' | b'`' | b'('));
        // In quotes, or in the brackets of `url(…)` and of Markdown, up to
        // there, with blanks; else up to the last blank or `=`.
        let start = match opener {
            Some(i) if closes(bytes[low + i], text, end) => low + i + 1,
            _ => bytes[low..dot]
                .iter()
                .rposition(|b| b.is_ascii_whitespace() || matches!(b, b'=' | b'"' | b'\'' | b'('))
                .map_or(0, |i| low + i + 1),
        };
        if low > 0 && start <= low || !text.is_char_boundary(start) {
            continue;
        }
        let path = &text[start..end];
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        // Something the text does not say itself (`${name}.svg`, `*.svg`),
        // or that is elsewhere (`https:`, `data:`).
        let unknown = path.contains(['$', '{', '}', '*', '<', '>', '|', '#', '?'])
            || path.contains(':') && !windows_drive(path)
            || path.starts_with("//")
            || name.len() <= 4
            || path.starts_with(' ');
        if !unknown {
            found.push((start, end - start, PictureSource::File));
        }
    }
}

/// Whether what `opener` opened is closed after `end`, with at most a query
/// or a fragment between.
fn closes(opener: u8, text: &str, end: usize) -> bool {
    let close = if opener == b'(' { ')' } else { opener as char };
    let rest = &text[end..];
    rest.starts_with(close)
        || rest.starts_with(['?', '#']) && rest.contains(close)
        // `![Home](home.svg "Home")`
        || opener == b'(' && rest.starts_with(' ')
}

fn windows_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && !path[2..].contains(':')
}

/// Where elements `<svg` begin.
fn markup(text: &str, found: &mut Found) {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(at) = find(&bytes[from..], b"<svg").map(|i| from + i) {
        from = at + 4;
        if matches!(
            bytes.get(from),
            None | Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')
        ) {
            found.push((at, 4, PictureSource::Markup));
        }
    }
}

/// `what` in ASCII lower case, found whatever the case.
fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes
        .windows(what.len())
        .position(|w| w.eq_ignore_ascii_case(what))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        let mut out = Vec::new();
        files(text, &mut out);
        out.iter()
            .map(|(at, len, _)| &text[*at..at + len])
            .collect()
    }

    #[test]
    fn paths_are_found_where_files_write_them() {
        for (text, path) in [
            (
                r#"import Home from "./icons/home.svg";"#,
                "./icons/home.svg",
            ),
            (r#"import Home from './home.svg?react'"#, "./home.svg"),
            (
                r#"<img src="/img/my logo.svg" alt="(a)">"#,
                "/img/my logo.svg",
            ),
            ("<img src=logo.svg>", "logo.svg"),
            ("  background: url(../a.svg#part) no-repeat;", "../a.svg"),
            ("  background: url( 'a.svg' );", "a.svg"),
            ("![Home](docs/home.svg \"Home\")", "docs/home.svg"),
            (
                r#"include_bytes!("../assets/é/x.SVG")"#,
                "../assets/é/x.SVG",
            ),
            ("icon: assets/icon.svg", "assets/icon.svg"),
            (r#"<Image Source="C:\icons\a.svg"/>"#, r"C:\icons\a.svg"),
        ] {
            assert_eq!(found(text), [path], "{text}");
        }
        assert_eq!(found(r#"["a.svg", "b.svg"]"#), ["a.svg", "b.svg"]);
    }

    #[test]
    fn what_the_text_does_not_say_is_left_out() {
        for text in [
            "`./icons/${name}.svg`",
            "import.meta.glob('./*.svg')",
            r#"src="https://example.com/a.svg""#,
            r#"src="//example.com/a.svg""#,
            r#"endsWith(".svg")"#,
            "a.svgz b.svg.ts c.svg_old",
            "see {icon}.svg",
        ] {
            assert!(found(text).is_empty(), "{text}: {:?}", found(text));
        }
        let long = format!("\"{}/a.svg\"", "x".repeat(2 * MAX_PATH));
        assert!(found(&long).is_empty());
    }

    #[test]
    fn markup_begins_an_element() {
        let at = |text: &str| {
            let mut out = Vec::new();
            markup(text, &mut out);
            out.iter().map(|f| f.0).collect::<Vec<_>>()
        };
        assert_eq!(at("  <svg viewBox='0 0 1 1'>"), [2]);
        assert_eq!(at("<svg><svg>"), [0, 5]);
        assert_eq!(at("<svg"), [0]);
        assert!(at("<svgs> </svg> <svg-icon>").is_empty());
    }
}
