//! JavaScript and TypeScript string literals for embedded languages
//! (ADR 0096): `'...'` and `"..."` with escapes, and template strings
//! (`` `...` ``) whose `${...}` substitutions become opaque placeholders.
//! Tagged templates decode like any template string; the tag is not read.
//! Legacy octal escapes (`\12`) are refused, as strict mode does.

use std::ops::Range;

use ide_language_api::embedded::quoted::{self, Escaped, Holes, Rules};
use ide_language_api::embedded::{Decoded, LiteralCodec, PlaceholderSpelling, SourceMapBuilder};

#[derive(Debug, Default)]
pub struct JsLiterals;

/// The body's range in `lit` and its rules.
fn shape(lit: &str) -> Result<(Range<usize>, Rules), String> {
    let quote = lit.chars().next().ok_or("an empty literal")?;
    if !matches!(quote, '\'' | '"' | '`') {
        return Err("not a string literal".into());
    }
    if lit.len() < 2 || !lit.ends_with(quote) {
        return Err("an unterminated string".into());
    }
    let template = quote == '`';
    Ok((
        1..lit.len() - 1,
        Rules {
            escape: Some(escape),
            quote: Some(quote),
            doubled_quote: false,
            newlines: template,
            holes: if template {
                Holes::DollarBrace
            } else {
                Holes::None
            },
        },
    ))
}

fn escape(s: &str) -> Result<(Escaped, usize), String> {
    if let Some(len) = quoted::continuation(s) {
        // A line continuation, also in template strings (as their cooked
        // value has it).
        return Ok((Escaped::Hidden, len));
    }
    let simple = |c| Ok((Escaped::Char(c), 2));
    match s.as_bytes().get(1).copied() {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'b') => simple('\u{8}'),
        Some(b'f') => simple('\u{c}'),
        Some(b'v') => simple('\u{b}'),
        Some(b'0') if !s.as_bytes().get(2).is_some_and(u8::is_ascii_digit) => simple('\0'),
        Some(b'1'..=b'9') | Some(b'0') => Err("legacy octal escapes are not decoded".into()),
        Some(b'x') => quoted::hex(s, 2, 2, false),
        Some(b'u') if s.as_bytes().get(2) == Some(&b'{') => {
            let close = s.find('}').ok_or("an unterminated \\u escape")?;
            let digits = &s[3..close];
            if digits.is_empty() || digits.len() > 6 {
                return Err("a bad \\u escape".into());
            }
            let v = u32::from_str_radix(digits, 16).map_err(|_| "a bad \\u escape")?;
            let c = char::from_u32(v).ok_or("a \\u escape that is not a character")?;
            Ok((Escaped::Char(c), close + 1))
        }
        Some(b'u') => quoted::hex(s, 2, 4, false),
        // Any other character escapes itself (`\'`, `\"`, `\\`, `` \` ``,
        // `\$`, `\q`).
        Some(_) => {
            let c = s[1..].chars().next().ok_or("a backslash at the end")?;
            Ok((Escaped::Char(c), 1 + c.len_utf8()))
        }
        None => Err("a backslash at the end".into()),
    }
}

impl LiteralCodec for JsLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string", "template_string"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        let (content, rules) = shape(lit)?;
        let mut map = SourceMapBuilder::new(literal.start + content.start);
        let mut text = String::with_capacity(content.len());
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

    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String> {
        let lit = host.get(literal).ok_or("not in the text")?;
        quoted::encode_body(text, &shape(lit)?.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::embedded::{Affinity, Mapped, SegmentKind, default_placeholder};

    fn decode(host: &str) -> Result<Decoded, String> {
        JsLiterals.decode(host, 0..host.len(), &default_placeholder)
    }

    #[test]
    fn quoted_strings_decode_with_a_map() {
        let host = r#""SELECT \"a\"\tFROM t\u{e9}\x41\u0042\
x""#;
        let d = decode(host).unwrap();
        assert_eq!(d.text, "SELECT \"a\"\tFROM téABx");
        assert_eq!(d.map.validate(), Ok(()));
        let f = host.find("FROM").unwrap();
        assert_eq!(d.map.to_virtual(f, Affinity::Start), Mapped::Exact(11));
        let d = decode(r"'it\'s'").unwrap();
        assert_eq!(d.text, "it's");
        for bad in [
            r#""open"#,
            "\"a\nb\"",
            r#""\12""#,
            r#""a"b""#,
            "x",
            r#""\u{110000}""#,
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn template_substitutions_are_placeholders() {
        let host = "`SELECT * FROM ${table} WHERE id = ${ids.map(i => `${i}`).join(\",\")}\n`";
        let d = decode(host).unwrap();
        assert_eq!(
            d.text, "SELECT * FROM __hole0__ WHERE id = __hole1__\n",
            "newlines kept, nested templates inside a hole skipped"
        );
        assert_eq!(d.holes[0], "${table}");
        assert!(d.holes[1].ends_with(".join(\",\")}"));
        assert!(
            d.map
                .segments()
                .iter()
                .any(|s| s.kind == SegmentKind::Placeholder)
        );
        assert_eq!(decode("`a \\${b}`").unwrap().text, "a ${b}", "escaped");
        assert!(decode("`a ${b`").is_err());
    }

    #[test]
    fn encoding_round_trips() {
        for (lit, text) in [
            (r#""""#, "say \"hi\"\n\\ \u{1}"),
            ("''", "it's \"fine\""),
            ("``", "a ${b} `c`\nd"),
        ] {
            let enc = JsLiterals.encode(lit, 0..lit.len(), text).unwrap();
            let q = &lit[..1];
            let host = format!("{q}{enc}{q}");
            assert_eq!(decode(&host).unwrap().text, text, "{host}");
        }
    }
}
