//! A small incremental lexer for bracket nesting: per-language comment and
//! string rules, the stack of open brackets, and every reading the lexer
//! cannot decide between.
//!
//! Computed decorations scan text line by line from checkpoints, far from
//! the viewport, where the core's syntax spans (a window around the visible
//! lines, computed asynchronously) do not exist. So the lexer carries the
//! comment and string rules of each language it decorates; a language
//! without rules here is not decorated at all.
//!
//! **Ambiguity is never resolved by guessing.** Where the text alone does
//! not say which construct follows (in JavaScript, whether `/` after `)`,
//! `}`, `++` or `--` starts a regular expression or divides), the line is
//! scanned both ways. The state after the line is the set of distinct
//! outcomes (at most [`MAX_READINGS`]); a bracket is coloured only where
//! every reading gives it the same colour, so an uncertain depth is
//! omitted, never shown. When the readings meet again (same mode and
//! stack), the state is certain again. A checkpoint therefore holds every
//! possible state: exact, not a guess.

/// Most distinct readings kept between lines; more is unresolved.
pub(crate) const MAX_READINGS: usize = 4;
/// Most outcomes one line may fork into while it is scanned.
const MAX_FORKS: usize = 16;
/// Longest C++ raw string delimiter (the standard's limit).
const MAX_RAW_DELIMITER: usize = 16;

/// How a quote's closing delimiter is escaped inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escape {
    /// `\` escapes the next character.
    Backslash,
    /// The closing quote written twice (`""` in C# verbatim strings).
    Doubled,
    /// Nothing escapes: the first closing delimiter ends it.
    None,
}

#[derive(Debug)]
pub(crate) struct Quote {
    pub(crate) open: &'static str,
    pub(crate) close: &'static str,
    pub(crate) escape: Escape,
    /// Continues past the end of a line. Single-line strings end at the
    /// line end unless a backslash continues them.
    pub(crate) multiline: bool,
    /// `${ … }` holds code (JavaScript template literals).
    pub(crate) substitutions: bool,
}

#[derive(Debug)]
pub(crate) struct Rules {
    pub(crate) line_comments: &'static [&'static str],
    pub(crate) block_comment: Option<(&'static str, &'static str)>,
    /// Block comments nest (Rust).
    pub(crate) nested_comments: bool,
    /// Longest opening delimiter first.
    pub(crate) quotes: &'static [Quote],
    /// Rust: `'a` is a lifetime or label, `'x'` and `'\n'` are characters,
    /// and `r#"…"#` is a raw string.
    pub(crate) rust: bool,
    /// C++: `'` after a digit or letter is a digit separator, and
    /// `R"delim( … )delim"` is a raw string.
    pub(crate) cpp: bool,
    /// JavaScript: `/` may start a regular expression literal.
    pub(crate) regex: bool,
}

const fn quote(open: &'static str, close: &'static str, escape: Escape, multiline: bool) -> Quote {
    Quote {
        open,
        close,
        escape,
        multiline,
        substitutions: false,
    }
}

const C_QUOTES: &[Quote] = &[
    quote("\"", "\"", Escape::Backslash, false),
    quote("'", "'", Escape::Backslash, false),
];

const C: Rules = Rules {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested_comments: false,
    quotes: C_QUOTES,
    rust: false,
    cpp: false,
    regex: false,
};

const CPP: Rules = Rules { cpp: true, ..C };

const JAVA: Rules = Rules {
    quotes: &[
        quote("\"\"\"", "\"\"\"", Escape::Backslash, true),
        quote("\"", "\"", Escape::Backslash, false),
        quote("'", "'", Escape::Backslash, false),
    ],
    ..C
};

const CSHARP: Rules = Rules {
    quotes: &[
        quote("\"\"\"", "\"\"\"", Escape::None, true),
        quote("@$\"", "\"", Escape::Doubled, true),
        quote("$@\"", "\"", Escape::Doubled, true),
        quote("@\"", "\"", Escape::Doubled, true),
        quote("\"", "\"", Escape::Backslash, false),
        quote("'", "'", Escape::Backslash, false),
    ],
    ..C
};

const JAVASCRIPT: Rules = Rules {
    quotes: &[
        Quote {
            open: "`",
            close: "`",
            escape: Escape::Backslash,
            multiline: true,
            substitutions: true,
        },
        quote("\"", "\"", Escape::Backslash, false),
        quote("'", "'", Escape::Backslash, false),
    ],
    regex: true,
    ..C
};

const JSON: Rules = Rules {
    quotes: &[quote("\"", "\"", Escape::Backslash, false)],
    ..C
};

const PYTHON: Rules = Rules {
    line_comments: &["#"],
    block_comment: None,
    nested_comments: false,
    quotes: &[
        quote("\"\"\"", "\"\"\"", Escape::Backslash, true),
        quote("'''", "'''", Escape::Backslash, true),
        quote("\"", "\"", Escape::Backslash, false),
        quote("'", "'", Escape::Backslash, false),
    ],
    rust: false,
    cpp: false,
    regex: false,
};

const RUST: Rules = Rules {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested_comments: true,
    quotes: &[quote("\"", "\"", Escape::Backslash, true)],
    rust: true,
    cpp: false,
    regex: false,
};

/// The rules for `language`, or `None`: not decorated. JSX and TSX are
/// left out: their element text is not code, and telling it apart needs
/// more than lexical rules.
pub(crate) fn rules(language: &str) -> Option<&'static Rules> {
    Some(match language {
        "rust" => &RUST,
        "c" => &C,
        "cpp" => &CPP,
        "java" => &JAVA,
        "csharp" => &CSHARP,
        "javascript" | "typescript" => &JAVASCRIPT,
        "json" | "jsonc" => &JSON,
        "python" => &PYTHON,
        _ => return None,
    })
}

/// Where a reading is between characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Code,
    /// Inside a block comment, nested this deep.
    Comment(u8),
    /// Inside the quote at this index of the rules.
    Quoted(u8),
    /// Inside a Rust raw string closed by `"` and this many `#`.
    RustRaw(u8),
    /// Inside a C++ raw string closed by `)`, this delimiter and `"`.
    CppRaw(Vec<u8>),
}

/// What came before a `/` in JavaScript code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Prev {
    /// An operand ended: `/` divides.
    Operand,
    /// An operator, an opening bracket or a keyword: `/` starts a regular
    /// expression.
    Operator,
    /// `)`, `}`, `++` or `--`: either.
    Either,
}

/// Bracket kinds on the stack: `(`, `[`, `{`, and a template literal's
/// `${` (code inside a string; not coloured).
pub(crate) const ROUND: u8 = 0;
pub(crate) const SQUARE: u8 = 1;
pub(crate) const CURLY: u8 = 2;
pub(crate) const SUBSTITUTION: u8 = 3;

/// One reading: the mode, the open brackets and what preceded.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Reading {
    pub(crate) mode: Mode,
    pub(crate) stack: Vec<u8>,
    pub(crate) prev: Prev,
}

impl Reading {
    pub(crate) fn start() -> Reading {
        Reading {
            mode: Mode::Code,
            stack: Vec::new(),
            prev: Prev::Operator,
        }
    }

    /// Nesting level for colours: open brackets, not substitutions.
    fn level(&self) -> usize {
        self.stack.iter().filter(|k| **k != SUBSTITUTION).count()
    }
}

/// What one reading of a line found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Event {
    /// A bracket at char `at` with nesting level `level`.
    Bracket { at: usize, level: usize },
    /// A closing bracket with no opening bracket of its kind.
    Unmatched { at: usize },
    /// Text in quotes that begins and ends on this line: the characters
    /// between the quotes.
    Text { from: usize, to: usize },
    /// A word of code that begins with a digit.
    Number { from: usize, to: usize },
    /// A comment, or the part of one that is on this line, with its marks.
    Comment { from: usize, to: usize },
}

/// Encode readings as state bytes: a count, then per reading the mode, the
/// previous-token class, the stack length and the stack. `None` when a
/// stack is too deep to encode.
pub(crate) fn encode(readings: &[Reading]) -> Option<Vec<u8>> {
    let mut out = vec![u8::try_from(readings.len()).ok()?];
    for r in readings {
        match &r.mode {
            Mode::Code => out.push(0),
            Mode::Comment(d) => out.extend([1, *d]),
            Mode::Quoted(q) => out.extend([2, *q]),
            Mode::RustRaw(h) => out.extend([3, *h]),
            Mode::CppRaw(delim) => {
                out.extend([4, u8::try_from(delim.len()).ok()?]);
                out.extend_from_slice(delim);
            }
        }
        out.push(match r.prev {
            Prev::Operand => 0,
            Prev::Operator => 1,
            Prev::Either => 2,
        });
        out.push(u8::try_from(r.stack.len()).ok()?);
        out.extend_from_slice(&r.stack);
    }
    Some(out)
}

/// The readings in state bytes; `None` for bytes no encoder wrote. No
/// bytes is the start of a document.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<Reading>> {
    if bytes.is_empty() {
        return Some(vec![Reading::start()]);
    }
    let mut it = bytes.iter().copied();
    let count = it.next()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let mode = match it.next()? {
            0 => Mode::Code,
            1 => Mode::Comment(it.next()?),
            2 => Mode::Quoted(it.next()?),
            3 => Mode::RustRaw(it.next()?),
            4 => {
                let len = it.next()?;
                Mode::CppRaw((0..len).map(|_| it.next()).collect::<Option<_>>()?)
            }
            _ => return None,
        };
        let prev = match it.next()? {
            0 => Prev::Operand,
            1 => Prev::Operator,
            2 => Prev::Either,
            _ => return None,
        };
        let len = it.next()?;
        let stack = (0..len).map(|_| it.next()).collect::<Option<_>>()?;
        out.push(Reading { mode, stack, prev });
    }
    (it.next().is_none() && !out.is_empty()).then_some(out)
}

fn at(chars: &[char], i: usize, s: &str) -> bool {
    (i..).zip(s.chars()).all(|(k, c)| chars.get(k) == Some(&c))
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// JavaScript keywords after which `/` starts a regular expression.
const REGEX_KEYWORDS: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
];

/// Which bracket kinds are counted (the pair settings).
pub(crate) type Pairs = [bool; 3];

/// One line, every reading: the distinct readings after it, and the
/// bracket events every reading agrees on. `None` past the bounds.
pub(crate) fn line(
    rules: &Rules,
    chars: &[char],
    readings: &[Reading],
    pairs: Pairs,
) -> Option<(Vec<Reading>, Vec<Event>)> {
    let mut outcomes: Vec<(Reading, Vec<Event>)> = Vec::new();
    for reading in readings {
        let mut work = vec![(0usize, reading.clone(), Vec::new())];
        while let Some((i, r, events)) = work.pop() {
            walk(rules, chars, i, r, events, pairs, &mut work, &mut outcomes)?;
            if work.len() + outcomes.len() > MAX_FORKS {
                return None;
            }
        }
    }
    let mut next: Vec<Reading> = Vec::new();
    for (r, _) in &outcomes {
        if !next.contains(r) {
            next.push(r.clone());
        }
    }
    if next.len() > MAX_READINGS {
        return None;
    }
    // Only what every reading agrees on is drawn.
    let mut agreed = outcomes.first().map(|(_, e)| e.clone()).unwrap_or_default();
    for (_, events) in outcomes.iter().skip(1) {
        agreed.retain(|e| events.contains(e));
    }
    Some((next, agreed))
}

/// Scan one reading from char `i` to the line end, pushing a fork to
/// `work` where the reading splits and the finished reading to `done`.
#[allow(clippy::too_many_arguments)]
fn walk(
    rules: &Rules,
    chars: &[char],
    mut i: usize,
    mut r: Reading,
    mut events: Vec<Event>,
    pairs: Pairs,
    work: &mut Vec<(usize, Reading, Vec<Event>)>,
    done: &mut Vec<(Reading, Vec<Event>)>,
) -> Option<()> {
    let n = chars.len();
    // A backslash ended the line inside a single-line string.
    let mut continued = false;
    // Where the text in quotes that began on this line starts.
    let mut text = None;
    // Where the comment that is open starts on this line.
    let mut comment = matches!(r.mode, Mode::Comment(_)).then_some(i);
    while i < n {
        match r.mode.clone() {
            Mode::Code => {
                let c = chars[i];
                if c.is_whitespace() {
                    i += 1;
                    continue;
                }
                if rules.rust
                    && let Some((next, hashes)) = rust_raw(chars, i)
                {
                    r.mode = Mode::RustRaw(hashes);
                    i = next;
                    continue;
                }
                if rules.cpp
                    && let Some((next, delim)) = cpp_raw(chars, i)
                {
                    r.mode = Mode::CppRaw(delim);
                    i = next;
                    continue;
                }
                if ident(c) {
                    // A whole word: a keyword decides what `/` means next.
                    let start = i;
                    while i < n && ident(chars[i]) {
                        i += 1;
                    }
                    if c.is_ascii_digit() {
                        // `1'000'000`
                        while rules.cpp
                            && at(chars, i, "'")
                            && chars.get(i + 1).is_some_and(|c| c.is_ascii_hexdigit())
                        {
                            i += 1;
                            while i < n && ident(chars[i]) {
                                i += 1;
                            }
                        }
                        events.push(Event::Number { from: start, to: i });
                    }
                    if rules.regex {
                        let word: String = chars[start..i].iter().collect();
                        r.prev = if REGEX_KEYWORDS.contains(&word.as_str()) {
                            Prev::Operator
                        } else {
                            Prev::Operand
                        };
                    }
                    continue;
                }
                if rules.line_comments.iter().any(|c| at(chars, i, c)) {
                    events.push(Event::Comment { from: i, to: n });
                    break;
                }
                if let Some((open, _)) = rules.block_comment
                    && at(chars, i, open)
                {
                    r.mode = Mode::Comment(1);
                    comment = Some(i);
                    i += open.chars().count();
                    continue;
                }
                if rules.rust && c == '\'' {
                    i = rust_quote(chars, i);
                    continue;
                }
                if rules.cpp && c == '\'' && i > 0 && chars[i - 1].is_alphanumeric() {
                    i += 1;
                    continue;
                }
                if let Some(q) = rules.quotes.iter().position(|q| at(chars, i, q.open)) {
                    r.mode = Mode::Quoted(u8::try_from(q).ok()?);
                    i += rules.quotes[q].open.chars().count();
                    text = (!rules.quotes[q].multiline).then_some(i);
                    continue;
                }
                if rules.regex && c == '/' {
                    let end = regex_end(chars, i);
                    let regex = end.is_some() && r.prev != Prev::Operand;
                    let division = r.prev != Prev::Operator || end.is_none();
                    match end {
                        Some(end) if regex && division => {
                            // Both readings: the regex one goes on as a fork.
                            let mut fork = r.clone();
                            fork.prev = Prev::Operand;
                            work.push((end, fork, events.clone()));
                        }
                        Some(end) if regex => {
                            r.prev = Prev::Operand;
                            i = end;
                            continue;
                        }
                        _ => {}
                    }
                    r.prev = Prev::Operator;
                    i += 1;
                    continue;
                }
                bracket(&mut r, c, i, pairs, rules, &mut events);
                if rules.regex {
                    r.prev = if matches!(r.mode, Mode::Quoted(_)) {
                        // `}` closed a template substitution.
                        Prev::Operand
                    } else {
                        match c {
                            ')' | '}' => Prev::Either,
                            ']' => Prev::Operand,
                            '+' | '-' if i > 0 && chars[i - 1] == c => Prev::Either,
                            _ => Prev::Operator,
                        }
                    };
                }
                i += 1;
            }
            Mode::Comment(depth) => {
                let (open, close) = rules.block_comment?;
                if rules.nested_comments && at(chars, i, open) {
                    r.mode = Mode::Comment(depth.checked_add(1)?);
                    i += open.chars().count();
                } else if at(chars, i, close) {
                    r.mode = if depth <= 1 {
                        Mode::Code
                    } else {
                        Mode::Comment(depth - 1)
                    };
                    i += close.chars().count();
                    if r.mode == Mode::Code
                        && let Some(from) = comment.take()
                    {
                        events.push(Event::Comment { from, to: i });
                    }
                } else {
                    i += 1;
                }
            }
            Mode::Quoted(q) => {
                let quote = rules.quotes.get(usize::from(q))?;
                let close_len = quote.close.chars().count();
                if quote.escape == Escape::Backslash && chars[i] == '\\' {
                    continued = i + 1 == n;
                    i += 2;
                } else if quote.escape == Escape::Doubled
                    && at(chars, i, quote.close)
                    && at(chars, i + close_len, quote.close)
                {
                    i += 2 * close_len;
                } else if at(chars, i, quote.close) {
                    r.mode = Mode::Code;
                    r.prev = Prev::Operand;
                    if let Some(from) = text.take() {
                        events.push(Event::Text { from, to: i });
                    }
                    i += close_len;
                } else if quote.substitutions && at(chars, i, "${") {
                    r.stack.push(SUBSTITUTION);
                    r.mode = Mode::Code;
                    r.prev = Prev::Operator;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            Mode::RustRaw(hashes) => {
                let h = usize::from(hashes);
                if chars[i] == '"' && (1..=h).all(|k| chars.get(i + k) == Some(&'#')) {
                    r.mode = Mode::Code;
                    i += 1 + h;
                } else {
                    i += 1;
                }
            }
            Mode::CppRaw(delim) => {
                let closes = chars[i] == ')'
                    && delim
                        .iter()
                        .enumerate()
                        .all(|(k, b)| chars.get(i + 1 + k) == Some(&char::from(*b)))
                    && chars.get(i + 1 + delim.len()) == Some(&'"');
                if closes {
                    r.mode = Mode::Code;
                    i += delim.len() + 2;
                } else {
                    i += 1;
                }
            }
        }
    }
    if let Some(from) = comment {
        events.push(Event::Comment { from, to: n });
    }
    if let Mode::Quoted(q) = r.mode {
        let quote = rules.quotes.get(usize::from(q))?;
        if !quote.multiline && !continued {
            r.mode = Mode::Code;
        }
    }
    done.push((r, events));
    Some(())
}

/// Apply a bracket character to the reading.
fn bracket(
    r: &mut Reading,
    c: char,
    at: usize,
    pairs: Pairs,
    rules: &Rules,
    events: &mut Vec<Event>,
) {
    let (kind, open) = match c {
        '(' => (ROUND, true),
        ')' => (ROUND, false),
        '[' => (SQUARE, true),
        ']' => (SQUARE, false),
        '{' => (CURLY, true),
        '}' => (CURLY, false),
        _ => return,
    };
    let counted = pairs[usize::from(kind)];
    if open {
        if counted {
            events.push(Event::Bracket {
                at,
                level: r.level(),
            });
            r.stack.push(kind);
        } else if kind == CURLY && r.stack.contains(&SUBSTITUTION) {
            // Braces inside a substitution still pair, uncoloured.
            r.stack.push(kind);
        }
        return;
    }
    // A closing brace may end a template substitution.
    let nearest = r
        .stack
        .iter()
        .rposition(|s| *s == kind || (c == '}' && *s == SUBSTITUTION));
    match nearest {
        Some(k) if r.stack[k] == SUBSTITUTION => {
            r.stack.truncate(k);
            let template = rules.quotes.iter().position(|q| q.substitutions);
            if let Some(q) = template.and_then(|q| u8::try_from(q).ok()) {
                r.mode = Mode::Quoted(q);
            }
        }
        Some(k) => {
            r.stack.truncate(k);
            if counted {
                events.push(Event::Bracket {
                    at,
                    level: r.level(),
                });
            }
        }
        None if counted => events.push(Event::Unmatched { at }),
        None => {}
    }
}

/// The end of a regular expression literal starting with the `/` at `i`
/// (after its flags), or `None` when none closes on this line.
fn regex_end(chars: &[char], i: usize) -> Option<usize> {
    if matches!(chars.get(i + 1), Some('/' | '*') | None) {
        return None;
    }
    let mut j = i + 1;
    let mut class = false;
    while j < chars.len() {
        match chars[j] {
            '\\' => j += 1,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => {
                j += 1;
                while j < chars.len() && chars[j].is_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// A Rust raw string starting at `i` (`r"`, `r#"`, `br##"`, `cr"`): the
/// index after its opening quote and the number of `#`.
fn rust_raw(chars: &[char], i: usize) -> Option<(usize, u8)> {
    let r = match chars[i] {
        'r' => i,
        'b' | 'c' if chars.get(i + 1) == Some(&'r') => i + 1,
        _ => return None,
    };
    if i > 0 && ident(chars[i - 1]) {
        return None;
    }
    let mut j = r + 1;
    while chars.get(j) == Some(&'#') {
        j += 1;
    }
    let hashes = u8::try_from(j - r - 1).ok()?;
    (chars.get(j) == Some(&'"')).then_some((j + 1, hashes))
}

/// A C++ raw string starting at `i` (`R"x(`, `u8R"(`, `LR"(`): the index
/// after `(` and the delimiter.
fn cpp_raw(chars: &[char], i: usize) -> Option<(usize, Vec<u8>)> {
    if !matches!(chars[i], 'R' | 'u' | 'U' | 'L') || (i > 0 && ident(chars[i - 1])) {
        return None;
    }
    let mut j = i;
    if at(chars, j, "u8") {
        j += 2;
    } else if matches!(chars[j], 'u' | 'U' | 'L') {
        j += 1;
    }
    if !at(chars, j, "R\"") {
        return None;
    }
    j += 2;
    let start = j;
    while j < chars.len() && j - start <= MAX_RAW_DELIMITER {
        match chars[j] {
            '(' => {
                let delim: String = chars[start..j].iter().collect();
                return delim.is_ascii().then(|| (j + 1, delim.into_bytes()));
            }
            ' ' | ')' | '\\' | '\t' | '"' => return None,
            _ => j += 1,
        }
    }
    None
}

/// The index after a Rust `'` at `i`: past a character literal, or just
/// past the quote of a lifetime or label.
fn rust_quote(chars: &[char], i: usize) -> usize {
    if chars.get(i + 1) == Some(&'\\') {
        // An escape: `'\n'`, `'\''`, `'\u{1F600}'`.
        let mut j = i + 3;
        while j < chars.len() && j < i + 12 {
            if chars[j] == '\'' {
                return j + 1;
            }
            j += 1;
        }
        return i + 1;
    }
    if chars.get(i + 2) == Some(&'\'') {
        return i + 3;
    }
    i + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Pairs = [true; 3];

    /// Scan `lines` and return each line's agreed brackets as
    /// `char:level` (`!` unmatched), plus the number of readings after.
    fn scan(language: &str, lines: &[&str]) -> (Vec<String>, usize) {
        let rules = rules(language).unwrap();
        let mut readings = vec![Reading::start()];
        let mut out = Vec::new();
        for text in lines {
            let chars: Vec<char> = text.chars().collect();
            let (next, events) = line(rules, &chars, &readings, ALL).unwrap();
            let line_out: Vec<String> = events
                .iter()
                .filter_map(|e| match e {
                    Event::Text { .. } | Event::Number { .. } | Event::Comment { .. } => None,
                    Event::Bracket { at, level } => Some(format!("{}:{level}", chars[*at])),
                    Event::Unmatched { at } => Some(format!("{}!", chars[*at])),
                })
                .collect();
            out.push(line_out.join(" "));
            readings = next;
        }
        (out, readings.len())
    }

    #[test]
    fn comments_and_strings_are_skipped() {
        assert_eq!(scan("rust", &[r#"f("(", x) // )"#]).0, ["(:0 ):0"]);
        assert_eq!(scan("rust", &["a /* ( /* ( */ ) */ (b)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("c", &["a /* ( /* x */ )"]).0, [")!"]);
        assert_eq!(scan("python", &["f('(') # ("]).0, ["(:0 ):0"]);
    }

    #[test]
    fn escaped_delimiters_do_not_end_strings() {
        assert_eq!(scan("c", &[r#"f("\")(", ')')"#]).0, ["(:0 ):0"]);
        assert_eq!(scan("python", &[r"f('\'(', x)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("csharp", &[r#"f(@"a""(", x)"#]).0, ["(:0 ):0"]);
        assert_eq!(scan("javascript", &["f(`\\`(`, x)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("rust", &["f('\\'', '(', b'(')"]).0, ["(:0 ):0"]);
    }

    #[test]
    fn multiline_constructs_carry_over() {
        // A Rust string and a nested comment over lines.
        assert_eq!(
            scan("rust", &["f(\"(", ")\", /* (", "/* ( */ ) */ x)"]).0,
            ["(:0", "", "):0"]
        );
        // A C string continued by a backslash.
        assert_eq!(scan("c", &["f(\"(\\", "(\")"]).0, ["(:0", "):0"]);
        // Python triple quotes, a Java text block, a C# raw string.
        assert_eq!(
            scan("python", &["f(\"\"\"", "(", "\"\"\")"]).0,
            ["(:0", "", "):0"]
        );
        assert_eq!(
            scan("java", &["f(\"\"\"", "(", "\"\"\")"]).0,
            ["(:0", "", "):0"]
        );
        assert_eq!(
            scan("csharp", &["f(\"\"\"", "(\"", "\"\"\")"]).0,
            ["(:0", "", "):0"]
        );
    }

    #[test]
    fn rust_characters_lifetimes_and_raw_strings() {
        assert_eq!(scan("rust", &["f::<'a>('(', '\\'', b)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("rust", &[r##"x(r#"(")"#, br"(", y)"##]).0, ["(:0 ):0"]);
        assert_eq!(scan("rust", &["x(r#\"(", "\"( )\"#)"]).0, ["(:0", "):0"]);
        // `r#type` is a raw identifier, not a string.
        assert_eq!(scan("rust", &["f(r#type)"]).0, ["(:0 ):0"]);
    }

    #[test]
    fn cpp_raw_strings_and_digit_separators() {
        assert_eq!(scan("cpp", &[r#"f(R"x()")x", 1)"#]).0, ["(:0 ):0"]);
        assert_eq!(
            scan("cpp", &["f(u8R\"--(", ") )\" (", ")--\")"]).0,
            ["(:0", "", "):0"]
        );
        assert_eq!(scan("cpp", &["f(1'000 + 'a')"]).0, ["(:0 ):0"]);
        // An identifier ending in R is not a prefix; `Lambda(` is a call.
        assert_eq!(scan("cpp", &["FOOR\"(\"; f()"]).0, ["(:0 ):0"]);
        assert_eq!(scan("cpp", &["Lambda(R)"]).0, ["(:0 ):0"]);
    }

    #[test]
    fn javascript_regular_expressions() {
        // After `=`, `(` or a keyword: a regular expression, brackets skipped.
        assert_eq!(scan("javascript", &["x = /[(]\\//.test(s)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("javascript", &["f(/(/g, a)"]).0, ["(:0 ):0"]);
        assert_eq!(scan("javascript", &["return /(/.exec(s)"]).0, ["(:0 ):0"]);
        // After an operand: division.
        assert_eq!(scan("javascript", &["a / (b) / c"]).0, ["(:0 ):0"]);
        // A `/` that cannot close on its line divides.
        assert_eq!(scan("javascript", &["x = a[1] / (b"]).0, ["[:0 ]:0 (:0"]);
    }

    #[test]
    fn ambiguous_slashes_omit_only_what_differs() {
        // After `)`: `(a) / (b) / c` divides, `(a) /(b)/` would be a regex.
        // Both readings agree on `(a)` and `(c)`; `(b)` is omitted.
        let (lines, readings) = scan("javascript", &["(a) /(b)/ (c)"]);
        assert_eq!(lines, ["(:0 ):0 (:0 ):0"]);
        assert_eq!(readings, 1, "the readings met again at the line end");
        // A reading that leaves a bracket open stays uncertain: nothing
        // whose level differs is drawn while the readings differ.
        let (lines, readings) = scan("javascript", &["if (a) /(/.test(s) {", "f(x)", "} g()"]);
        assert_eq!(lines, ["(:0 ):0", "", ""]);
        assert_eq!(readings, 2, "still uncertain");
    }

    #[test]
    fn template_substitutions_hold_code() {
        assert_eq!(
            scan("javascript", &["f(`a ${g(`(`)} (b`, c)"]).0,
            ["(:0 (:1 ):1 ):0"]
        );
        assert_eq!(
            scan("javascript", &["f(`${", "{ a: (1) }", "}`)"]).0,
            ["(:0", "{:1 (:2 ):2 }:1", "):0"]
        );
        assert!(rules("javascriptreact").is_none());
    }

    #[test]
    fn readings_round_trip_and_bad_bytes_are_refused() {
        let readings = vec![
            Reading::start(),
            Reading {
                mode: Mode::CppRaw(b"xy".to_vec()),
                stack: vec![0, 2, 3],
                prev: Prev::Either,
            },
            Reading {
                mode: Mode::Comment(2),
                stack: vec![],
                prev: Prev::Operand,
            },
        ];
        assert_eq!(decode(&encode(&readings).unwrap()), Some(readings));
        assert_eq!(decode(&[1, 9]), None);
        assert_eq!(decode(&[1, 0, 0, 2, 0]), None, "truncated stack");
        assert_eq!(decode(&[]), Some(vec![Reading::start()]));
    }
}
