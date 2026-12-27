//! Reads a Dockerfile into its instructions, as BuildKit splits it:
//! parser directives, comments, lines joined by the escape character,
//! flags, words and here-documents. It knows no shell.
//!
//! Every range is in bytes of the text.

use std::ops::Range;

use ide_language_api::analysis::{AnalysisBudget, AnalysisError};

/// Most instructions read; the rest of the file is left out.
pub const MAX_INSTRUCTIONS: usize = 5_000;

/// Every instruction there is.
pub const INSTRUCTIONS: [&str; 18] = [
    "ADD",
    "ARG",
    "CMD",
    "COPY",
    "ENTRYPOINT",
    "ENV",
    "EXPOSE",
    "FROM",
    "HEALTHCHECK",
    "LABEL",
    "MAINTAINER",
    "ONBUILD",
    "RUN",
    "SHELL",
    "STOPSIGNAL",
    "USER",
    "VOLUME",
    "WORKDIR",
];

/// `--name=value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub name: String,
    /// All of it.
    pub range: Range<usize>,
    /// What stands after `=`.
    pub value: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// In capitals.
    pub name: String,
    pub keyword: Range<usize>,
    /// To the end of its last line, with its here-documents.
    pub range: Range<usize>,
    /// To the end of the last joined line, without here-documents.
    pub line: Range<usize>,
    pub flags: Vec<Flag>,
    /// The words after the flags, split at blanks outside quotes. One that
    /// goes on in the next line holds the break.
    pub words: Vec<Range<usize>>,
    pub heredocs: Vec<Heredoc>,
    /// The instruction `ONBUILD` keeps for later stands in it.
    pub kept: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heredoc {
    pub word: String,
    /// The text up to the line that ends it.
    pub body: Range<usize>,
    pub closed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct File {
    pub instructions: Vec<Instruction>,
    /// Whole lines, also those between joined lines.
    pub comments: Vec<Range<usize>>,
    /// `# syntax=…` and the others: all of it, name and value.
    pub directives: Vec<(Range<usize>, String, String)>,
    pub escape: char,
    pub truncated: bool,
}

/// A line without its break.
#[derive(Debug, Clone)]
struct Line {
    start: usize,
    end: usize,
}

fn lines(text: &str) -> Vec<Line> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|l| {
            let end = start + l.trim_end_matches(['\n', '\r']).len();
            let line = Line { start, end };
            start += l.len();
            line
        })
        .collect()
}

/// `# name=value`; Docker reads them only above everything else.
pub fn directive(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.trim().strip_prefix('#')?.split_once('=')?;
    let name = name.trim();
    let is_name = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric());
    is_name.then(|| (name, value.trim()))
}

/// The here-documents a line begins, in order: `<<EOF`, `<<-EOF`, `<<"EOF"`.
/// `<<<` is something else.
pub fn heredoc_words(line: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find("<<") {
        let before = rest[..at].chars().next_back();
        rest = &rest[at + 2..];
        if rest.starts_with('<') {
            rest = rest.trim_start_matches('<');
            continue;
        }
        // A file descriptor may stand in front, a word may not.
        if before.is_some_and(|c| !c.is_whitespace() && !c.is_ascii_digit()) {
            continue;
        }
        let tabs = rest.starts_with('-');
        rest = rest.strip_prefix('-').unwrap_or(rest);
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let word: String = match quote {
            Some(q) => match rest[1..].find(q) {
                Some(end) => rest[1..=end].to_owned(),
                None => continue,
            },
            None => rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect(),
        };
        if !word.is_empty() {
            rest = &rest[word.len()..];
            out.push((word, tabs));
        }
    }
    out
}

/// Whether a line of a here-document ends it.
pub fn ends(line: &str, word: &str, tabs: bool) -> bool {
    let line = if tabs {
        line.trim_start_matches('\t')
    } else {
        line
    };
    line == word
}

/// The words of `range` outside quotes. An escaped blank is part of one,
/// and a break after the escape character ends one.
fn words(
    text: &str,
    range: Range<usize>,
    escape: char,
    skip: &[Range<usize>],
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    let mut quote = None;
    let mut chars = text[range.clone()].char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let at = range.start + i;
        if let Some(comment) = skip.iter().find(|s| s.contains(&at)) {
            while chars
                .peek()
                .is_some_and(|(i, _)| range.start + i < comment.end)
            {
                chars.next();
            }
            continue;
        }
        if c == escape && quote != Some('\'') {
            let blank = text[at + c.len_utf8()..range.end]
                .chars()
                .next()
                .is_some_and(|n| matches!(n, '\n' | '\r'))
                || text[at + c.len_utf8()..range.end]
                    .split('\n')
                    .next()
                    .is_some_and(|l| l.trim().is_empty() && !l.is_empty());
            if blank || at + c.len_utf8() == range.end {
                // It joins the next line.
                if let Some(start) = open.take() {
                    out.push(start..at);
                }
                while chars.peek().is_some_and(|(_, c)| *c != '\n') {
                    chars.next();
                }
                continue;
            }
            open.get_or_insert(at);
            chars.next();
            continue;
        }
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c.is_whitespace() => {
                if let Some(start) = open.take() {
                    out.push(start..at);
                }
                continue;
            }
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => {}
        }
        open.get_or_insert(at);
    }
    if let Some(start) = open {
        out.push(start..range.end);
    }
    out
}

pub fn parse(text: &str, budget: &AnalysisBudget) -> Result<File, AnalysisError> {
    let mut file = File {
        escape: '\\',
        ..File::default()
    };
    let lines = lines(text);
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        let Some((name, value)) = directive(&text[line.start..line.end]) else {
            break;
        };
        if name.eq_ignore_ascii_case("escape") && value == "`" {
            file.escape = '`';
        }
        file.directives.push((
            line.start..line.end,
            name.to_ascii_lowercase(),
            value.to_owned(),
        ));
        at += 1;
    }
    while at < lines.len() {
        if at % 256 == 0 {
            budget.check()?;
        }
        let first = &lines[at];
        let body = &text[first.start..first.end];
        let trimmed = body.trim_start();
        if trimmed.is_empty() {
            at += 1;
            continue;
        }
        let start = first.start + (body.len() - trimmed.len());
        if trimmed.starts_with('#') {
            file.comments.push(start..first.end);
            at += 1;
            continue;
        }
        if file.instructions.len() == MAX_INSTRUCTIONS {
            file.truncated = true;
            break;
        }
        // Join lines; comments and empty lines between them do not end it.
        let mut skip = Vec::new();
        let mut last = at;
        let joins = |l: &Line| text[l.start..l.end].trim_end().ends_with(file.escape);
        let mut open = joins(first);
        while open {
            let Some(next) = lines.get(last + 1) else {
                break;
            };
            last += 1;
            let body = text[next.start..next.end].trim();
            if body.starts_with('#') {
                skip.push(next.start..next.end);
            } else if !body.is_empty() {
                open = joins(next);
            }
        }
        file.comments.extend(skip.iter().cloned());
        let end = lines[last].end;
        let mut one = instruction(text, start..end, file.escape, &skip);
        at = last + 1;
        let takes = |n: &str| matches!(n, "RUN" | "COPY" | "ADD");
        let inner = one.kept.then(|| one.words.first()).flatten();
        if takes(&one.name) || inner.is_some_and(|w| takes(&text[w.clone()].to_ascii_uppercase())) {
            for (word, tabs) in heredoc_words(&text[start..end]) {
                let from = lines.get(at).map_or(text.len(), |l| l.start);
                let mut closed = false;
                let mut to = from;
                while let Some(line) = lines.get(at) {
                    if at % 256 == 0 {
                        budget.check()?;
                    }
                    at += 1;
                    to = line.end;
                    if ends(&text[line.start..line.end], &word, tabs) {
                        closed = true;
                        to = line.start;
                        one.range.end = line.end;
                        break;
                    }
                    one.range.end = line.end;
                }
                one.heredocs.push(Heredoc {
                    word,
                    body: from..to.max(from),
                    closed,
                });
            }
        }
        file.instructions.push(one);
    }
    Ok(file)
}

fn instruction(
    text: &str,
    range: Range<usize>,
    escape: char,
    skip: &[Range<usize>],
) -> Instruction {
    let head = &text[range.clone()];
    let len = head
        .find(|c: char| c.is_whitespace() || c == escape)
        .unwrap_or(head.len());
    // A line that starts with the escape character has no name at all.
    let keyword = range.start..range.start + len;
    let mut words = words(text, keyword.end..range.end, escape, skip);
    let mut flags = Vec::new();
    while let Some(word) = words.first() {
        let Some(rest) = text[word.clone()].strip_prefix("--") else {
            break;
        };
        let name = rest.split('=').next().unwrap_or_default();
        let value = match rest.find('=') {
            Some(i) => word.start + 2 + i + 1,
            None => word.end,
        };
        flags.push(Flag {
            name: name.to_owned(),
            range: word.clone(),
            value: value..word.end,
        });
        words.remove(0);
    }
    let name = text[keyword.clone()].to_ascii_uppercase();
    Instruction {
        kept: name == "ONBUILD",
        name,
        keyword,
        line: range.clone(),
        range,
        flags,
        words,
        heredocs: Vec::new(),
    }
}
