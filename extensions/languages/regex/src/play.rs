//! The Regex Playground's engine (P4E-009): a pattern tried on a text with
//! the `regex` crate itself, so that what is shown is what a Rust program
//! gets. Everything is bounded: the length of pattern and text, the size
//! of the compiled pattern for the length of the text, the matches kept,
//! and the time between two matches. Pure functions; nothing is read,
//! kept or logged.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use regex_syntax::ast::{self, Ast};

/// The engine, for people. A test holds it to the version in use.
pub const ENGINE: &str = "Rust regex 1.13";
/// Longest pattern, in bytes.
pub const MAX_PATTERN: usize = 16 * 1024;
/// Longest text, in bytes.
pub const MAX_TEXT: usize = 64 * 1024;
/// Most matches that are kept.
pub const MAX_MATCHES: usize = 1000;
/// Most parts of an explanation.
pub const MAX_PARTS: usize = 500;
/// Longest text that a replacement makes, in bytes.
pub const MAX_REPLACED: usize = 1024 * 1024;
/// No further match is looked for after this.
pub const TIME: Duration = Duration::from_secs(2);
/// The engine's own limit for a compiled pattern.
const PROGRAM: usize = 10 * 1024 * 1024;
/// Compiled bytes times bytes of text. One search takes time in proportion
/// to this at worst: about six seconds on the machine it was measured on.
const WORK: usize = 64 * 1024 * 1024 * 1024;

/// How the pattern is read, as the flags of the engine say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flags {
    /// `i`
    pub ignore_case: bool,
    /// `m`: `^` and `$` at each line.
    pub multi_line: bool,
    /// `s`: `.` takes line ends too.
    pub dot_all: bool,
    /// `x`: blanks and comments in the pattern.
    pub extended: bool,
    /// `u`, on at first: `\w`, `\d`, `\s` and `\b` of all scripts.
    pub unicode: bool,
}

impl Default for Flags {
    fn default() -> Self {
        Self {
            ignore_case: false,
            multi_line: false,
            dot_all: false,
            extended: false,
            unicode: true,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    pub pattern: String,
    pub flags: Flags,
    pub text: Arc<str>,
    /// What a match becomes: `$1`, `${name}`.
    pub replacement: Option<String>,
    /// Each line of the text is a text of its own.
    pub by_line: bool,
}

/// Not its text, which can be anything.
impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Question")
            .field("flags", &self.flags)
            .field("bytes", &self.text.len())
            .finish_non_exhaustive()
    }
}

/// What is wrong with a pattern, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    /// Bytes of the pattern.
    pub range: Range<usize>,
    pub what: String,
}

impl Mistake {
    fn whole(pattern: &str, what: impl Into<String>) -> Self {
        Self {
            range: 0..pattern.len(),
            what: what.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Bytes of the text.
    pub range: Range<usize>,
    /// The groups from the first on; one that took no part is `None`.
    pub groups: Vec<Option<Range<usize>>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    /// The names of the groups from the first on.
    pub names: Vec<Option<String>>,
    pub found: Vec<Found>,
    /// Why there may be more.
    pub stopped: Option<String>,
    /// The text with its matches replaced.
    pub replaced: Option<Result<String, String>>,
    /// Of each line, whether it matches, when asked by line.
    pub lines: Vec<(Range<usize>, bool)>,
    pub parts: Vec<Part>,
    pub notes: Vec<Note>,
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("found", &self.found.len())
            .field("stopped", &self.stopped)
            .finish_non_exhaustive()
    }
}

/// A part of the pattern in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub depth: usize,
    /// Bytes of the pattern.
    pub range: Range<usize>,
    pub says: String,
}

/// Something that another engine does otherwise, or that is slow there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub range: Range<usize>,
    pub says: String,
}

/// Try the pattern on the text. Never on the window's thread.
///
/// # Errors
///
/// What is wrong with the pattern, or what is too much.
pub fn run(q: &Question, cancelled: &dyn Fn() -> bool) -> Result<Answer, Mistake> {
    let whole = |what: String| Mistake::whole(&q.pattern, what);
    if q.pattern.len() > MAX_PATTERN {
        let most = MAX_PATTERN / 1024;
        return Err(whole(format!("The pattern is longer than {most} KiB.")));
    }
    if q.text.len() > MAX_TEXT {
        let most = MAX_TEXT / 1024;
        return Err(whole(format!("The text is longer than {most} KiB.")));
    }
    let tree = parse(&q.pattern, q.flags)?;
    let program = PROGRAM.min(WORK / q.text.len().max(1));
    let engine = regex::RegexBuilder::new(&q.pattern)
        .case_insensitive(q.flags.ignore_case)
        .multi_line(q.flags.multi_line)
        .dot_matches_new_line(q.flags.dot_all)
        .ignore_whitespace(q.flags.extended)
        .unicode(q.flags.unicode)
        .nest_limit(super::NEST_LIMIT)
        .size_limit(program)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(most) if most < PROGRAM => {
                whole("The pattern is too large for this much text. Try less text.".to_owned())
            }
            regex::Error::CompiledTooBig(_) => {
                whole("The pattern is too large for the engine.".to_owned())
            }
            e => whole(e.to_string()),
        })?;
    let mut answer = Answer {
        names: engine
            .capture_names()
            .skip(1)
            .map(|n| n.map(str::to_owned))
            .collect(),
        found: Vec::new(),
        stopped: None,
        replaced: None,
        lines: Vec::new(),
        parts: explain(&tree),
        notes: notes(&tree, q.flags),
    };
    let mut replaced = q.replacement.as_ref().map(|_| Ok(String::new()));
    let end = Instant::now() + TIME;
    let texts: Vec<Range<usize>> = if q.by_line {
        let mut at = 0;
        let lines = q.text.split_inclusive('\n').map(|line| {
            let start = at;
            at += line.len();
            start..start + line.trim_end_matches(['\n', '\r']).len()
        });
        lines.collect()
    } else {
        std::iter::once(0..q.text.len()).collect()
    };
    let mut copied = 0;
    'texts: for range in texts {
        let text = &q.text[range.clone()];
        let moved = |m: regex::Match<'_>| m.start() + range.start..m.end() + range.start;
        let before = answer.found.len();
        for m in engine.captures_iter(text) {
            if cancelled() {
                return Err(whole("Stopped.".to_owned()));
            }
            if answer.found.len() >= MAX_MATCHES {
                answer.stopped = Some(format!("Only the first {MAX_MATCHES} matches are shown."));
                break 'texts;
            }
            let Some(all) = m.get(0).map(&moved) else {
                continue;
            };
            if let (Some(Ok(out)), Some(by)) = (&mut replaced, &q.replacement) {
                out.push_str(&q.text[copied..all.start]);
                m.expand(by, out);
                copied = all.end;
                if out.len() > MAX_REPLACED {
                    replaced = Some(Err("The result is longer than 1 MiB.".to_owned()));
                }
            }
            let groups = m.iter().skip(1).map(|g| g.map(&moved));
            answer.found.push(Found {
                range: all,
                groups: groups.collect(),
            });
            if Instant::now() > end {
                let n = TIME.as_secs();
                answer.stopped = Some(format!("Stopped after {n} seconds: there may be more."));
                break 'texts;
            }
        }
        if q.by_line {
            let any = answer.found.len() > before;
            answer.lines.push((range, any));
        }
    }
    if let Some(Ok(out)) = &mut replaced {
        out.push_str(&q.text[copied..]);
    }
    // Half of a replacement would look like all of it.
    answer.replaced = match (&answer.stopped, replaced) {
        (Some(why), Some(_)) => Some(Err(why.clone())),
        (_, replaced) => replaced,
    };
    Ok(answer)
}

fn parse(pattern: &str, flags: Flags) -> Result<Ast, Mistake> {
    let mistake = |span: &ast::Span, what: String| {
        let start = span.start.offset.min(pattern.len());
        Mistake {
            range: start..span.end.offset.clamp(start, pattern.len()),
            what,
        }
    };
    let tree = ast::parse::ParserBuilder::new()
        .nest_limit(super::NEST_LIMIT)
        .ignore_whitespace(flags.extended)
        .build()
        .parse(pattern)
        .map_err(|e| mistake(e.span(), e.kind().to_string()))?;
    regex_syntax::hir::translate::TranslatorBuilder::new()
        .unicode(flags.unicode)
        .case_insensitive(flags.ignore_case)
        .build()
        .translate(pattern, &tree)
        .map_err(|e| mistake(e.span(), e.kind().to_string()))?;
    Ok(tree)
}

/// The pattern part by part, in its order.
fn explain(tree: &Ast) -> Vec<Part> {
    let mut parts = Vec::new();
    part(tree, 0, &mut parts);
    parts
}

fn range(span: &ast::Span) -> Range<usize> {
    span.start.offset..span.end.offset
}

fn say(parts: &mut Vec<Part>, depth: usize, span: &ast::Span, says: impl Into<String>) {
    if parts.len() < MAX_PARTS {
        parts.push(Part {
            depth,
            range: range(span),
            says: says.into(),
        });
    }
}

fn part(tree: &Ast, depth: usize, out: &mut Vec<Part>) {
    match tree {
        Ast::Empty(_) => {}
        Ast::Flags(f) => say(
            out,
            depth,
            &f.span,
            format!("From here on: {}", of_flags(&f.flags)),
        ),
        Ast::Literal(l) => say(out, depth, &l.span, format!("The character {:?}", l.c)),
        Ast::Dot(span) => say(out, depth, span, "Any character but a line end"),
        Ast::Assertion(a) => say(out, depth, &a.span, of_assertion(&a.kind)),
        Ast::ClassUnicode(c) => {
            let not = if c.is_negated() { "not " } else { "" };
            say(
                out,
                depth,
                &c.span,
                format!("A character {not}in the class {}", of_unicode(c)),
            );
        }
        Ast::ClassPerl(c) => {
            let text = of_perl(c);
            say(out, depth, &c.span, capital(&text));
        }
        Ast::ClassBracketed(c) => {
            let not = if c.negated { "any but " } else { "" };
            let items = of_set(&c.kind);
            say(out, depth, &c.span, format!("One character: {not}{items}"));
        }
        Ast::Repetition(r) => {
            say(out, depth, &r.span, of_repetition(r));
            part(&r.ast, depth + 1, out);
        }
        Ast::Group(g) => {
            let text = match &g.kind {
                ast::GroupKind::CaptureIndex(n) => format!("Group {n}"),
                ast::GroupKind::CaptureName { name, .. } => {
                    format!("Group {}, named {}", name.index, name.name)
                }
                ast::GroupKind::NonCapturing(f) if f.items.is_empty() => {
                    "Together, without a group".to_owned()
                }
                ast::GroupKind::NonCapturing(f) => {
                    format!("Together, without a group: {}", of_flags(f))
                }
            };
            say(out, depth, &g.span, text);
            part(&g.ast, depth + 1, out);
        }
        Ast::Alternation(a) => {
            say(out, depth, &a.span, "The first of these that fits");
            for one in &a.asts {
                match one {
                    Ast::Concat(c) => {
                        say(out, depth + 1, &c.span, "In this order");
                        part(one, depth + 2, out);
                    }
                    Ast::Empty(span) => say(out, depth + 1, span, "Nothing"),
                    _ => part(one, depth + 1, out),
                }
            }
        }
        Ast::Concat(c) => {
            // Plain characters stand together as one text.
            let mut text: Option<(String, ast::Span)> = None;
            for one in &c.asts {
                if let Ast::Literal(l) = one {
                    match &mut text {
                        Some((t, span)) => {
                            t.push(l.c);
                            span.end = l.span.end;
                        }
                        None => text = Some((l.c.to_string(), l.span)),
                    }
                    continue;
                }
                written(text.take(), depth, out);
                part(one, depth, out);
            }
            written(text, depth, out);
        }
    }
}

fn written(text: Option<(String, ast::Span)>, depth: usize, out: &mut Vec<Part>) {
    if let Some((text, span)) = text {
        let one = text.chars().count() == 1;
        let what = if one { "The character" } else { "The text" };
        say(out, depth, &span, format!("{what} {text:?}"));
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(chars).collect()
}

fn of_flags(flags: &ast::Flags) -> String {
    let mut on = true;
    let mut said = Vec::new();
    for item in &flags.items {
        let what = match item.kind {
            ast::FlagsItemKind::Negation => {
                on = false;
                continue;
            }
            ast::FlagsItemKind::Flag(f) => match f {
                ast::Flag::CaseInsensitive => "upper and lower case are the same",
                ast::Flag::MultiLine => "^ and $ at each line",
                ast::Flag::DotMatchesNewLine => "a dot takes line ends too",
                ast::Flag::SwapGreed => "as few as possible at first",
                ast::Flag::Unicode => "classes of all scripts",
                ast::Flag::CRLF => "\\r\\n is a line end",
                ast::Flag::IgnoreWhitespace => "blanks and comments do not count",
            },
        };
        said.push(if on {
            what.to_owned()
        } else {
            format!("not: {what}")
        });
    }
    said.join(", ")
}

fn of_assertion(kind: &ast::AssertionKind) -> &'static str {
    use ast::AssertionKind as K;
    match kind {
        K::StartLine => "The start of the text, or of a line with m",
        K::EndLine => "The end of the text, or of a line with m",
        K::StartText => "The start of the text",
        K::EndText => "The end of the text",
        K::WordBoundary => "The edge of a word",
        K::NotWordBoundary => "Not the edge of a word",
        K::WordBoundaryStart | K::WordBoundaryStartAngle => "The start of a word",
        K::WordBoundaryEnd | K::WordBoundaryEndAngle => "The end of a word",
        K::WordBoundaryStartHalf => "No word character before",
        K::WordBoundaryEndHalf => "No word character after",
    }
}

fn of_perl(c: &ast::ClassPerl) -> String {
    let (one, none) = match c.kind {
        ast::ClassPerlKind::Digit => ("a digit", "anything but a digit"),
        ast::ClassPerlKind::Space => ("a blank or line end", "anything but a blank or line end"),
        ast::ClassPerlKind::Word => (
            "a letter, digit or underscore",
            "anything but a letter, digit or underscore",
        ),
    };
    if c.negated { none } else { one }.to_owned()
}

fn of_unicode(c: &ast::ClassUnicode) -> String {
    match &c.kind {
        ast::ClassUnicodeKind::OneLetter(l) => l.to_string(),
        ast::ClassUnicodeKind::Named(n) => n.clone(),
        ast::ClassUnicodeKind::NamedValue { name, value, .. } => format!("{name}={value}"),
    }
}

fn of_set(set: &ast::ClassSet) -> String {
    match set {
        ast::ClassSet::Item(item) => of_item(item),
        ast::ClassSet::BinaryOp(op) => {
            let how = match op.kind {
                ast::ClassSetBinaryOpKind::Intersection => "that is also",
                ast::ClassSetBinaryOpKind::Difference => "but not",
                ast::ClassSetBinaryOpKind::SymmetricDifference => "or, but not both,",
            };
            format!("{} {how} {}", of_set(&op.lhs), of_set(&op.rhs))
        }
    }
}

fn of_item(item: &ast::ClassSetItem) -> String {
    match item {
        ast::ClassSetItem::Empty(_) => "nothing".to_owned(),
        ast::ClassSetItem::Literal(l) => format!("{:?}", l.c),
        ast::ClassSetItem::Range(r) => format!("{:?} to {:?}", r.start.c, r.end.c),
        ast::ClassSetItem::Ascii(a) => {
            let not = if a.negated { "not " } else { "" };
            format!("{not}of {:?}", a.kind).to_lowercase()
        }
        ast::ClassSetItem::Unicode(c) => {
            let not = if c.is_negated() { "not " } else { "" };
            format!("{not}in the class {}", of_unicode(c))
        }
        ast::ClassSetItem::Perl(c) => of_perl(c),
        ast::ClassSetItem::Bracketed(b) => {
            let not = if b.negated { "not " } else { "" };
            format!("{not}({})", of_set(&b.kind))
        }
        ast::ClassSetItem::Union(u) => {
            let items: Vec<_> = u.items.iter().map(of_item).collect();
            items.join(", ")
        }
    }
}

fn of_repetition(r: &ast::Repetition) -> String {
    use ast::{RepetitionKind as K, RepetitionRange as R};
    let count = match &r.op.kind {
        K::ZeroOrOne => "Once or not at all".to_owned(),
        K::ZeroOrMore => "Any number of times, also none".to_owned(),
        K::OneOrMore => "Once or more".to_owned(),
        K::Range(R::Exactly(1)) => "Once".to_owned(),
        K::Range(R::Exactly(n)) => format!("{n} times"),
        K::Range(R::AtLeast(n)) => format!("{n} times or more"),
        K::Range(R::Bounded(a, b)) => format!("{a} to {b} times"),
    };
    if r.greedy {
        count
    } else {
        format!("{count}, as few as possible")
    }
}

/// What other engines do otherwise with this pattern, for a person who
/// takes it from one language to another.
fn notes(tree: &Ast, flags: Flags) -> Vec<Note> {
    let mut all = Vec::new();
    note(tree, flags, &mut all);
    // Each is said once, at its first place.
    let mut said: Vec<Note> = Vec::new();
    for n in all {
        if !said.iter().any(|s| s.says == n.says) {
            said.push(n);
        }
    }
    said
}

fn note(tree: &Ast, flags: Flags, out: &mut Vec<Note>) {
    let mut add = |span: &ast::Span, says: &str| {
        out.push(Note {
            range: range(span),
            says: says.to_owned(),
        });
    };
    let perl = |kind: &ast::ClassPerlKind| match kind {
        ast::ClassPerlKind::Digit => {
            "\\d takes the digits of all scripts here. In JavaScript and Java it takes 0 to 9 only."
        }
        ast::ClassPerlKind::Word => {
            "\\w takes the letters of all scripts here. In JavaScript and Java it takes a to z, \
             A to Z, 0 to 9 and _ only."
        }
        ast::ClassPerlKind::Space => {
            "\\s takes the blanks of all scripts here. In Java it takes those of ASCII only."
        }
    };
    match tree {
        Ast::ClassPerl(c) if flags.unicode => add(&c.span, perl(&c.kind)),
        Ast::ClassBracketed(c) if flags.unicode => {
            let mut inner = Vec::new();
            perls(&c.kind, &mut inner);
            for p in inner {
                add(&p.span, perl(&p.kind));
            }
        }
        Ast::Dot(span) if !flags.dot_all => add(
            span,
            "A dot takes \\r here. In JavaScript and Java it does not.",
        ),
        Ast::Assertion(a) if a.kind == ast::AssertionKind::EndLine && !flags.multi_line => add(
            &a.span,
            "$ is the very end here, as in JavaScript. In Python, Java and .NET it is also before \
             a last line end.",
        ),
        Ast::Group(g) => {
            if let ast::GroupKind::CaptureName {
                starts_with_p: true,
                ..
            } = &g.kind
            {
                add(
                    &g.span,
                    "(?P<name>…) is not known in JavaScript, Java and .NET. They take (?<name>…).",
                );
            }
            note(&g.ast, flags, out);
        }
        Ast::Repetition(r) => {
            if endless(&r.op.kind) && repeats_inside(&r.ast) {
                add(
                    &r.span,
                    "A repetition in a repetition. This engine takes it in its stride, but the \
                     ones of JavaScript, Python, Java and .NET can take a time that doubles with \
                     each character.",
                );
            }
            note(&r.ast, flags, out);
        }
        Ast::Alternation(a) => a.asts.iter().for_each(|one| note(one, flags, out)),
        Ast::Concat(c) => c.asts.iter().for_each(|one| note(one, flags, out)),
        _ => {}
    }
}

fn perls<'a>(set: &'a ast::ClassSet, out: &mut Vec<&'a ast::ClassPerl>) {
    match set {
        ast::ClassSet::Item(item) => perls_of(item, out),
        ast::ClassSet::BinaryOp(op) => {
            perls(&op.lhs, out);
            perls(&op.rhs, out);
        }
    }
}

fn perls_of<'a>(item: &'a ast::ClassSetItem, out: &mut Vec<&'a ast::ClassPerl>) {
    match item {
        ast::ClassSetItem::Perl(p) => out.push(p),
        ast::ClassSetItem::Bracketed(b) => perls(&b.kind, out),
        ast::ClassSetItem::Union(u) => u.items.iter().for_each(|i| perls_of(i, out)),
        _ => {}
    }
}

fn endless(kind: &ast::RepetitionKind) -> bool {
    use ast::{RepetitionKind as K, RepetitionRange as R};
    matches!(kind, K::ZeroOrMore | K::OneOrMore | K::Range(R::AtLeast(_)))
}

/// Whether what is repeated can be cut into repetitions in more than one
/// way: an endless one in it, with nothing beside it that must be there.
fn repeats_inside(tree: &Ast) -> bool {
    match tree {
        Ast::Group(g) => repeats_inside(&g.ast),
        Ast::Repetition(r) => endless(&r.op.kind) || repeats_inside(&r.ast),
        Ast::Alternation(a) => a.asts.iter().any(repeats_inside),
        Ast::Concat(c) => {
            let (can, must): (Vec<_>, Vec<_>) = c.asts.iter().partition(|one| may_be_empty(one));
            match must.as_slice() {
                [] => can.iter().any(|one| repeats_inside(one)),
                [one] => repeats_inside(one),
                _ => false,
            }
        }
        _ => false,
    }
}

fn may_be_empty(tree: &Ast) -> bool {
    use ast::{RepetitionKind as K, RepetitionRange as R};
    match tree {
        Ast::Empty(_) | Ast::Flags(_) | Ast::Assertion(_) => true,
        Ast::Group(g) => may_be_empty(&g.ast),
        Ast::Alternation(a) => a.asts.iter().any(may_be_empty),
        Ast::Concat(c) => c.asts.iter().all(may_be_empty),
        Ast::Repetition(r) => match &r.op.kind {
            K::ZeroOrOne | K::ZeroOrMore => true,
            K::Range(R::Exactly(0) | R::AtLeast(0) | R::Bounded(0, _)) => true,
            _ => may_be_empty(&r.ast),
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(pattern: &str, text: &str) -> Question {
        Question {
            pattern: pattern.to_owned(),
            flags: Flags::default(),
            text: text.into(),
            replacement: None,
            by_line: false,
        }
    }

    fn go(q: &Question) -> Answer {
        run(q, &|| false).unwrap()
    }

    #[test]
    fn the_engine_is_named_as_it_is() {
        // Git on Windows may check it out with CRLF.
        let lock = include_str!("../../../../Cargo.lock").replace('\r', "");
        let (major_minor, _) = lock
            .split_once("name = \"regex\"\nversion = \"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .and_then(|(version, _)| version.rsplit_once('.'))
            .unwrap();
        assert_eq!(ENGINE, format!("Rust regex {major_minor}"));
    }

    #[test]
    fn matches_groups_and_replacements_are_the_engines() {
        let mut q = ask(r"(?<user>\w+)@(\w+)(\.org)?", "é@b.org, no, c@d");
        q.replacement = Some("${2}:$user".into());
        let a = go(&q);
        assert_eq!(a.names, [Some("user".to_owned()), None, None]);
        assert_eq!(a.found.len(), 2);
        assert_eq!(a.found[0].range, 0..8);
        assert_eq!(a.found[0].groups, [Some(0..2), Some(3..4), Some(4..8)]);
        assert_eq!(a.found[1].groups[2], None, "took no part");
        let whole = regex::Regex::new(&q.pattern).unwrap();
        let by = q.replacement.as_deref().unwrap();
        assert_eq!(a.replaced, Some(Ok(whole.replace_all(&q.text, by).into())));
    }

    #[test]
    fn flags_change_what_matches() {
        let mut q = ask("^b.$", "a\nB\n");
        assert!(go(&q).found.is_empty());
        q.flags.ignore_case = true;
        q.flags.multi_line = true;
        assert!(go(&q).found.is_empty());
        q.flags.dot_all = true;
        assert_eq!(go(&q).found[0].range, 2..4);
        let mut q = ask("a  b # said", "ab");
        q.flags.extended = true;
        assert_eq!(go(&q).found.len(), 1);
        let mut q = ask(r"\d", "٣");
        assert_eq!(go(&q).found.len(), 1);
        q.flags.unicode = false;
        assert!(go(&q).found.is_empty());
    }

    #[test]
    fn each_line_can_be_a_case() {
        let mut q = ask(r"^\d+$", "12\r\nx1\n\n7");
        q.by_line = true;
        q.replacement = Some("n".into());
        let a = go(&q);
        let said: Vec<_> = a
            .lines
            .iter()
            .map(|(r, m)| (&q.text[r.clone()], *m))
            .collect();
        assert_eq!(
            said,
            [("12", true), ("x1", false), ("", false), ("7", true)]
        );
        assert_eq!(a.replaced, Some(Ok("n\r\nx1\n\nn".into())));
    }

    #[test]
    fn a_mistake_has_its_place() {
        let e = |p: &str| run(&ask(p, ""), &|| false).unwrap_err();
        assert_eq!(e("a(b").range, 1..2);
        assert_eq!(e(r"x\p{No}y\p{NotAClass}").range, 8..21);
        assert!(e("(?=x)").what.contains("look-around"));
    }

    #[test]
    fn nothing_runs_away() {
        // Exponential where an engine goes back.
        let text = format!("{}b", "a".repeat(5_000));
        let start = Instant::now();
        assert!(go(&ask("^(a+)+$", &text)).found.is_empty());
        assert!(start.elapsed() < Duration::from_secs(20));
        let a = go(&ask("", &"x".repeat(MAX_TEXT)));
        assert_eq!(a.found.len(), MAX_MATCHES);
        assert!(a.stopped.is_some());
        let mut q = ask("x", &"x".repeat(900));
        q.replacement = Some("y".repeat(10_000));
        assert!(matches!(go(&q).replaced, Some(Err(_))));
        let too = |p: &str, t: &str| run(&ask(p, t), &|| false).unwrap_err().what;
        assert!(too("x", &"x".repeat(MAX_TEXT + 1)).contains("text is longer"));
        assert!(too(&"x".repeat(MAX_PATTERN + 1), "").contains("pattern is longer"));
        assert!(too(r"\w{400}", &"x".repeat(MAX_TEXT)).contains("Try less text"));
        assert!(too(r"(\w{300}){300}", "").contains("too large for the engine"));
        let stopped = run(&ask("x", "x"), &|| true).unwrap_err();
        assert_eq!(stopped.what, "Stopped.");
    }

    #[test]
    fn a_pattern_is_told_in_words() {
        let a = go(&ask(r"^ab(?<n>[a-f_]+?)|\D{2,3}$", ""));
        let said: Vec<_> = a.parts.iter().map(|p| (p.depth, p.says.as_str())).collect();
        assert_eq!(
            said,
            [
                (0, "The first of these that fits"),
                (1, "In this order"),
                (2, "The start of the text, or of a line with m"),
                (2, "The text \"ab\""),
                (2, "Group 1, named n"),
                (3, "Once or more, as few as possible"),
                (4, "One character: 'a' to 'f', '_'"),
                (1, "In this order"),
                (2, "2 to 3 times"),
                (3, "Anything but a digit"),
                (2, "The end of the text, or of a line with m"),
            ]
        );
        assert_eq!(a.parts[4].range, 3..17);
    }

    #[test]
    fn what_other_engines_do_otherwise_is_said() {
        let notes = |p: &str| {
            let a = go(&ask(p, ""));
            a.notes
                .into_iter()
                .map(|n| n.says)
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(notes(r"[\d.]\d").matches("\\d takes").count() == 1);
        assert!(notes(r"(?P<a>b)$").contains("(?<name>"));
        assert!(notes("a$").contains("very end"));
        assert_eq!(notes("^ab(?<n>c)"), "");
        for slow in ["(a+)+", "(a*)*b", r"(\w+\s?)*", "((a|b+))+"] {
            assert!(notes(slow).contains("doubles"), "{slow}");
        }
        for fine in ["(a+b)+", "(a{2})+", "(ab)*", "a+b+"] {
            assert!(!notes(fine).contains("doubles"), "{fine}");
        }
    }

    /// What the longest text costs: `cargo test --release -p ide-lang-regex
    /// -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_question_costs() {
        let line = "2026-11-28 14:05 order 1041: 6.50 EUR\n";
        let text = line.repeat(MAX_TEXT / line.len());
        let words: Vec<String> = (0..1500).map(|n| format!("item{n}")).collect();
        for (what, pattern) in [
            (
                "groups",
                r"(?P<day>\d{4}-\d\d-\d\d) .*?order (\d+): ([\d.]+) (EUR|CZK)".to_owned(),
            ),
            ("nothing", r"(?i)parcel \w+ lost".to_owned()),
            ("nested", r"(([\w.]+)+ ?)+!".to_owned()),
            ("words", words.join("|")),
        ] {
            let mut q = ask(&pattern, &text);
            q.replacement = Some("$1".into());
            let mut times: Vec<_> = (0..9)
                .map(|_| {
                    let start = Instant::now();
                    let answer = go(&q);
                    (start.elapsed(), answer.found.len())
                })
                .collect();
            times.sort();
            println!("{what}: {:?}, {} matches", times[4].0, times[4].1);
        }
    }
}
