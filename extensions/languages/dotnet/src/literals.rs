//! C# string literals for embedded languages (ADR 0096): regular
//! `"..."` with escapes, verbatim `@"..."` (`""` for a quote), raw
//! `"""..."""` (one line, or lines with the closing line's indentation
//! removed), and interpolated `$"..."` / `$@"..."` whose `{...}` holes
//! become opaque placeholders. UTF-8 literals (`"..."u8`) are bytes, and
//! interpolated raw strings (`$"""..."""`) are not decoded yet.

use std::ops::Range;

use ide_language_api::embedded::quoted::{self, Escaped, Holes, Rules};
use ide_language_api::embedded::{
    Decoded, LiteralCodec, PlaceholderSpelling, SegmentKind, SourceMapBuilder,
};

#[derive(Debug, Default)]
pub struct CSharpLiterals;

fn escape(s: &str) -> Result<(Escaped, usize), String> {
    let simple = |c| Ok((Escaped::Char(c), 2));
    match s.as_bytes().get(1).copied() {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'0') => simple('\0'),
        Some(b'a') => simple('\u{7}'),
        Some(b'b') => simple('\u{8}'),
        Some(b'f') => simple('\u{c}'),
        Some(b'v') => simple('\u{b}'),
        Some(b'e') => simple('\u{1b}'),
        Some(b'"') => simple('"'),
        Some(b'\'') => simple('\''),
        Some(b'\\') => simple('\\'),
        Some(b'x') => quoted::hex(s, 2, 4, true),
        Some(b'u') => quoted::hex(s, 2, 4, false),
        Some(b'U') => quoted::hex(s, 2, 8, false),
        _ => Err("an unknown escape".into()),
    }
}

/// A literal's form.
enum Form {
    /// Between quotes, with these rules.
    Quoted(Range<usize>, Rules),
    /// Raw: the quote count and the body between the delimiters.
    Raw(usize, Range<usize>),
}

fn form(lit: &str) -> Result<Form, String> {
    if lit.ends_with("u8") || lit.ends_with("U8") {
        return Err("UTF-8 literals are bytes, not text".into());
    }
    let prefix = lit.bytes().take_while(|b| *b == b'$' || *b == b'@').count();
    let (dollars, at) = {
        let p = &lit[..prefix];
        (p.bytes().filter(|b| *b == b'$').count(), p.contains('@'))
    };
    let rest = &lit[prefix..];
    let quotes = rest.bytes().take_while(|b| *b == b'"').count();
    if quotes >= 3 {
        if dollars > 0 {
            return Err("interpolated raw strings are not decoded yet".into());
        }
        let close = "\"".repeat(quotes);
        if rest.len() < 2 * quotes || !rest.ends_with(&close) {
            return Err("an unterminated raw string".into());
        }
        return Ok(Form::Raw(quotes, prefix + quotes..lit.len() - quotes));
    }
    if quotes == 0 || lit.len() < prefix + 2 || !lit.ends_with('"') || dollars > 1 {
        return Err("not a string literal".into());
    }
    Ok(Form::Quoted(
        prefix + 1..lit.len() - 1,
        Rules {
            escape: if at { None } else { Some(escape) },
            quote: Some('"'),
            doubled_quote: at,
            newlines: at,
            holes: if dollars == 1 {
                Holes::Brace
            } else {
                Holes::None
            },
        },
    ))
}

/// A multi-line raw string's parts: the indentation (the closing line's
/// whitespace) and the content lines.
fn raw_lines(body: &str) -> Result<Option<(&str, Vec<&str>)>, String> {
    if !body.contains('\n') {
        return Ok(None);
    }
    let lines: Vec<&str> = body.split('\n').collect();
    if !lines[0].trim_end_matches('\r').trim().is_empty() {
        return Err("text after a raw string's opening quotes".into());
    }
    let closing = lines[lines.len() - 1];
    if !closing.bytes().all(|b| b == b' ' || b == b'\t') {
        return Err("a raw string's closing quotes must start their line".into());
    }
    let content = &lines[1..lines.len() - 1];
    for l in content {
        let l = l.trim_end_matches('\r');
        if !l.trim().is_empty() && !l.starts_with(closing) {
            return Err("a raw string line is indented less than its closing quotes".into());
        }
    }
    Ok(Some((closing, content.to_vec())))
}

fn decode_raw(
    lit: &str,
    start: usize,
    quotes: usize,
    body: Range<usize>,
) -> Result<Decoded, String> {
    let text_body = &lit[body.clone()];
    let close = "\"".repeat(quotes);
    if text_body.contains(&close) {
        return Err("the raw string closes early".into());
    }
    let mut map = SourceMapBuilder::new(start + body.start);
    let Some((indent, lines)) = raw_lines(text_body)? else {
        if text_body.starts_with('"') || text_body.ends_with('"') {
            return Err("a one-line raw string cannot start or end with a quote".into());
        }
        map.push(SegmentKind::Verbatim, text_body.len(), text_body.len());
        return Ok(Decoded {
            text: text_body.to_owned(),
            map: map.finish(),
            holes: Vec::new(),
        });
    };
    let mut text = String::new();
    let first = text_body.find('\n').expect("multi-line") + 1;
    map.push(SegmentKind::Hidden, first, 0);
    for (n, line) in lines.iter().enumerate() {
        let cr = usize::from(line.ends_with('\r'));
        let content = &line[..line.len() - cr];
        let strip = if content.trim().is_empty() {
            content.len()
        } else {
            indent.len()
        };
        map.push(SegmentKind::Hidden, strip, 0);
        let kept = &content[strip..];
        map.push(SegmentKind::Verbatim, kept.len(), kept.len());
        text.push_str(kept);
        if n + 1 < lines.len() {
            if cr == 1 {
                map.push(SegmentKind::Escape, 2, 1);
            } else {
                map.push(SegmentKind::Verbatim, 1, 1);
            }
            text.push('\n');
        } else {
            // The last line break and the closing line: not text.
            map.push(SegmentKind::Hidden, cr + 1 + indent.len(), 0);
        }
    }
    Ok(Decoded {
        text,
        map: map.finish(),
        holes: Vec::new(),
    })
}

impl LiteralCodec for CSharpLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &[
            "string_literal",
            "verbatim_string_literal",
            "raw_string_literal",
            "interpolated_string_expression",
        ]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        match form(lit)? {
            Form::Raw(quotes, body) => decode_raw(lit, literal.start, quotes, body),
            Form::Quoted(content, rules) => {
                let mut map = SourceMapBuilder::new(literal.start + content.start);
                let mut text = String::new();
                let mut holes = Vec::new();
                quoted::decode_body(
                    &lit[content],
                    &rules,
                    &mut map,
                    &mut text,
                    &mut holes,
                    placeholder,
                )?;
                Ok(Decoded {
                    text,
                    map: map.finish(),
                    holes,
                })
            }
        }
    }

    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String> {
        let lit = host.get(literal).ok_or("not in the text")?;
        match form(lit)? {
            Form::Quoted(_, rules) => quoted::encode_body(text, &rules),
            Form::Raw(quotes, body) => {
                if text.contains(&"\"".repeat(quotes)) {
                    return Err("the raw string cannot hold that many quotes in a row".into());
                }
                match raw_lines(&lit[body])? {
                    None if text.contains('\n') => {
                        Err("a one-line raw string cannot hold a newline".into())
                    }
                    None => Ok(text.to_owned()),
                    Some((indent, _)) => Ok(text.replace('\n', &format!("\n{indent}"))),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::embedded::default_placeholder;

    fn decode(host: &str) -> Result<Decoded, String> {
        CSharpLiterals.decode(host, 0..host.len(), &default_placeholder)
    }

    #[test]
    fn regular_verbatim_and_interpolated_strings() {
        let d = decode(r#""SELECT \"a\"\tFROM t\x41\u0042""#).unwrap();
        assert_eq!(d.text, "SELECT \"a\"\tFROM tAB");
        assert_eq!(d.map.validate(), Ok(()));
        let d = decode("@\"C:\\dir\n\"\"q\"\"\"").unwrap();
        assert_eq!(d.text, "C:\\dir\n\"q\"");
        let d = decode(r#"$"SELECT * FROM {table} WHERE a = {{x}} AND b = {f("}")}""#).unwrap();
        assert_eq!(
            d.text,
            "SELECT * FROM __hole0__ WHERE a = {x} AND b = __hole1__"
        );
        assert_eq!(d.holes, ["{table}", "{f(\"}\")}"]);
        for bad in [
            r#""a"u8"#,
            "\"a\nb\"",
            r#""\q""#,
            r#"$"a } b""#,
            r#"$"""a{b}""""#,
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn raw_strings_lose_the_closing_lines_indentation() {
        let d = decode(r#""""SELECT "a" FROM t""""#).unwrap();
        assert_eq!(d.text, "SELECT \"a\" FROM t");
        let host = "\"\"\"\n    SELECT \"a\",\n\n      b\n    FROM t\n    \"\"\"";
        let d = decode(host).unwrap();
        assert_eq!(d.text, "SELECT \"a\",\n\n  b\nFROM t");
        assert_eq!(d.map.validate(), Ok(()));
        for bad in [
            "\"\"\"\n  a\n    \"\"\"",
            "\"\"\"x\n a\n \"\"\"",
            "\"\"\" a \"\"\"\" \"\"\"",
        ] {
            assert!(decode(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn encoding_round_trips() {
        for lit in ["\"\"", "@\"\"", "$\"\""] {
            let text = "say \"hi\" {x}\n\\";
            let Ok(enc) = CSharpLiterals.encode(lit, 0..lit.len(), text) else {
                panic!("{lit}");
            };
            let host = format!("{}{enc}\"", &lit[..lit.len() - 1]);
            assert_eq!(decode(&host).unwrap().text, text, "{host}");
        }
        let raw = "\"\"\"\n  x\n  \"\"\"";
        let enc = CSharpLiterals
            .encode(raw, 0..raw.len(), "a\nb \"\" c")
            .unwrap();
        let host = format!("\"\"\"\n  {enc}\n  \"\"\"");
        assert_eq!(decode(&host).unwrap().text, "a\nb \"\" c");
        assert!(CSharpLiterals.encode(raw, 0..raw.len(), "\"\"\"").is_err());
    }
}
