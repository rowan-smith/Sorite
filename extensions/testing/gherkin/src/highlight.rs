//! Colours for feature files, a line at a time.
//!
//! State between lines: the language of the file, and the text in quotes
//! that is open.

use std::ops::Range;

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, SyntaxClass,
    Unresolved,
};

use crate::read::{languages, named_language};

pub const ID: &str = "sorite.gherkin/highlight";

const SAMPLE: &str = "@shop\nFeature: Basket\n  # A comment\n  Scenario Outline: Buy <what>\n    Given a basket\n    When I buy 2 \"<what>\"\n      | size | colour |\n      | big  | green  |\n\n    Examples:\n      | what |\n      | tea  |";

#[derive(Debug, Default, Clone, Copy)]
pub struct Highlighter;

/// 0: no text is open, or its delimiter; then the code of the language.
fn state_of(bytes: &[u8]) -> Option<(u8, &str)> {
    let Some((open, code)) = bytes.split_first() else {
        return Some((0, "en"));
    };
    let code = std::str::from_utf8(code).ok()?;
    Some((*open, if code.is_empty() { "en" } else { code }))
}

impl ScanProvider for Highlighter {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        language == crate::LANGUAGE
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some((crate::LANGUAGE, SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        ScanState::default()
    }

    fn scan(
        &self,
        _cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let (open, code) = state_of(state.bytes()).ok_or(Unresolved)?;
        let text = line.text.trim_end_matches(['\n', '\r']);
        let (marks, now, language) = scan(text, open, code);
        let same = now == open && language.is_none();
        if !same {
            let code = language.unwrap_or(code);
            let mut bytes = vec![now];
            bytes.extend_from_slice(code.as_bytes());
            let plain = now == 0 && code == "en";
            *state = match plain {
                true => ScanState::default(),
                false => ScanState::new(bytes)?,
            };
        }
        if let Some(out) = out {
            let (mut byte, mut char) = (0, line.start);
            let mut at = |to: usize| {
                char += line.text[byte..to].chars().count();
                byte = to;
                char
            };
            for (range, class) in marks {
                out.push(ComputedDecoration {
                    range: at(range.start)..at(range.end),
                    kind: ComputedKind::Syntax(class),
                });
            }
        }
        Ok(())
    }
}

type Marks = Vec<(Range<usize>, SyntaxClass)>;

/// The colours of a line, the text that is open after it, and the language
/// if it names one.
fn scan<'a>(line: &'a str, open: u8, code: &str) -> (Marks, u8, Option<&'a str>) {
    let said = line.trim();
    let from = line.len() - line.trim_start().len();
    let whole = from..from + said.len();
    let fence = |text: &str| match text {
        t if t.starts_with("\"\"\"") => b'"',
        t if t.starts_with("```") => b'`',
        t if t.starts_with("'''") => b'\'',
        _ => 0,
    };
    if said.is_empty() {
        return (Vec::new(), open, None);
    }
    if open != 0 {
        let closes = fence(said) == open && said.len() == 3;
        let now = if closes { 0 } else { open };
        return (vec![(whole, SyntaxClass::String)], now, None);
    }
    if said.starts_with('#') {
        let named = named_language(said).filter(|c| languages().contains_key(*c));
        return (vec![(whole, SyntaxClass::Comment)], 0, named);
    }
    if fence(said) != 0 {
        return (vec![(whole, SyntaxClass::String)], fence(said), None);
    }
    if said.starts_with('@') {
        let end = said.find(" #").map_or(said.len(), |n| n + 1);
        let mut marks = vec![(
            from..from + said[..end].trim_end().len(),
            SyntaxClass::Directive,
        )];
        if end < said.len() {
            marks.push((from + end..whole.end, SyntaxClass::Comment));
        }
        return (marks, 0, None);
    }
    let mut marks = Vec::new();
    if said.starts_with('|') {
        values(line, whole.start, &mut marks, true);
        return (marks, 0, None);
    }
    let Some(words) = languages().get(code) else {
        return (marks, 0, None);
    };
    if let Some(len) = words.block_at(said) {
        marks.push((from..from + len + 1, SyntaxClass::Keyword));
        values(line, from + len + 1, &mut marks, false);
    } else if let Some(len) = words.step_at(said) {
        marks.push((from..from + len, SyntaxClass::Keyword));
        values(line, from + len, &mut marks, false);
    }
    (marks, 0, None)
}

/// Columns, quoted words and numbers from `from` on.
fn values(line: &str, from: usize, marks: &mut Marks, row: bool) {
    let bytes = line.as_bytes();
    let mut at = from;
    while at < bytes.len() {
        let rest = &line[at..];
        let c = rest.chars().next().unwrap_or(' ');
        let found = match c {
            '|' if row => Some((1, SyntaxClass::Punctuation)),
            '\\' if row => {
                at += 1 + line[at + 1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            '<' => (rest
                .find('>')
                .filter(|n| *n > 1 && !rest[1..*n].contains('<')))
            .map(|n| (n + 1, SyntaxClass::Parameter)),
            '"' if !row => (rest[1..].find('"'))
                .filter(|n| !rest[1..=*n].contains('<'))
                .map(|n| (n + 2, SyntaxClass::String)),
            c if c.is_ascii_digit() => {
                let word = |c: char| c.is_alphanumeric() || c == '_';
                let len = rest
                    .find(|c: char| !c.is_ascii_digit() && c != '.')
                    .unwrap_or(rest.len());
                let len = rest[..len].trim_end_matches('.').len();
                let alone = !line[..at].ends_with(word) && !rest[len..].starts_with(word);
                if !alone {
                    at += len;
                    continue;
                }
                Some((len, SyntaxClass::Number))
            }
            _ => None,
        };
        match found {
            Some((len, class)) => {
                marks.push((at..at + len, class));
                at += len;
            }
            None => at += c.len_utf8(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(text: &str) -> Vec<String> {
        let (mut open, mut code) = (0, "en".to_owned());
        let mut out = Vec::new();
        for line in text.lines() {
            let (marks, now, language) = scan(line, open, &code);
            open = now;
            code = language.map_or(code, str::to_owned);
            let marks = marks
                .iter()
                .map(|(r, c)| format!("{c:?}:{}", &line[r.clone()]));
            out.push(marks.collect::<Vec<_>>().join(" "));
        }
        out
    }

    #[test]
    fn lines_get_their_colours() {
        assert_eq!(
            colours(
                "# language: de\n@a @b # c\nFunktion: 12 T2\n  Angenommen \"x\" <y> é 2.5.\n  | 1 \\| | <z> |\n  \"\"\"json\n  Dann\n  \"\"\"\n  Dann x"
            ),
            [
                "Comment:# language: de",
                "Directive:@a @b Comment:# c",
                "Keyword:Funktion: Number:12",
                "Keyword:Angenommen String:\"x\" Parameter:<y> Number:2.5",
                "Punctuation:| Number:1 Punctuation:| Parameter:<z> Punctuation:|",
                "String:\"\"\"json",
                "String:Dann",
                "String:\"\"\"",
                "Keyword:Dann",
            ]
        );
    }
}
