//! C and C++ string literals for embedded languages (ADR 0096): `"..."`
//! with escapes (and an encoding prefix: `u8`, `L`, `u`, `U`), and raw
//! strings `R"delim(...)delim"`. Adjacent literals that the compiler joins
//! (`"a" "b"`) are not decoded as one yet, and C has no raw strings (the
//! grammar only finds them in C++).

use std::ops::Range;

use ide_language_api::embedded::quoted::{self, Escaped, Holes, Rules};
use ide_language_api::embedded::{
    Decoded, LiteralCodec, PlaceholderSpelling, SegmentKind, SourceMapBuilder,
};

#[derive(Debug, Default)]
pub struct CppLiterals;

fn escape(s: &str) -> Result<(Escaped, usize), String> {
    if let Some(len) = quoted::continuation(s) {
        return Ok((Escaped::Hidden, len));
    }
    let simple = |c| Ok((Escaped::Char(c), 2));
    match s.as_bytes().get(1).copied() {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'a') => simple('\u{7}'),
        Some(b'b') => simple('\u{8}'),
        Some(b'f') => simple('\u{c}'),
        Some(b'v') => simple('\u{b}'),
        Some(b'"') => simple('"'),
        Some(b'\'') => simple('\''),
        Some(b'?') => simple('?'),
        Some(b'\\') => simple('\\'),
        Some(b'0'..=b'7') => quoted::octal(s, 3, 0o377),
        Some(b'x') => quoted::hex(s, 2, 8, true),
        Some(b'u') => quoted::hex(s, 2, 4, false),
        Some(b'U') => quoted::hex(s, 2, 8, false),
        _ => Err("an unknown escape".into()),
    }
}

const QUOTED: Rules = Rules {
    escape: Some(escape),
    quote: Some('"'),
    doubled_quote: false,
    newlines: false,
    holes: Holes::None,
};

/// The encoding prefix's length (`u8`, `L`, `u`, `U` or none).
fn prefix(lit: &str) -> usize {
    ["u8", "L", "u", "U"]
        .iter()
        .find(|p| lit.starts_with(**p))
        .map_or(0, |p| p.len())
}

/// A raw string's delimiter and body: `R"d(` … `)d"`.
fn raw(lit: &str, after_prefix: usize) -> Result<Option<(String, Range<usize>)>, String> {
    let rest = &lit[after_prefix..];
    let Some(rest) = rest.strip_prefix("R\"") else {
        return Ok(None);
    };
    let open = rest.find('(').ok_or("a raw string without `(`")?;
    let delim = &rest[..open];
    if delim.len() > 16 || delim.bytes().any(|b| b" ()\\\t\n\r\x0b\x0c".contains(&b)) {
        return Err("a bad raw string delimiter".into());
    }
    let close = format!("){delim}\"");
    if !lit.ends_with(&close) {
        return Err("an unterminated raw string".into());
    }
    let start = after_prefix + 2 + open + 1;
    let end = lit.len() - close.len();
    if end < start || lit[start..end].contains(&close) {
        return Err("the raw string closes early".into());
    }
    Ok(Some((close, start..end)))
}

impl LiteralCodec for CppLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string_literal", "raw_string_literal"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        let p = prefix(lit);
        if let Some((_, body)) = raw(lit, p)? {
            let mut map = SourceMapBuilder::new(literal.start + body.start);
            map.push(SegmentKind::Verbatim, body.len(), body.len());
            return Ok(Decoded {
                text: lit[body].to_owned(),
                map: map.finish(),
                holes: Vec::new(),
            });
        }
        if lit.len() < p + 2 || lit.as_bytes()[p] != b'"' || !lit.ends_with('"') {
            return Err("not a string literal".into());
        }
        let mut map = SourceMapBuilder::new(literal.start + p + 1);
        let mut text = String::new();
        let mut holes = Vec::new();
        quoted::decode_body(
            &lit[p + 1..lit.len() - 1],
            &QUOTED,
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
        if let Some((close, _)) = raw(lit, prefix(lit))? {
            if text.contains(&close) {
                return Err("the raw string would close early".into());
            }
            return Ok(text.to_owned());
        }
        let mut out = quoted::encode_body(text, &QUOTED)?;
        // `??=` and friends are trigraphs in older C and C++.
        if out.contains("??") {
            out = out.replace("??", "?\\?");
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::embedded::default_placeholder;

    fn decode(host: &str) -> Result<Decoded, String> {
        CppLiterals.decode(host, 0..host.len(), &default_placeholder)
    }

    #[test]
    fn strings_and_raw_strings_decode() {
        let d = decode(r#"u8"SELECT \"a\"\tFROM t\101\x42\u0043\?""#).unwrap();
        assert_eq!(d.text, "SELECT \"a\"\tFROM tABC?");
        assert_eq!(d.map.validate(), Ok(()));
        let d = decode("\"a\\\nb\"").unwrap();
        assert_eq!(d.text, "ab", "line continuation");
        let d = decode("R\"sql(SELECT \"x\"\n FROM t)\")sql\"").unwrap();
        assert_eq!(d.text, "SELECT \"x\"\n FROM t)\"");
        for bad in ["\"a\nb\"", r#""\q""#, "R\"x(a)y\"", "R\"(a)\"b)\"", "'c'"] {
            assert!(decode(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn encoding_round_trips() {
        let text = "say \"hi\"??=\n\\";
        let enc = CppLiterals.encode("\"\"", 0..2, text).unwrap();
        assert_eq!(decode(&format!("\"{enc}\"")).unwrap().text, text);
        let r = "R\"d()d\"";
        assert!(CppLiterals.encode(r, 0..r.len(), "x)d\"").is_err());
        assert_eq!(CppLiterals.encode(r, 0..r.len(), "a\")b").unwrap(), "a\")b");
    }
}
