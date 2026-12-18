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

/// Most parts of one implicitly concatenated string that are decoded.
const MAX_PARTS: usize = 256;

/// The parts of a literal, relative to it: one for a plain string, or
/// each string of an implicit concatenation (`"a" "b"`, across lines in
/// brackets, with comments and line continuations between). Anything
/// else between the parts is an error.
fn parts(lit: &str) -> Result<Vec<Range<usize>>, String> {
    let bytes = lit.as_bytes();
    let mut parts = Vec::new();
    let mut i = 0;
    loop {
        // Between parts: blanks, comments and line continuations.
        while i < bytes.len() {
            match bytes[i] {
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => i += 1,
                b'\\' if matches!(bytes.get(i + 1), Some(b'\n' | b'\r')) => i += 2,
                b'#' => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                _ => break,
            }
        }
        if i == bytes.len() {
            break;
        }
        if parts.len() == MAX_PARTS {
            return Err("too many concatenated parts".into());
        }
        let len = part_len(&lit[i..])?;
        parts.push(i..i + len);
        i += len;
    }
    if parts.is_empty() {
        return Err("not a string literal".into());
    }
    Ok(parts)
}

/// The length of the string literal at the start of `s`. A quote inside
/// an f-string's replacement field is refused rather than guessed at.
fn part_len(s: &str) -> Result<usize, String> {
    let prefix = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    let format = s[..prefix].to_ascii_lowercase().contains('f');
    let quote = ["\"\"\"", "'''", "\"", "'"]
        .into_iter()
        .find(|q| s[prefix..].starts_with(q))
        .ok_or("not a string literal")?;
    let bytes = s.as_bytes();
    let mut i = prefix + quote.len();
    let mut depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if depth == 0 && matches!(b, b'"' | b'\'') && bytes[i..].starts_with(quote.as_bytes()) {
            return Ok(i + quote.len());
        }
        match b {
            b'\\' => {
                i += 1 + s[i + 1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            b'\n' if quote.len() == 1 => return Err("a newline in a single-quoted string".into()),
            b'{' | b'}' if format && depth == 0 && bytes.get(i + 1) == Some(&b) => {
                i += 2;
                continue;
            }
            b'{' if format => depth += 1,
            b'}' if format && depth > 0 => depth -= 1,
            b'"' | b'\'' if depth > 0 => {
                return Err("a quote inside a replacement field".into());
            }
            _ => {}
        }
        i += 1;
    }
    Err("an unterminated string".into())
}

/// Decode one part's content (`body`) onto the shared map and text.
fn decode_part(
    body: &str,
    shape: &Shape,
    map: &mut SourceMapBuilder,
    text: &mut String,
    holes: &mut Vec<String>,
    placeholder: PlaceholderSpelling<'_>,
) -> Result<(), String> {
    let single = shape.quote.len() == 1;
    let close = shape.quote.as_bytes()[0];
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
            flush(map, text, i, &mut run);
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
                flush(map, text, i, &mut run);
                map.push(SegmentKind::Escape, 2, 1);
                text.push(char::from(b));
                i += 2;
                continue;
            }
            if b == b'}' {
                return Err("a single } in an f-string".into());
            }
            flush(map, text, i, &mut run);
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
    flush(map, text, i, &mut run);
    Ok(())
}

/// How `text` is written in a part shaped `shape`.
fn encode_part(shape: &Shape, text: &str) -> Result<String, String> {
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

impl LiteralCodec for PythonLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string", "concatenated_string"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        let mut map = None;
        let mut text = String::with_capacity(lit.len());
        let mut holes = Vec::new();
        let mut previous_end: Option<usize> = None;
        for part in parts(lit)? {
            let shape = shape(&lit[part.clone()])?;
            let content = part.start + shape.content.start..part.start + shape.content.end;
            let map =
                map.get_or_insert_with(|| SourceMapBuilder::new(literal.start + content.start));
            // Closing quote, what lies between, and the next opening:
            // hidden, so no edit can land there.
            if let Some(end) = previous_end {
                map.push(SegmentKind::Hidden, content.start - end, 0);
            }
            decode_part(
                &lit[content.clone()],
                &shape,
                map,
                &mut text,
                &mut holes,
                placeholder,
            )?;
            previous_end = Some(content.end);
        }
        Ok(Decoded {
            text,
            map: map.ok_or("not a string literal")?.finish(),
            holes,
        })
    }

    /// Encoded for every part's quoting; refused when the parts would
    /// need different spellings (the edit could land in any of them).
    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String> {
        let lit = host.get(literal).ok_or("not in the text")?;
        let mut spelling: Option<String> = None;
        for part in parts(lit)? {
            let out = encode_part(&shape(&lit[part])?, text)?;
            match &spelling {
                Some(s) if *s != out => {
                    return Err("the concatenated parts would spell the text differently".into());
                }
                Some(_) => {}
                None => spelling = Some(out),
            }
        }
        spelling.ok_or_else(|| "not a string literal".into())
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

    #[test]
    fn concatenated_strings_are_one_region_with_hidden_joins() {
        let host = "(\"SELECT id \"  # columns\n f'FROM {table} '\n  \\\n 'WHERE x = 1')";
        let lit = 1..host.len() - 1;
        let d = PythonLiterals.decode(host, lit.clone(), &hole).unwrap();
        assert_eq!(d.text, "SELECT id FROM __hole0__ WHERE x = 1");
        assert_eq!(d.holes, ["{table}"]);
        assert_eq!(d.map.validate(), Ok(()));
        // The join (quotes, comment, continuation) maps to no text: a
        // host position inside it snaps to an edge.
        let comment = host.find("# columns").unwrap();
        assert!(!matches!(
            d.map.to_virtual(comment, Affinity::Start),
            Mapped::Exact(_)
        ));
        let from = host.find("FROM").unwrap();
        assert_eq!(d.map.to_virtual(from, Affinity::Start), Mapped::Exact(10));
        // Parts must be strings, and quotes in fields are refused.
        for bad in ["'a' + 'b'", "'a' x", "f'{d[\"k\"]}' 'b'", "'a' b'c'"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn edits_into_concatenations_need_one_spelling() {
        let host = "'select ' \"from t\"";
        let r = region(host);
        let literal = 0..host.len();
        let edit = |virt: Range<usize>, text: &str| {
            edit_to_host(
                &HostLiteral {
                    text: host,
                    revision: 1,
                    literal: &literal,
                    codec: &PythonLiterals,
                    placeholder: &hole,
                },
                &r,
                virt,
                text,
            )
        };
        assert_eq!(r.text, "select from t");
        // Plain words are spelled alike in both parts.
        assert_eq!(edit(0..6, "SELECT"), Ok((1..7, "SELECT".into())));
        assert_eq!(edit(7..11, "FROM"), Ok((11..15, "FROM".into())));
        // A quote needs escaping in one part and not the other: refused.
        assert!(matches!(edit(0..0, "'"), Err(EditRefusal::Encode(_))));
        // Across the join: refused.
        assert_eq!(edit(5..8, "x"), Err(EditRefusal::Opaque));
    }
}
