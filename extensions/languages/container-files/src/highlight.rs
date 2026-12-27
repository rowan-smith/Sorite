//! Colours for Dockerfiles, a line at a time: comments, directives,
//! instructions, flags, texts in quotes and variables. The shell of a
//! `RUN` gets no colours of its own beyond texts and variables.
//!
//! State between lines: the escape character, whether directives can
//! still come, the instruction that goes on, and the here-documents that
//! are open.

use std::ops::Range;

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, SyntaxClass,
    Unresolved,
};

use crate::parse::{INSTRUCTIONS, directive, ends, heredoc_words};
use crate::stages::variables;

pub const ID: &str = "sorite.container-files/highlight";

const SAMPLE: &str = "# syntax=docker/dockerfile:1\nFROM rust:1.90 AS build\nARG PROFILE=release\nRUN cargo build --profile \"$PROFILE\"\n\nFROM scratch\nCOPY --from=build /app /app\nCMD [\"/app\"]";

#[derive(Debug, Default, Clone, Copy)]
pub struct Highlighter;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    /// Something other than a directive came.
    past_directives: bool,
    backtick: bool,
    /// The instruction the line before goes on with: its place in
    /// [`INSTRUCTIONS`] and one, or 0.
    open: u8,
    /// Here-documents that begin after the last joined line, or are open.
    heredocs: Vec<(String, bool)>,
}

impl State {
    fn read(bytes: &[u8]) -> Option<Self> {
        let Some((flags, rest)) = bytes.split_first() else {
            return Some(Self::default());
        };
        let (open, mut rest) = rest.split_first()?;
        let mut heredocs = Vec::new();
        while let [tabs, len, tail @ ..] = rest {
            let (word, tail) = tail.split_at_checked(usize::from(*len))?;
            heredocs.push((String::from_utf8(word.to_vec()).ok()?, *tabs == 1));
            rest = tail;
        }
        Some(Self {
            past_directives: flags & 1 != 0,
            backtick: flags & 2 != 0,
            open: *open,
            heredocs,
        })
    }

    fn write(&self) -> Result<ScanState, Unresolved> {
        if *self == Self::default() {
            return Ok(ScanState::default());
        }
        let mut bytes = vec![
            u8::from(self.past_directives) | u8::from(self.backtick) << 1,
            self.open,
        ];
        for (word, tabs) in &self.heredocs {
            bytes.push(u8::from(*tabs));
            bytes.push(u8::try_from(word.len()).map_err(|_| Unresolved)?);
            bytes.extend_from_slice(word.as_bytes());
        }
        ScanState::new(bytes)
    }
}

impl ScanProvider for Highlighter {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        language == "dockerfile"
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("dockerfile", SAMPLE))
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
        let mut now = State::read(state.bytes()).ok_or(Unresolved)?;
        let marks = scan(line.text.trim_end_matches(['\n', '\r']), &mut now);
        *state = now.write()?;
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

fn scan(text: &str, state: &mut State) -> Marks {
    let start = text.len() - text.trim_start().len();
    let trimmed = text.trim();
    // A here-document runs until its word, once the line it began in ends.
    if state.open == 0
        && let Some((word, tabs)) = state.heredocs.first()
    {
        if ends(text, word, *tabs) {
            state.heredocs.remove(0);
            return vec![(start..text.len(), SyntaxClass::Directive)];
        }
        return vec![(0..text.len(), SyntaxClass::String)];
    }
    if !state.past_directives {
        if let Some((name, value)) = directive(text) {
            state.backtick |= name.eq_ignore_ascii_case("escape") && value == "`";
            return vec![(start..start + trimmed.len(), SyntaxClass::Directive)];
        }
        state.past_directives = true;
    }
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('#') {
        return vec![(start..start + trimmed.len(), SyntaxClass::Comment)];
    }
    let escape = if state.backtick { '`' } else { '\\' };
    let mut marks = Marks::new();
    let mut at = start;
    let mut name = usize::from(state.open)
        .checked_sub(1)
        .and_then(|i| INSTRUCTIONS.get(i).copied())
        .unwrap_or_default();
    if state.open == 0 {
        name = "";
        // `ONBUILD` keeps another instruction.
        loop {
            let len = text[at..]
                .find(char::is_whitespace)
                .unwrap_or(text.len() - at);
            let upper = text[at..at + len].to_ascii_uppercase();
            let Some(known) = INSTRUCTIONS.iter().find(|i| **i == upper) else {
                break;
            };
            marks.push((at..at + len, SyntaxClass::Keyword));
            name = known;
            at += len;
            at += text[at..].len() - text[at..].trim_start().len();
            if name != "ONBUILD" || at == text.len() {
                break;
            }
        }
    }
    let end = start + trimmed.len();
    let joins = trimmed.ends_with(escape);
    let body = if joins { end - escape.len_utf8() } else { end };
    if at < body {
        words(text, at..body, name, state.open == 0, escape, &mut marks);
    }
    if joins {
        marks.push((body.max(at)..end, SyntaxClass::Operator));
    }
    if matches!(name, "RUN" | "COPY" | "ADD") {
        state.heredocs.extend(heredoc_words(trimmed));
    }
    state.open = if joins {
        let index = INSTRUCTIONS.iter().position(|i| *i == name);
        // An unknown word goes on as well; it has no words to colour.
        index.map_or(u8::MAX, |i| u8::try_from(i + 1).unwrap_or(u8::MAX))
    } else {
        0
    };
    marks.retain(|(r, _)| !r.is_empty());
    marks
}

fn words(text: &str, range: Range<usize>, name: &str, first: bool, escape: char, out: &mut Marks) {
    let mut at = range.start;
    let mut flags = first;
    let mut count = 0;
    while at < range.end {
        let c = text[at..range.end].chars().next().unwrap_or(' ');
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        let len = word_len(&text[at..range.end], escape);
        let word = &text[at..at + len];
        let mut from = at;
        if flags && word.starts_with("--") {
            let name_len = word.find('=').map_or(len, |i| i + 1);
            out.push((at..at + name_len, SyntaxClass::Parameter));
            from = at + name_len;
        } else {
            flags = false;
            let keyword = match name {
                "FROM" => count == 1 && word.eq_ignore_ascii_case("as"),
                "HEALTHCHECK" => {
                    count == 0 && ["CMD", "NONE"].iter().any(|k| word.eq_ignore_ascii_case(k))
                }
                _ => false,
            };
            if keyword {
                out.push((at..at + len, SyntaxClass::Keyword));
                from = at + len;
            } else if matches!(name, "ENV" | "ARG" | "LABEL")
                && let Some(i) = word.find('=').filter(|_| !word.starts_with(['"', '\'']))
            {
                out.push((at..at + i, SyntaxClass::Name));
                out.push((at + i..at + i + 1, SyntaxClass::Operator));
                from = at + i + 1;
            }
            count += 1;
        }
        text_of_word(text, from..at + len, escape, out);
        at += len;
    }
}

/// To the next blank outside quotes.
fn word_len(text: &str, escape: char) -> usize {
    let mut quote = None;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == escape && quote != Some('\'') {
            chars.next();
            continue;
        }
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c.is_whitespace() => return i,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => {}
        }
    }
    text.len()
}

/// Texts in quotes and the variables in and outside them.
fn text_of_word(text: &str, range: Range<usize>, escape: char, out: &mut Marks) {
    let used = variables(text, range.clone(), escape);
    let mut at = range.start;
    let mut quote: Option<(char, usize)> = None;
    let mut spans: Marks = Vec::new();
    while at < range.end {
        let c = text[at..range.end].chars().next().unwrap_or(' ');
        let next = at + c.len_utf8();
        match quote {
            Some((q, from)) if c == q => {
                spans.push((from..next, SyntaxClass::String));
                quote = None;
            }
            _ if c == escape && !matches!(quote, Some(('\'', _))) => {
                at = next
                    + text[next..range.end]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf8);
                continue;
            }
            None if matches!(c, '"' | '\'') => quote = Some((c, at)),
            None if matches!(c, '[' | ']' | ',') => {
                spans.push((at..next, SyntaxClass::Punctuation));
            }
            _ => {}
        }
        at = next;
    }
    if let Some((_, from)) = quote {
        spans.push((from..range.end, SyntaxClass::String));
    }
    // A variable cuts the text it stands in.
    let mut used = used.into_iter().peekable();
    let mut mine = Marks::new();
    for (span, class) in spans {
        let mut from = span.start;
        while let Some(v) = used.next_if(|v| v.start < span.end) {
            if v.start >= from {
                if from < v.start {
                    mine.push((from..v.start, class));
                }
                mine.push((v.clone(), SyntaxClass::Parameter));
                from = v.end;
            } else {
                mine.push((v, SyntaxClass::Parameter));
            }
        }
        mine.push((from..span.end, class));
    }
    mine.extend(used.map(|v| (v, SyntaxClass::Parameter)));
    mine.sort_by_key(|(r, _)| r.start);
    out.extend(mine);
}
