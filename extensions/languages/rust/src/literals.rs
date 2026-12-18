//! Rust string literals for embedded languages (ADR 0096): `"..."` with
//! escapes and `r"..."` / `r#"..."#` raw strings. Byte and C strings are
//! not decoded (their content is not text of another language).
//!
//! Rust literals have no interpolation (format strings are a macro's
//! convention, not the literal's), so no placeholders are produced.

use std::ops::Range;

use ide_language_api::embedded::{
    Decoded, LiteralCodec, PlaceholderSpelling, SegmentKind, SourceMapBuilder,
};

#[derive(Debug, Default)]
pub struct RustLiterals;

/// The parts of a literal: where its content is and how many `#`s a raw
/// one has (`None` for an escaped literal).
fn parts(lit: &str) -> Result<(Range<usize>, Option<usize>), String> {
    if let Some(rest) = lit.strip_prefix('r') {
        let hashes = rest.bytes().take_while(|b| *b == b'#').count();
        let open = 1 + hashes;
        if lit.as_bytes().get(open) != Some(&b'"') {
            return Err("not a string literal".into());
        }
        let close = format!("\"{}", "#".repeat(hashes));
        if lit.len() < open + 1 + close.len() || !lit.ends_with(&close) {
            return Err("an unterminated raw string".into());
        }
        let content = open + 1..lit.len() - close.len();
        if lit[content.clone()].contains(&close) {
            return Err("the raw string closes early".into());
        }
        return Ok((content, Some(hashes)));
    }
    if !lit.starts_with('"') {
        return Err("byte, C and other literals are not decoded".into());
    }
    if lit.len() < 2 || !lit.ends_with('"') {
        return Err("an unterminated string".into());
    }
    Ok((1..lit.len() - 1, None))
}

impl LiteralCodec for RustLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string_literal", "raw_string_literal"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        _placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        let (content, raw) = parts(lit)?;
        let body = &lit[content.clone()];
        let mut map = SourceMapBuilder::new(literal.start + content.start);
        if raw.is_some() {
            map.push(SegmentKind::Verbatim, body.len(), body.len());
            return Ok(Decoded {
                text: body.to_owned(),
                map: map.finish(),
                holes: Vec::new(),
            });
        }
        let mut text = String::with_capacity(body.len());
        let bytes = body.as_bytes();
        let mut i = 0;
        let mut run = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => return Err("the string closes early".into()),
                b'\\' => {
                    map.push(SegmentKind::Verbatim, run, run);
                    text.push_str(&body[i - run..i]);
                    run = 0;
                    let (decoded, len) = escape(&body[i..])?;
                    match decoded {
                        // `\` at a line end skips the newline and the
                        // next line's leading whitespace.
                        None => map.push(SegmentKind::Hidden, len, 0),
                        Some(c) => {
                            map.push(SegmentKind::Escape, len, c.len_utf8());
                            text.push(c);
                        }
                    }
                    i += len;
                }
                _ => {
                    run += 1;
                    i += 1;
                }
            }
        }
        map.push(SegmentKind::Verbatim, run, run);
        text.push_str(&body[bytes.len() - run..]);
        Ok(Decoded {
            text,
            map: map.finish(),
            holes: Vec::new(),
        })
    }

    fn encode(&self, host: &str, literal: Range<usize>, text: &str) -> Result<String, String> {
        let lit = host.get(literal).ok_or("not in the text")?;
        match parts(lit)?.1 {
            Some(hashes) => {
                let close = format!("\"{}", "#".repeat(hashes));
                if text.contains(&close) || (hashes == 0 && text.contains('"')) {
                    return Err("the raw string would close early".into());
                }
                Ok(text.to_owned())
            }
            None => {
                let mut out = String::with_capacity(text.len());
                for c in text.chars() {
                    match c {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        '\n' | '\t' => out.push(c),
                        '\r' => out.push_str("\\r"),
                        c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
                        c => out.push(c),
                    }
                }
                Ok(out)
            }
        }
    }
}

/// One escape at the start of `s`: the character (`None` for a line
/// continuation) and the bytes it takes.
fn escape(s: &str) -> Result<(Option<char>, usize), String> {
    let b = s.as_bytes();
    let simple = |c| Ok((Some(c), 2));
    match b.get(1) {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'0') => simple('\0'),
        Some(b'\\') => simple('\\'),
        Some(b'"') => simple('"'),
        Some(b'\'') => simple('\''),
        Some(b'x') => {
            let hex = s.get(2..4).ok_or("a short \\x escape")?;
            let v = u8::from_str_radix(hex, 16).map_err(|_| "a bad \\x escape")?;
            if v > 0x7f {
                return Err("\\x escapes above 7F are not text".into());
            }
            Ok((Some(char::from(v)), 4))
        }
        Some(b'u') => {
            let close = s.find('}').ok_or("an unterminated \\u escape")?;
            let digits: String = s
                .get(3..close)
                .ok_or("a bad \\u escape")?
                .chars()
                .filter(|c| *c != '_')
                .collect();
            if s.as_bytes().get(2) != Some(&b'{') || digits.is_empty() || digits.len() > 6 {
                return Err("a bad \\u escape".into());
            }
            let v = u32::from_str_radix(&digits, 16).map_err(|_| "a bad \\u escape")?;
            let c = char::from_u32(v).ok_or("a \\u escape that is not a character")?;
            Ok((Some(c), close + 1))
        }
        Some(b'\n') => {
            let rest = &s[2..];
            let skipped = rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
            Ok((None, 2 + skipped))
        }
        Some(b'\r') if b.get(2) == Some(&b'\n') => {
            let rest = &s[3..];
            let skipped = rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
            Ok((None, 3 + skipped))
        }
        _ => Err("an unknown escape".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::LanguageId;
    use ide_language_api::embedded::{
        Affinity, EditRefusal, EmbeddedRegion, HostLiteral, Mapped, Provenance, RegionSource,
        Target, edit_to_host,
    };

    fn none(_: usize) -> String {
        unreachable!("Rust literals have no holes")
    }

    fn decode(host: &str) -> Decoded {
        RustLiterals.decode(host, 0..host.len(), &none).unwrap()
    }

    #[test]
    fn escapes_decode_with_a_map() {
        let host = r#""a\tb\u{e9}\"c\
            d""#;
        let d = decode(host);
        assert_eq!(d.text, "a\tbé\"cd");
        assert_eq!(d.map.validate(), Ok(()));
        assert_eq!(d.map.host(), 1..host.len() - 1);
        // `b` round-trips; inside `\u{e9}` snaps by affinity.
        let b = host.find('b').unwrap();
        assert_eq!(d.map.to_virtual(b, Affinity::Start), Mapped::Exact(2));
        let u = host.find("\\u").unwrap();
        assert_eq!(d.map.to_virtual(u + 2, Affinity::Start), Mapped::Snapped(3));
        assert_eq!(d.map.to_virtual(u + 2, Affinity::End), Mapped::Snapped(5));
        // `d` after the line continuation.
        let dpos = host.rfind('d').unwrap();
        assert_eq!(d.map.to_host(7, Affinity::End), Mapped::Exact(dpos));
    }

    #[test]
    fn raw_strings_are_verbatim_and_others_refused() {
        let d = decode(r###"r#"SELECT "x" FROM t"#"###);
        assert_eq!(d.text, r#"SELECT "x" FROM t"#);
        for bad in [
            r#"b"bytes""#,
            r#"c"cstr""#,
            r#""open"#,
            r#""bad \q""#,
            r#""a"b""#,
            r##"r#"a"#"#"##,
        ] {
            assert!(
                RustLiterals.decode(bad, 0..bad.len(), &none).is_err(),
                "{bad}"
            );
        }
    }

    fn region(host: &str, revision: u64) -> EmbeddedRegion {
        let d = decode(host);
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
                host_revision: revision,
            },
            depth: 0,
        }
    }

    #[test]
    fn edits_are_encoded_mapped_and_validated() {
        let host = r#""select \"a\" from t""#;
        let r = region(host, 3);
        assert_eq!(r.text, r#"select "a" from t"#);
        let edit = |virt: Range<usize>, text: &str, rev| {
            edit_to_host(
                &HostLiteral {
                    text: host,
                    revision: rev,
                    literal: &(0..host.len()),
                    codec: &RustLiterals,
                    placeholder: &none,
                },
                &r,
                virt,
                text,
            )
        };
        // Replace `select` with `SELECT "b"`: quotes are escaped.
        let (range, text) = edit(0..6, "SELECT \"b\"", 3).unwrap();
        assert_eq!(range, 1..7);
        assert_eq!(text, r#"SELECT \"b\""#);
        // Stale, or half of an escape.
        assert_eq!(edit(0..6, "x", 4), Err(EditRefusal::Stale));
        assert_eq!(
            edit(7..8, "", 3).map(|(r, _)| r),
            Ok(8..10),
            "a whole escape maps"
        );
        let raw = r###"r#"a "b" c"#"###;
        let rr = region(raw, 1);
        assert!(matches!(
            edit_to_host(
                &HostLiteral {
                    text: raw,
                    revision: 1,
                    literal: &(0..raw.len()),
                    codec: &RustLiterals,
                    placeholder: &none
                },
                &rr,
                0..1,
                "\"#"
            ),
            Err(EditRefusal::Encode(_))
        ));
        let (range, text) = edit_to_host(
            &HostLiteral {
                text: raw,
                revision: 1,
                literal: &(0..raw.len()),
                codec: &RustLiterals,
                placeholder: &none,
            },
            &rr,
            0..1,
            "\"x\"",
        )
        .unwrap();
        assert_eq!((range, text.as_str()), (3..4, "\"x\""));
    }

    #[test]
    fn several_edits_are_validated_together() {
        use ide_language_api::embedded::edits_to_host;
        let host = "\"select a,\\tb from t\"";
        let r = region(host, 1);
        assert_eq!(r.text, "select a,\tb from t");
        let lit = HostLiteral {
            text: host,
            revision: 1,
            literal: &(0..host.len()),
            codec: &RustLiterals,
            placeholder: &none,
        };
        let edits = [(0..6, "SELECT".to_owned()), (12..16, "FROM".to_owned())];
        let mapped = edits_to_host(&lit, &r, &edits).unwrap();
        assert_eq!(
            mapped,
            [(1..7, "SELECT".to_owned()), (14..18, "FROM".to_owned())]
        );
        // Overlapping edits are refused whole.
        let overlapping = [(0..6, "x".to_owned()), (5..8, "y".to_owned())];
        assert_eq!(
            edits_to_host(&lit, &r, &overlapping),
            Err(EditRefusal::Unmapped)
        );
    }

    /// Multi-byte characters: positions inside one never map an edit, and
    /// the bytes after them map exactly (a regression guard for byte
    /// offsets as the canonical unit).
    #[test]
    fn edits_respect_unicode_boundaries() {
        let host = "\"é😀 \\u{e9}x\"";
        let r = region(host, 1);
        assert_eq!(r.text, "é😀 éx");
        let edit = |virt: Range<usize>, text: &str| {
            edit_to_host(
                &HostLiteral {
                    text: host,
                    revision: 1,
                    literal: &(0..host.len()),
                    codec: &RustLiterals,
                    placeholder: &none,
                },
                &r,
                virt,
                text,
            )
        };
        // Inside é (2 bytes) and inside 😀 (4 bytes): refused.
        assert_eq!(edit(1..1, "x"), Err(EditRefusal::Unmapped));
        assert_eq!(edit(3..5, ""), Err(EditRefusal::Unmapped));
        // Replacing the emoji maps to its four host bytes.
        assert_eq!(edit(2..6, "ü"), Ok((3..7, "ü".into())));
        // The escaped é is a whole escape; the x after it is exact.
        let x = r.text.find('x').unwrap();
        let host_x = host.find('x').unwrap();
        assert_eq!(edit(x..x + 1, "y"), Ok((host_x..host_x + 1, "y".into())));
    }
}
