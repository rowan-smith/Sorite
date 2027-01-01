//! Colours for the marks of a regular expression (P4-035): escapes,
//! character classes, groups, quantifiers, alternation and anchors.
//! Literal text keeps the colour of the string it stands in.
//!
//! Only marks every common engine shares are read, so this needs no
//! dialect and says nothing about whether a pattern is valid. A comment
//! in a pattern written in extended mode is not recognised.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, SyntaxClass,
    Unresolved,
};

pub const ID: &str = "sorite.regex/highlight";

/// The state inside a `[character class]` that a line leaves open.
const IN_CLASS: &[u8] = b"[";

#[derive(Debug, Default, Clone, Copy)]
pub struct RegexHighlighter;

impl ScanProvider for RegexHighlighter {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        language == "regex"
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
        let chars: Vec<char> = line.text.chars().collect();
        let mut in_class = state.bytes() == IN_CLASS;
        let mut marks = Vec::new();
        let mut at = 0;
        while at < chars.len() {
            let (len, class) = mark(&chars[at..], &mut in_class);
            if let Some(class) = class {
                marks.push((at..at + len, class));
            }
            at += len;
        }
        *state = ScanState::new(if in_class { IN_CLASS } else { &[] }.to_vec())?;
        if let Some(out) = out {
            out.extend(marks.into_iter().map(|(range, class)| ComputedDecoration {
                range: line.start + range.start..line.start + range.end,
                kind: ComputedKind::Syntax(class),
            }));
        }
        Ok(())
    }
}

/// How many chars the mark at the start of `rest` (never empty) takes,
/// and its class; `None` for literal text.
fn mark(rest: &[char], in_class: &mut bool) -> (usize, Option<SyntaxClass>) {
    use SyntaxClass::{Escape, Operator, Parameter, Punctuation};
    match rest[0] {
        '\\' => (escape(rest), Some(Escape)),
        '[' if !*in_class => {
            *in_class = true;
            // `^` negates.
            let negated = usize::from(rest.get(1) == Some(&'^'));
            (1 + negated, Some(Punctuation))
        }
        ']' if *in_class => {
            *in_class = false;
            (1, Some(Punctuation))
        }
        '-' if *in_class => (1, Some(Operator)),
        _ if *in_class => (1, None),
        '(' => (group(rest), Some(Punctuation)),
        ')' => (1, Some(Punctuation)),
        '*' | '+' | '?' | '|' => (1, Some(Operator)),
        '{' => match repeat(rest) {
            Some(len) => (len, Some(Operator)),
            None => (1, None),
        },
        '^' | '$' | '.' => (1, Some(Parameter)),
        _ => (1, None),
    }
}

/// `\d`, `\x41`, `\x{1F600}`, `\u0041`, `\p{Greek}`, `\pL`, `\k<name>`,
/// `\1`.
fn escape(rest: &[char]) -> usize {
    let Some(kind) = rest.get(1) else { return 1 };
    let closed = |open: char, close: char| {
        (rest.get(2) == Some(&open))
            .then(|| rest.iter().position(|c| *c == close))
            .flatten()
            .map(|end| end + 1)
    };
    let hex = |most: usize| {
        let digits = rest[2..].iter().take(most);
        2 + digits.take_while(|c| c.is_ascii_hexdigit()).count()
    };
    match kind {
        'x' => closed('{', '}').unwrap_or_else(|| hex(2)),
        'u' => closed('{', '}').unwrap_or_else(|| hex(4)),
        'U' => hex(8),
        'p' | 'P' => closed('{', '}').unwrap_or(3.min(rest.len())),
        'k' => closed('<', '>').unwrap_or(2),
        '0'..='9' => 1 + rest[1..].iter().take_while(|c| c.is_ascii_digit()).count(),
        _ => 2,
    }
}

/// `(`, `(?:`, `(?=`, `(?<!`, `(?<name>`, `(?P<name>`, `(?i)`, `(?i:`.
fn group(rest: &[char]) -> usize {
    if rest.get(1) != Some(&'?') {
        return 1;
    }
    let mut at = 2;
    if rest.get(at) == Some(&'P') {
        at += 1;
    }
    match rest.get(at) {
        Some('=' | '!' | ':' | '>') => at + 1,
        Some('<') if matches!(rest.get(at + 1), Some('=' | '!')) => at + 2,
        Some('<') => rest[at..]
            .iter()
            .position(|c| *c == '>')
            .map_or(at + 1, |end| at + end + 1),
        _ => {
            let flags = rest[at..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic() || **c == '-')
                .count();
            // The `)` of `(?i)` is a mark of its own.
            at + flags + usize::from(rest.get(at + flags) == Some(&':'))
        }
    }
}

/// `{3}`, `{3,}`, `{3,5}`, `{,5}`; other braces are literal text.
fn repeat(rest: &[char]) -> Option<usize> {
    let end = rest.iter().position(|c| *c == '}')?;
    let body = &rest[1..end];
    let valid = body.iter().any(char::is_ascii_digit)
        && body.iter().all(|c| c.is_ascii_digit() || *c == ',')
        && body.iter().filter(|c| **c == ',').count() <= 1;
    valid.then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pattern with each mark in `<class:…>`.
    fn marked(text: &str) -> String {
        let cx = ScanContext {
            language: "regex",
            tab_size: 4,
            comments: Default::default(),
            settings: &|_| None,
        };
        let chars: Vec<char> = text.chars().collect();
        let mut state = RegexHighlighter.initial(&cx);
        let mut found = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            let line = Line {
                number,
                text: line,
                start,
            };
            RegexHighlighter
                .scan(&cx, line, &mut state, Some(&mut found))
                .unwrap();
            start += line.text.chars().count() + 1;
        }
        let mut out = String::new();
        let mut at = 0;
        for d in found {
            out.extend(&chars[at..d.range.start]);
            let mark: String = chars[d.range.clone()].iter().collect();
            let ComputedKind::Syntax(class) = d.kind else {
                panic!("{d:?}");
            };
            let class = match class {
                SyntaxClass::Escape => 'e',
                SyntaxClass::Operator => 'o',
                SyntaxClass::Punctuation => 'p',
                SyntaxClass::Parameter => 'a',
                other => panic!("{other:?}"),
            };
            out.push_str(&format!("<{class}:{mark}>"));
            at = d.range.end;
        }
        out.extend(&chars[at..]);
        out
    }

    #[test]
    fn marks_are_told_from_literal_text() {
        assert_eq!(
            marked(r"^\d{3}-[^a-z\]]+|é.$"),
            r"<a:^><e:\d><o:{3}>-<p:[^>a<o:->z<e:\]><p:]><o:+><o:|>é<a:.><a:$>"
        );
        assert_eq!(marked(r"a{b} {,} [.*(]"), "a{b} {,} <p:[>.*(<p:]>");
    }

    #[test]
    fn groups_and_escapes_are_whole() {
        assert_eq!(
            marked(r"(?P<year>x)(?<!y)(?:z)(?i)(?-m:w)(q)"),
            "<p:(?P<year>>x<p:)><p:(?<!>y<p:)><p:(?:>z<p:)><p:(?i><p:)><p:(?-m:>w<p:)><p:(>q<p:)>"
        );
        assert_eq!(
            marked(r"\x41b\x{1F600}\p{Greek}\pL\k<n>\12\"),
            r"<e:\x41>b<e:\x{1F600}><e:\p{Greek}><e:\pL><e:\k<n>><e:\12><e:\>"
        );
        // Cut short anywhere, nothing runs past the end.
        for text in [
            r"\x", r"\p", r"\k<", "(?", "(?P", "(?P<a", "[^", "{", r"\u{",
        ] {
            assert!(!marked(text).is_empty());
        }
    }

    #[test]
    fn a_class_stays_open_across_lines() {
        assert_eq!(marked("[a\n+]+"), "<p:[>a\n+<p:]><o:+>");
    }
}
