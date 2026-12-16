//! Python string literals for embedded languages (ADR 0096): plain, raw
//! and f-strings, single or triple quoted. Bytes literals are not
//! decoded. An f-string's replacement fields (`{name}`, `{x!r:>8}`) are
//! interpolation holes: each becomes an opaque placeholder, and its
//! expression is never evaluated or read for meaning.

use std::ops::Range;

use ide_language_api::embedded::{
    Decoded, LiteralCodec, PlaceholderSpelling, SegmentKind, SourceMapBuilder,
};

#[derive(Debug, Default)]
pub struct PythonLiterals;

/// The shape of a literal.
struct Shape {
    raw: bool,
    format: bool,
    quote: &'static str,
    content: Range<usize>,
}

fn shape(lit: &str) -> Result<Shape, String> {
    let prefix = lit.bytes().take_while(u8::is_ascii_alphabetic).count();
    let letters = lit[..prefix].to_ascii_lowercase();
    if letters.len() > 2 || letters.chars().any(|c| !"rfu".contains(c)) {
        return Err("bytes and other literals are not decoded".into());
    }
    let rest = &lit[prefix..];
    let quote = ["\"\"\"", "'''", "\"", "'"]
        .into_iter()
        .find(|q| rest.starts_with(q))
        .ok_or("not a string literal")?;
    let open = prefix + quote.len();
    if lit.len() < open + quote.len() || !lit.ends_with(quote) {
        return Err("an unterminated string".into());
    }
    Ok(Shape {
        raw: letters.contains('r'),
        format: letters.contains('f'),
        quote,
        content: open..lit.len() - quote.len(),
    })
}

impl LiteralCodec for PythonLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        let shape = shape(lit)?;
        let body = &lit[shape.content.clone()];
        let single = shape.quote.len() == 1;
        let close = shape.quote.as_bytes()[0];
        let mut map = SourceMapBuilder::new(literal.start + shape.content.start);
        let mut text = String::with_capacity(body.len());
        let mut holes = Vec::new();
        let bytes = body.as_bytes();
        let (mut i, mut run) = (0, 0);
        let flush = |map: &mut SourceMapBuilder, text: &mut String, i: usize, run: &mut usize| {
            map.push(SegmentKind::Verbatim, *run, *run);
            text.push_str(&body[i - *run..i]);
            *run = 0;
        };
        while i < bytes.len() {
            let b = bytes[i];
            if b == close && (single || body[i..].starts_with(shape.quote)) {
                return Err("the string closes early".into());
            }
            if single && b == b'\n' {
                return Err("a newline in a single-quoted string".into());
            }
            if b == b'\\' {
                if i + 1 >= bytes.len() {
                    return Err("a backslash before the closing quote".into());
                }
                if shape.raw {
                    // Kept as written; it only stops the next quote
                    // from closing the string.
                    run += 1 + bytes[i + 1..].iter().take(1).count();
                    i += 2;
                    continue;
                }
                flush(&mut map, &mut text, i, &mut run);
                let (decoded, len) = escape(&body[i..])?;
                match decoded {
                    Escaped::Continuation => map.push(SegmentKind::Hidden, len, 0),
                    Escaped::Char(c) => {
                        map.push(SegmentKind::Escape, len, c.len_utf8());
                        text.push(c);
                    }
                    // An unknown escape stays as written (Python keeps
                    // the backslash), which regular expressions rely on.
                    Escaped::Kept => {
                        run = len;
                        i += len;
                        continue;
                    }
                }
                i += len;
                continue;
            }
            if shape.format && (b == b'{' || b == b'}') {
                if bytes.get(i + 1) == Some(&b) {
                    flush(&mut map, &mut text, i, &mut run);
                    map.push(SegmentKind::Escape, 2, 1);
                    text.push(char::from(b));
                    i += 2;
                    continue;
                }
                if b == b'}' {
                    return Err("a single } in an f-string".into());
                }
                flush(&mut map, &mut text, i, &mut run);
                let len = field(&body[i..])?;
                let spelling = placeholder(holes.len());
                holes.push(body[i..i + len].to_owned());
                map.push(SegmentKind::Placeholder, len, spelling.len());
                text.push_str(&spelling);
                i += len;
                continue;
            }
            run += 1;
            i += 1;
        }
        flush(&mut map, &mut text, i, &mut run);
        Ok(Decoded {
            text,
            map: map.finish(),
            holes,
        })
    }

    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String> {
        let lit = host.get(literal).ok_or("not in the text")?;
        let shape = shape(lit)?;
        let single = shape.quote.len() == 1;
        let quote = shape.quote.chars().next().unwrap_or('"');
        if shape.raw {
            if text.contains(shape.quote) || (single && text.contains(quote)) {
                return Err("a raw string cannot hold its own quote".into());
            }
            if single && text.contains('\n') {
                return Err("a single-quoted raw string cannot hold a newline".into());
            }
            if text.ends_with('\\') {
                return Err("a raw string edit cannot end with a backslash".into());
            }
        }
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '{' | '}' if shape.format => {
                    out.push(c);
                    out.push(c);
                }
                _ if shape.raw => out.push(c),
                '\\' => out.push_str("\\\\"),
                c if c == quote => {
                    out.push('\\');
                    out.push(c);
                }
                '\n' if single => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c if c.is_control() && c != '\n' && c != '\t' => {
                    out.push_str(&format!("\\U{:08x}", c as u32));
                }
                c => out.push(c),
            }
        }
        Ok(out)
    }
}

enum Escaped {
    Char(char),
    Continuation,
    Kept,
}

fn escape(s: &str) -> Result<(Escaped, usize), String> {
    let b = s.as_bytes();
    let simple = |c| Ok((Escaped::Char(c), 2));
    let hex = |digits: usize| -> Result<(Escaped, usize), String> {
        let h = s.get(2..2 + digits).ok_or("a short escape")?;
        let v = u32::from_str_radix(h, 16).map_err(|_| "a bad hex escape")?;
        let c = char::from_u32(v).ok_or("an escape that is not a character")?;
        Ok((Escaped::Char(c), 2 + digits))
    };
    match b.get(1).copied() {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'a') => simple('\u{7}'),
        Some(b'b') => simple('\u{8}'),
        Some(b'f') => simple('\u{c}'),
        Some(b'v') => simple('\u{b}'),
        Some(b'\\') => simple('\\'),
        Some(b'\'') => simple('\''),
        Some(b'"') => simple('"'),
        Some(b'x') => hex(2),
        Some(b'u') => hex(4),
        Some(b'U') => hex(8),
        Some(b'N') => Err("named escapes are not decoded".into()),
        Some(b'0'..=b'7') => {
            let n = b[1..]
                .iter()
                .take(3)
                .take_while(|c| (b'0'..=b'7').contains(c))
                .count();
            let v = u32::from_str_radix(&s[1..1 + n], 8).map_err(|_| "a bad octal escape")?;
            let c = char::from_u32(v).ok_or("a bad octal escape")?;
            Ok((Escaped::Char(c), 1 + n))
        }
        Some(b'\n') => Ok((Escaped::Continuation, 2)),
        Some(b'\r') if b.get(2) == Some(&b'\n') => Ok((Escaped::Continuation, 3)),
        Some(_) => {
            let next = s[1..].chars().next().map_or(1, char::len_utf8);
            Ok((Escaped::Kept, 1 + next))
        }
        None => Err("a backslash at the end".into()),
    }
}

/// The length of the replacement field at the start of `s` (`{` to its
/// matching `}`), counting nested braces. Bounded by the literal.
fn field(s: &str) -> Result<usize, String> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i + 1);
                }
            }
            _ => {}
        }
    }
    Err("an unterminated replacement field".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::LanguageId;
    use ide_language_api::embedded::{
        Affinity, EditRefusal, EmbeddedRegion, HostLiteral, Mapped, Provenance, RegionSource,
        Target, edit_to_host,
    };

    fn hole(n: usize) -> String {
        format!("__hole{n}__")
    }

    fn decode(host: &str) -> Result<Decoded, String> {
        PythonLiterals.decode(host, 0..host.len(), &hole)
    }

    #[test]
    fn plain_raw_and_triple_quoted_literals_decode() {
        assert_eq!(decode(r"'a\tb\x41'").unwrap().text, "a\tbA");
        // Unknown escapes keep the backslash, raw strings everything.
        assert_eq!(decode(r"'\d+'").unwrap().text, r"\d+");
        assert_eq!(decode(r#"r'\d+\''"#).unwrap().text, r"\d+\'");
        assert_eq!(decode("\"\"\"a\n'b'\"\"\"").unwrap().text, "a\n'b'");
        assert_eq!(decode("'a\\\nb'").unwrap().text, "ab");
        for bad in ["b'x'", "'open", "'a\nb'", r"'\N{DASH}'", "'a'b'", r"'\'"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn f_string_fields_are_opaque_placeholders() {
        let host = "f\"SELECT * FROM t WHERE id = {user.id!r} AND x = '{{lit}}' AND n = $1\"";
        let d = decode(host).unwrap();
        assert_eq!(
            d.text,
            "SELECT * FROM t WHERE id = __hole0__ AND x = '{lit}' AND n = $1"
        );
        assert_eq!(d.holes, ["{user.id!r}"]);
        assert_eq!(d.map.validate(), Ok(()));
        // Inside the field, nothing maps; its edges do.
        let field = host.find("{user").unwrap();
        assert_eq!(
            d.map.to_virtual(field + 3, Affinity::Start),
            Mapped::Unmappable
        );
        assert_eq!(d.map.to_virtual(field, Affinity::Start), Mapped::Exact(27));
        // `$1` is the target's own parameter, kept as written.
        assert!(d.text.ends_with("$1"));
        assert!(decode("f'{a'").is_err());
        assert!(decode("f'a}b'").is_err());
    }

    fn region(host: &str) -> EmbeddedRegion {
        let d = decode(host).unwrap();
        EmbeddedRegion {
            host: d.map.host(),
            literal: 0..host.len(),
            target: Target {
                language: LanguageId::new("sql"),
                dialect: None,
            },
            text: d.text,
            map: d.map,
            provenance: Provenance {
                source: RegionSource::Annotation,
                contributor: "test".into(),
                activation: 1,
                host_revision: 1,
            },
            depth: 0,
        }
    }

    #[test]
    fn edits_keep_quotes_braces_and_holes() {
        let host = "f'select {x} from t'";
        let r = region(host);
        let edit = |virt: Range<usize>, text: &str| {
            edit_to_host(
                &HostLiteral {
                    text: host,
                    revision: 1,
                    literal: &(0..host.len()),
                    codec: &PythonLiterals,
                    placeholder: &hole,
                },
                &r,
                virt,
                text,
            )
        };
        // Braces and quotes are escaped for an f-string in single quotes.
        let (range, text) = edit(0..6, "SELECT '{a}'").unwrap();
        assert_eq!(range, 2..8);
        assert_eq!(text, r"SELECT \'{{a}}\'");
        // An edit into the placeholder is refused; one around it is not.
        assert_eq!(edit(9..12, ""), Err(EditRefusal::Opaque));
        assert_eq!(edit(18..22, "y").map(|(r, _)| r), Ok(14..18));
        // A raw string cannot take its own quote.
        let raw = r"r'\d+'";
        let rr = region(raw);
        assert!(matches!(
            edit_to_host(
                &HostLiteral {
                    text: raw,
                    revision: 1,
                    literal: &(0..raw.len()),
                    codec: &PythonLiterals,
                    placeholder: &hole
                },
                &rr,
                0..0,
                "'"
            ),
            Err(EditRefusal::Encode(_))
        ));
    }
}
