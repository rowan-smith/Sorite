//! SQL's syntax colours, from the lexer (P4-035, decision D-2): comments,
//! strings, numbers, parameters, client commands, and words that are
//! keywords or types of the dialect. The lexer knows no grammar, so a
//! keyword used as a name is coloured as a keyword, except after a dot.
//!
//! State between lines: the client's statement delimiter and what is
//! still open (a comment, string or quoted name). One too long to hold
//! leaves the rest of the file uncoloured instead of guessed.

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, SyntaxClass,
    Unresolved,
};

use super::keywords::{WordClass, classify};
use super::lexer::{Carry, Dialect, Kind, Open, Token, lex_line};

pub const ID: &str = "sorite.sql/highlight";

const SAMPLE: &str = "-- Orders per customer\nSELECT c.name, count(*) AS orders\nFROM customers AS c\nWHERE c.since >= '2024-01-01' AND c.id = :id\nLIMIT 10;";

#[derive(Debug, Default, Clone, Copy)]
pub struct SqlHighlighter;

impl ScanProvider for SqlHighlighter {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        language == "sql"
    }

    fn state_settings(&self) -> &[&str] {
        &["dialect"]
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("sql", SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        encode(&Carry::default())
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let dialect = cx
            .text("dialect")
            .map_or(Dialect::Generic, |d| Dialect::parse(&d));
        let mut carry = decode(state.bytes()).ok_or(Unresolved)?;
        let tokens = lex_line(line.text, dialect, &mut carry);
        let next = encode_bytes(&carry);
        if next != state.bytes() {
            *state = ScanState::new(next)?;
        }
        if let Some(out) = out {
            colour(line, &tokens, dialect, out);
        }
        Ok(())
    }
}

fn colour(line: Line, tokens: &[Token], dialect: Dialect, out: &mut Vec<ComputedDecoration>) {
    // Bytes to chars, counted once along the line.
    let (mut byte, mut char) = (0, line.start);
    let mut at = |to: usize| {
        char += line.text[byte..to].chars().count();
        byte = to;
        char
    };
    let mut last: Option<(SyntaxClass, usize)> = None;
    for token in tokens {
        let text = &line.text[token.range.clone()];
        let class = match token.kind {
            Kind::Word if line.text[..token.range.start].ends_with('.') => SyntaxClass::Name,
            Kind::Word => match classify(text, dialect) {
                Some(WordClass::Keyword) => SyntaxClass::Keyword,
                Some(WordClass::Type) => SyntaxClass::Type,
                None => SyntaxClass::Name,
            },
            Kind::QuotedIdent => SyntaxClass::Name,
            Kind::String => SyntaxClass::String,
            Kind::Number => SyntaxClass::Number,
            Kind::Param => SyntaxClass::Parameter,
            Kind::LineComment | Kind::BlockComment => SyntaxClass::Comment,
            Kind::LParen | Kind::RParen | Kind::Delimiter => SyntaxClass::Punctuation,
            Kind::Op if matches!(text, "," | ".") => SyntaxClass::Punctuation,
            Kind::Op => SyntaxClass::Operator,
            Kind::Command => SyntaxClass::Directive,
        };
        // Neighbours of one class (`))`) are one decoration.
        if last == Some((class, token.range.start))
            && let Some(previous) = out.last_mut()
        {
            previous.range.end = at(token.range.end);
        } else {
            out.push(ComputedDecoration {
                range: at(token.range.start)..at(token.range.end),
                kind: ComputedKind::Syntax(class),
            });
        }
        last = Some((class, token.range.end));
    }
}

fn encode(carry: &Carry) -> ScanState {
    ScanState::new(encode_bytes(carry)).unwrap_or_default()
}

/// `[delimiter length][delimiter][what is open]`; empty for the state
/// most lines start in.
fn encode_bytes(carry: &Carry) -> Vec<u8> {
    if *carry == Carry::default() {
        return Vec::new();
    }
    // A length over one byte is over the state's bound too.
    let len = u8::try_from(carry.delimiter.len()).unwrap_or(u8::MAX);
    let mut bytes = vec![len];
    bytes.extend_from_slice(carry.delimiter.as_bytes());
    match &carry.open {
        None => {}
        Some(Open::Comment(depth)) => {
            bytes.push(b'c');
            bytes.extend_from_slice(&depth.to_le_bytes());
        }
        Some(Open::Quoted {
            kind,
            quote,
            backslash,
        }) => {
            bytes.push(b'q');
            bytes.push(match kind {
                Kind::QuotedIdent => b'i',
                Kind::Param => b'p',
                _ => b's',
            });
            bytes.push(u8::from(*backslash));
            bytes.extend_from_slice(quote.encode_utf8(&mut [0; 4]).as_bytes());
        }
        Some(Open::Bracket) => bytes.push(b'b'),
        Some(Open::Dollar(tag)) => {
            bytes.push(b'd');
            bytes.extend_from_slice(tag.as_bytes());
        }
    }
    bytes
}

fn decode(bytes: &[u8]) -> Option<Carry> {
    let Some((len, rest)) = bytes.split_first() else {
        return Some(Carry::default());
    };
    let (delimiter, open) = rest.split_at_checked(usize::from(*len))?;
    let open = match open.split_first() {
        None => None,
        Some((b'c', depth)) => Some(Open::Comment(u32::from_le_bytes(depth.try_into().ok()?))),
        Some((b'q', [kind, backslash, quote @ ..])) => Some(Open::Quoted {
            kind: match kind {
                b'i' => Kind::QuotedIdent,
                b'p' => Kind::Param,
                _ => Kind::String,
            },
            quote: std::str::from_utf8(quote).ok()?.chars().next()?,
            backslash: *backslash == 1,
        }),
        Some((b'b', [])) => Some(Open::Bracket),
        Some((b'd', tag)) => Some(Open::Dollar(String::from_utf8(tag.to_vec()).ok()?)),
        Some(_) => return None,
    };
    Some(Carry {
        delimiter: String::from_utf8(delimiter.to_vec()).ok()?,
        open,
    })
}

#[cfg(test)]
mod tests {
    use super::super::lexer::{LexLimits, lex};
    use super::*;
    use ide_contracts::decorations::SettingValue;

    const DIALECTS: [(&str, Dialect); 5] = [
        ("generic", Dialect::Generic),
        ("postgresql", Dialect::PostgreSql),
        ("sqlserver", Dialect::SqlServer),
        ("sqlite", Dialect::Sqlite),
        ("mysql", Dialect::MySql),
    ];

    fn run(dialect: &str, text: &str) -> Result<Vec<(String, SyntaxClass)>, Unresolved> {
        let settings =
            |key: &str| (key == "dialect").then(|| SettingValue::Text(dialect.to_owned()));
        let cx = ScanContext {
            language: "sql",
            tab_size: 4,
            comments: Default::default(),
            settings: &settings,
        };
        let chars: Vec<char> = text.chars().collect();
        let mut state = SqlHighlighter.initial(&cx);
        let mut out = Vec::new();
        let mut start = 0;
        for (number, line) in text.split('\n').enumerate() {
            let line = Line {
                number,
                text: line,
                start,
            };
            SqlHighlighter.scan(&cx, line, &mut state, Some(&mut out))?;
            start += line.text.chars().count() + 1;
        }
        Ok(out
            .into_iter()
            .map(|d| match d.kind {
                ComputedKind::Syntax(class) => (chars[d.range].iter().collect(), class),
                other => panic!("{other:?}"),
            })
            .collect())
    }

    fn classes(dialect: &str, text: &str, class: SyntaxClass) -> Vec<String> {
        run(dialect, text)
            .unwrap()
            .into_iter()
            .filter(|(_, c)| *c == class)
            .map(|(t, _)| t)
            .collect()
    }

    #[test]
    fn words_strings_numbers_and_parameters() {
        let text = "select é.date, n::text from t é where id = $1 and x > 1.5e-3 -- done";
        let pg = |class| classes("postgresql", text, class);
        assert_eq!(pg(SyntaxClass::Keyword), ["select", "from", "where", "and"]);
        // After a dot a word is a name, whatever it is elsewhere.
        assert_eq!(
            pg(SyntaxClass::Name),
            ["é", "date", "n", "t", "é", "id", "x"]
        );
        assert_eq!(pg(SyntaxClass::Type), ["text"]);
        assert_eq!(pg(SyntaxClass::Parameter), ["$1"]);
        assert_eq!(pg(SyntaxClass::Number), ["1.5e-3"]);
        assert_eq!(pg(SyntaxClass::Comment), ["-- done"]);
        assert_eq!(pg(SyntaxClass::Operator), ["::", "=", ">"]);
        assert_eq!(
            classes("sqlserver", "SELECT 1\nGO\n", SyntaxClass::Directive),
            ["GO"]
        );
    }

    #[test]
    fn what_is_open_carries_to_the_next_line() {
        let string = SyntaxClass::String;
        assert_eq!(
            classes("generic", "'a\nselect''\nb' x", string),
            ["'a", "select''", "b'"]
        );
        assert_eq!(
            classes("postgresql", "$f$\nselect 1; $$\n$f$ x", string),
            ["$f$", "select 1; $$", "$f$"]
        );
        let comment = SyntaxClass::Comment;
        // Comments nest where the dialect nests them.
        let nested = "/* a /*\n b */ c\n */ select 1";
        assert_eq!(classes("postgresql", nested, comment).len(), 3);
        assert_eq!(classes("mysql", nested, comment), ["/* a /*", " b */"]);
        // The MySQL client's delimiter.
        let routine = "DELIMITER $$\nselect 1;\nend$$\nDELIMITER ;\nselect 2;";
        assert_eq!(
            classes("mysql", routine, SyntaxClass::Directive),
            ["DELIMITER $$", "DELIMITER ;"]
        );
        assert_eq!(
            classes("mysql", routine, SyntaxClass::Punctuation),
            ["$$", ";"]
        );
    }

    #[test]
    fn a_state_too_long_to_hold_is_unresolved() {
        let long = format!("${}$\nx", "t".repeat(300));
        assert_eq!(run("postgresql", &long), Err(Unresolved));
        let long = format!("DELIMITER {}\nx", "é".repeat(300));
        assert_eq!(run("mysql", &long), Err(Unresolved));
        assert!(decode(b"\x01;z").is_none());
        assert!(decode(b"\x09;").is_none());
    }

    /// The tokens of the whole text, cut at its line breaks.
    fn whole(text: &str, dialect: Dialect) -> Vec<(Kind, String)> {
        let lexed = lex(text, dialect, LexLimits::DEFAULT, || true).unwrap();
        lexed
            .tokens
            .iter()
            .flat_map(|t| {
                text[t.range.clone()]
                    .split('\n')
                    .filter(|part| !part.is_empty())
                    .map(|part| (t.kind, part.to_owned()))
            })
            .collect()
    }

    fn by_line(text: &str, dialect: Dialect) -> Vec<(Kind, String)> {
        let mut carry = Carry::default();
        let mut out = Vec::new();
        for line in text.split('\n') {
            // Through the state the host keeps, as in a real scan.
            carry = decode(&encode_bytes(&carry)).unwrap();
            for t in lex_line(line, dialect, &mut carry) {
                out.push((t.kind, line[t.range].to_owned()));
            }
        }
        out
    }

    #[test]
    fn line_by_line_agrees_with_the_whole_text() {
        const PIECES: [&str; 34] = [
            "'",
            "\"",
            "`",
            "[",
            "]",
            "$$",
            "$a$",
            "/*",
            "*/",
            "--",
            "\n",
            "\n",
            "\n",
            " ",
            ";",
            "\\",
            "a",
            "N",
            "E",
            "U&",
            ":",
            "::",
            "@",
            "#",
            "$1",
            "?",
            "1e-",
            "(",
            ")",
            "GO",
            "DELIMITER $$",
            "DELIMITER ;",
            ".x",
            "é",
        ];
        // A fixed pseudo-random sequence: the same texts every run.
        let mut seed: u64 = 0x5071_7e00;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % n as u64).unwrap()
        };
        for _ in 0..20_000 {
            let text: String = (0..next(24)).map(|_| PIECES[next(PIECES.len())]).collect();
            for (_, dialect) in DIALECTS {
                assert_eq!(
                    by_line(&text, dialect),
                    whole(&text, dialect),
                    "{dialect:?} {text:?}"
                );
            }
        }
        for (name, dialect) in DIALECTS.into_iter().skip(1) {
            let path = format!(
                "{}/tests/fixtures/dialects/{name}.sql",
                env!("CARGO_MANIFEST_DIR")
            );
            let text = std::fs::read_to_string(path).unwrap().replace('\r', "");
            assert_eq!(by_line(&text, dialect), whole(&text, dialect), "{name}");
        }
    }
}
