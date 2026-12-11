//! Lexical rules for skipping comments and strings while counting
//! brackets, per language.
//!
//! Computed decorations scan the text line by line from checkpoints, far
//! from the viewport, where the core's syntax spans (a window around the
//! visible lines) do not exist. So the bracket provider carries the
//! comment and string rules of each language it decorates; a language
//! without rules here is not decorated at all rather than guessed.
//!
//! Known limits, kept narrow on purpose: JavaScript regular expression
//! literals and C++ raw strings are read as code, template literal
//! substitutions (`${ … }`) and interpolated string holes as string text.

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
    /// C++: `'` after a digit or letter is a digit separator.
    pub(crate) digit_separators: bool,
}

const fn quote(open: &'static str, close: &'static str, escape: Escape, multiline: bool) -> Quote {
    Quote {
        open,
        close,
        escape,
        multiline,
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
    digit_separators: false,
};

const CPP: Rules = Rules {
    digit_separators: true,
    ..C
};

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
        quote("`", "`", Escape::Backslash, true),
        quote("\"", "\"", Escape::Backslash, false),
        quote("'", "'", Escape::Backslash, false),
    ],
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
    digit_separators: false,
};

const RUST: Rules = Rules {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested_comments: true,
    quotes: &[quote("\"", "\"", Escape::Backslash, true)],
    rust: true,
    digit_separators: false,
};

/// The rules for `language`, or `None`: not decorated.
pub(crate) fn rules(language: &str) -> Option<&'static Rules> {
    Some(match language {
        "rust" => &RUST,
        "c" => &C,
        "cpp" => &CPP,
        "java" => &JAVA,
        "csharp" => &CSHARP,
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" => &JAVASCRIPT,
        "json" | "jsonc" => &JSON,
        "python" => &PYTHON,
        _ => return None,
    })
}

/// Where a line scan is between lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Code,
    /// Inside a block comment, nested this deep.
    Comment(u8),
    /// Inside the quote at this index of the rules.
    Quoted(u8),
    /// Inside a Rust raw string closed by `"` and this many `#`.
    Raw(u8),
}

impl Mode {
    pub(crate) fn encode(self) -> [u8; 2] {
        match self {
            Mode::Code => [0, 0],
            Mode::Comment(d) => [1, d],
            Mode::Quoted(q) => [2, q],
            Mode::Raw(h) => [3, h],
        }
    }

    pub(crate) fn decode(bytes: [u8; 2]) -> Option<Mode> {
        Some(match bytes {
            [0, _] => Mode::Code,
            [1, d] => Mode::Comment(d),
            [2, q] => Mode::Quoted(q),
            [3, h] => Mode::Raw(h),
            _ => return None,
        })
    }
}

fn at(chars: &[char], i: usize, s: &str) -> bool {
    (i..).zip(s.chars()).all(|(k, c)| chars.get(k) == Some(&c))
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Walk `chars` from `mode`, calling `code` with the index of each
/// character that is code (not in a comment or string). Returns the mode
/// at the end of the line, or `None` past a limit the state cannot hold.
pub(crate) fn walk(
    rules: &Rules,
    chars: &[char],
    mut mode: Mode,
    mut code: impl FnMut(usize, char),
) -> Option<Mode> {
    let n = chars.len();
    let mut i = 0;
    // A backslash ended the line inside a single-line string.
    let mut continued = false;
    while i < n {
        match mode {
            Mode::Code => {
                let c = chars[i];
                // Fast path: letters, digits and spaces start no comment or
                // string, except a Rust raw string's `r`.
                if (c.is_alphanumeric() || c == ' ' || c == '_') && !(rules.rust && c == 'r') {
                    code(i, c);
                    i += 1;
                    continue;
                }
                if rules.line_comments.iter().any(|c| at(chars, i, c)) {
                    return Some(Mode::Code);
                }
                if let Some((open, _)) = rules.block_comment
                    && at(chars, i, open)
                {
                    mode = Mode::Comment(1);
                    i += open.chars().count();
                    continue;
                }
                let after_ident = i > 0 && ident(chars[i - 1]);
                if rules.rust {
                    if let Some(next) = raw_string(chars, i) {
                        mode = Mode::Raw(next.1);
                        i = next.0;
                        continue;
                    }
                    if c == '\'' {
                        i = rust_quote(chars, i);
                        continue;
                    }
                }
                if c == '\'' && rules.digit_separators && after_ident {
                    i += 1;
                    continue;
                }
                if let Some(q) = rules.quotes.iter().position(|q| at(chars, i, q.open)) {
                    mode = Mode::Quoted(u8::try_from(q).ok()?);
                    i += rules.quotes[q].open.chars().count();
                    continue;
                }
                code(i, c);
                i += 1;
            }
            Mode::Comment(depth) => {
                let (open, close) = rules.block_comment?;
                if rules.nested_comments && at(chars, i, open) {
                    mode = Mode::Comment(depth.checked_add(1)?);
                    i += open.chars().count();
                } else if at(chars, i, close) {
                    mode = if depth <= 1 {
                        Mode::Code
                    } else {
                        Mode::Comment(depth - 1)
                    };
                    i += close.chars().count();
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
                    mode = Mode::Code;
                    i += close_len;
                } else {
                    i += 1;
                }
            }
            Mode::Raw(hashes) => {
                let h = usize::from(hashes);
                if chars[i] == '"' && (1..=h).all(|k| chars.get(i + k) == Some(&'#')) {
                    mode = Mode::Code;
                    i += 1 + h;
                } else {
                    i += 1;
                }
            }
        }
    }
    if let Mode::Quoted(q) = mode {
        let quote = rules.quotes.get(usize::from(q))?;
        if !quote.multiline && !continued {
            mode = Mode::Code;
        }
    }
    Some(mode)
}

/// A Rust raw string starting at `i` (`r"`, `r#"`, `br##"`, `cr"`): the
/// index after its opening quote and the number of `#`.
fn raw_string(chars: &[char], i: usize) -> Option<(usize, u8)> {
    if chars[i] != 'r' {
        return None;
    }
    // `r` starts a token, or follows a lone `b` or `c` prefix.
    let starts = match i {
        0 => true,
        1 => !ident(chars[0]) || matches!(chars[0], 'b' | 'c'),
        _ => !ident(chars[i - 1]) || (matches!(chars[i - 1], 'b' | 'c') && !ident(chars[i - 2])),
    };
    if !starts {
        return None;
    }
    let mut j = i + 1;
    while chars.get(j) == Some(&'#') {
        j += 1;
    }
    let hashes = u8::try_from(j - i - 1).ok()?;
    (chars.get(j) == Some(&'"')).then_some((j + 1, hashes))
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

    fn code(language: &str, text: &str, mode: Mode) -> (String, Mode) {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let end = walk(rules(language).unwrap(), &chars, mode, |_, c| out.push(c)).unwrap();
        (out, end)
    }

    #[test]
    fn comments_and_strings_are_skipped() {
        assert_eq!(
            code("rust", r#"f("(", x) // )"#, Mode::Code),
            ("f(, x) ".into(), Mode::Code)
        );
        assert_eq!(
            code("rust", "a /* ( /* ( */ ) */ b", Mode::Code),
            ("a  b".into(), Mode::Code)
        );
        assert_eq!(
            code("rust", "a /* ( /* x */", Mode::Code),
            ("a ".into(), Mode::Comment(1))
        );
        assert_eq!(
            code("c", "a /* ( /* x */ )", Mode::Code),
            ("a  )".into(), Mode::Code)
        );
        assert_eq!(
            code("python", "f('(') # (", Mode::Code),
            ("f() ".into(), Mode::Code)
        );
    }

    #[test]
    fn rust_characters_lifetimes_and_raw_strings() {
        assert_eq!(
            code("rust", "f::<'a>('(', '\\'', b)", Mode::Code).0,
            "f::<a>(, , b)"
        );
        assert_eq!(
            code("rust", r##"x(r#"(")"#, br"(", y)"##, Mode::Code).0,
            "x(, b, y)"
        );
        assert_eq!(code("rust", "let r#\"", Mode::Code).1, Mode::Raw(1));
        assert_eq!(code("rust", r##"( "# )"##, Mode::Raw(1)).0, " )");
        // Rust strings continue over lines.
        assert_eq!(code("rust", "\"(", Mode::Code).1, Mode::Quoted(0));
    }

    #[test]
    fn single_line_strings_end_at_the_line_end_unless_continued() {
        assert_eq!(code("c", "\"(", Mode::Code).1, Mode::Code);
        assert_eq!(code("c", "\"(\\", Mode::Code).1, Mode::Quoted(0));
        assert_eq!(code("javascript", "`(", Mode::Code).1, Mode::Quoted(0));
        assert_eq!(code("python", "\"\"\"(", Mode::Code).1, Mode::Quoted(0));
        assert_eq!(code("csharp", r#"@"a""("+ ("#, Mode::Code).0, "+ (");
        assert_eq!(code("cpp", "1'000 + ('a')", Mode::Code).0, "1000 + ()");
        assert!(rules("markdown").is_none());
    }

    #[test]
    fn modes_round_trip() {
        for mode in [Mode::Code, Mode::Comment(3), Mode::Quoted(2), Mode::Raw(4)] {
            assert_eq!(Mode::decode(mode.encode()), Some(mode));
        }
        assert_eq!(Mode::decode([9, 0]), None);
    }
}
