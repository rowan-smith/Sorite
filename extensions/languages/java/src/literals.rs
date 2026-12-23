//! Java string literals for embedded languages (ADR 0096): `"..."` with
//! escapes, and text blocks (`"""` on its own line, then lines) with the
//! incidental indentation and trailing spaces removed as the compiler
//! removes them (JLS 3.10.6). Java has no interpolation.
//!
//! Unicode escapes (`\u0041`) are decoded inside literals only; the
//! compiler translates them anywhere in the file, which a literal that is
//! closed by `\u0022` would show (such a literal is refused here).

use std::ops::Range;

use ide_language_api::embedded::quoted::{self, Escaped, Holes, Rules};
use ide_language_api::embedded::{
    Decoded, LiteralCodec, PlaceholderSpelling, SegmentKind, SourceMapBuilder,
};

#[derive(Debug, Default)]
pub struct JavaLiterals;

const TEXT_BLOCK: &str = "\"\"\"";

fn escape(s: &str) -> Result<(Escaped, usize), String> {
    let simple = |c| Ok((Escaped::Char(c), 2));
    match s.as_bytes().get(1).copied() {
        Some(b'n') => simple('\n'),
        Some(b't') => simple('\t'),
        Some(b'r') => simple('\r'),
        Some(b'b') => simple('\u{8}'),
        Some(b'f') => simple('\u{c}'),
        Some(b's') => simple(' '),
        Some(b'"') => simple('"'),
        Some(b'\'') => simple('\''),
        Some(b'\\') => simple('\\'),
        Some(b'0'..=b'7') => {
            let max = if s.as_bytes()[1] <= b'3' { 3 } else { 2 };
            quoted::octal(s, max, 0o377)
        }
        Some(b'u') => {
            // `\uuuu0041` is one escape.
            let us = s[1..].bytes().take_while(|b| *b == b'u').count();
            let (c, len) = quoted::hex(s, 1 + us, 4, false)?;
            if c == Escaped::Char('"') || c == Escaped::Char('\\') {
                return Err("a Unicode escape for a quote or backslash".into());
            }
            Ok((c, len))
        }
        _ => Err("an unknown escape".into()),
    }
}

const ONE_LINE: Rules = Rules {
    escape: Some(escape),
    quote: Some('"'),
    doubled_quote: false,
    newlines: false,
    holes: Holes::None,
};

/// Text block lines: the quotes are checked by the caller (a single `"`
/// is text there).
const BLOCK_LINE: Rules = Rules {
    escape: Some(escape),
    quote: None,
    doubled_quote: false,
    newlines: false,
    holes: Holes::None,
};

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\x0c')
}

/// A text block's parts: where its lines start (after the opening line)
/// and end (before the closing quotes), and the incidental indentation.
struct Block {
    body: Range<usize>,
    indent: usize,
}

fn block(lit: &str) -> Result<Block, String> {
    let after = TEXT_BLOCK.len();
    let line_end = lit[after..]
        .find('\n')
        .map(|i| after + i)
        .ok_or("a text block needs a line break after its opening quotes")?;
    if !lit[after..line_end]
        .bytes()
        .all(|b| is_space(b) || b == b'\r')
    {
        return Err("text after a text block's opening quotes".into());
    }
    if lit.len() < line_end + 1 + TEXT_BLOCK.len() || !lit.ends_with(TEXT_BLOCK) {
        return Err("an unterminated text block".into());
    }
    let body = line_end + 1..lit.len() - TEXT_BLOCK.len();
    let text = &lit[body.clone()];
    // An unescaped `"""` inside would have closed it.
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if text[i..].starts_with(TEXT_BLOCK) {
            return Err("the text block closes early".into());
        }
        i += 1;
    }
    // Indentation: the least over lines with text, and the closing line.
    let lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len() - 1;
    let indent = lines
        .iter()
        .enumerate()
        .filter(|(n, l)| *n == last || !l.trim_end_matches('\r').bytes().all(is_space))
        .map(|(_, l)| l.bytes().take_while(|b| is_space(*b)).count())
        .min()
        .unwrap_or(0);
    Ok(Block { body, indent })
}

fn decode_block(
    lit: &str,
    start: usize,
    placeholder: PlaceholderSpelling<'_>,
) -> Result<Decoded, String> {
    let Block { body, indent } = block(lit)?;
    let mut map = SourceMapBuilder::new(start + TEXT_BLOCK.len());
    // The rest of the opening line: no text.
    map.push(SegmentKind::Hidden, body.start - TEXT_BLOCK.len(), 0);
    let mut text = String::new();
    let mut holes = Vec::new();
    let lines: Vec<&str> = lit[body].split('\n').collect();
    let last = lines.len() - 1;
    for (n, line) in lines.iter().enumerate() {
        let cr = usize::from(line.ends_with('\r'));
        let content = &line[..line.len() - cr];
        let blank = content.bytes().all(is_space);
        if n == last && blank {
            // The closing line's indentation.
            map.push(SegmentKind::Hidden, line.len(), 0);
            break;
        }
        let strip = if blank {
            content.len()
        } else {
            indent.min(content.len())
        };
        let trailing =
            content.len() - strip - content[strip..].trim_end_matches([' ', '\t', '\x0c']).len();
        let mut kept = &content[strip..content.len() - trailing];
        // A `\` at the line end (unescaped) joins the next line.
        let backslashes = kept.bytes().rev().take_while(|b| *b == b'\\').count();
        let joined = n != last && backslashes % 2 == 1;
        if joined {
            kept = &kept[..kept.len() - 1];
        }
        map.push(SegmentKind::Hidden, strip, 0);
        quoted::decode_body(
            kept,
            &BLOCK_LINE,
            &mut map,
            &mut text,
            &mut holes,
            placeholder,
        )?;
        if joined {
            map.push(SegmentKind::Hidden, 1 + trailing + cr + 1, 0);
            continue;
        }
        map.push(SegmentKind::Hidden, trailing, 0);
        if n != last {
            if cr == 1 {
                map.push(SegmentKind::Escape, 2, 1);
            } else {
                map.push(SegmentKind::Verbatim, 1, 1);
            }
            text.push('\n');
        }
    }
    Ok(Decoded {
        text,
        map: map.finish(),
        holes,
    })
}

/// How `text` is written in a text block indented by `prefix`: quotes
/// runs and backslashes escaped, each new line indented, and trailing
/// spaces kept with `\s`.
fn encode_block(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
            out.push_str(prefix);
        }
        let mut quotes = 0;
        let trimmed = line.trim_end_matches([' ', '\t']).len();
        for (i, c) in line.char_indices() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => {
                    quotes += 1;
                    // Every third quote of a run is escaped.
                    if quotes % 3 == 0 {
                        out.push('\\');
                    }
                    out.push('"');
                    continue;
                }
                ' ' if i >= trimmed && i + 1 == line.len() => out.push_str("\\s"),
                '\t' if i >= trimmed && i + 1 == line.len() => out.push_str("\\t"),
                '\r' => out.push_str("\\r"),
                c if c.is_control() && c != '\t' => {
                    out.push_str(&format!("\\{:o}", u32::from(c) & 0o377));
                }
                c => out.push(c),
            }
            quotes = 0;
        }
    }
    out
}

impl LiteralCodec for JavaLiterals {
    fn literal_kinds(&self) -> &'static [&'static str] {
        &["string_literal"]
    }

    fn decode(
        &self,
        host: &str,
        literal: Range<usize>,
        placeholder: PlaceholderSpelling<'_>,
    ) -> Result<Decoded, String> {
        let lit = host.get(literal.clone()).ok_or("not in the text")?;
        if lit.starts_with(TEXT_BLOCK) {
            return decode_block(lit, literal.start, placeholder);
        }
        if lit.len() < 2 || !lit.starts_with('"') || !lit.ends_with('"') {
            return Err("not a string literal".into());
        }
        let mut map = SourceMapBuilder::new(literal.start + 1);
        let mut text = String::new();
        let mut holes = Vec::new();
        quoted::decode_body(
            &lit[1..lit.len() - 1],
            &ONE_LINE,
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
        if lit.starts_with(TEXT_BLOCK) {
            let b = block(lit)?;
            let first = lit[b.body.clone()]
                .bytes()
                .take(b.indent)
                .collect::<Vec<_>>();
            let prefix = String::from_utf8(first).map_err(|_| "bad indentation")?;
            return Ok(encode_block(text, &prefix));
        }
        quoted::encode_body(text, &ONE_LINE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::embedded::{Affinity, Mapped, default_placeholder};

    fn decode(host: &str) -> Result<Decoded, String> {
        JavaLiterals.decode(host, 0..host.len(), &default_placeholder)
    }

    #[test]
    fn strings_decode_with_escapes() {
        let d = decode(r#""SELECT \"a\"\tFROM t\101\u0042\uu0043\s""#).unwrap();
        assert_eq!(d.text, "SELECT \"a\"\tFROM tABC ");
        assert_eq!(d.map.validate(), Ok(()));
        for bad in [r#""a\qb""#, "\"a\nb\"", r#""\u0022""#, r#""a"b""#, "\"open"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn text_blocks_lose_incidental_indentation() {
        let host = "\"\"\"\n        SELECT a,   \n          b\n\n        FROM t \\\n        WHERE x = \"y\"\\s\n        \"\"\"";
        let d = decode(host).unwrap();
        assert_eq!(d.text, "SELECT a,\n  b\n\nFROM t WHERE x = \"y\" \n");
        assert_eq!(d.map.validate(), Ok(()));
        // `b` maps back to its place in the host.
        let b = host.find("  b").unwrap() + 2;
        let vb = d.text.find('b').unwrap();
        assert_eq!(d.map.to_host(vb, Affinity::Start), Mapped::Exact(b));
        // The closing quotes on the last text line: no final newline.
        let d = decode("\"\"\"\n  a\n  b\"\"\"").unwrap();
        assert_eq!(d.text, "a\nb");
        for bad in ["\"\"\"a\"\"\"", "\"\"\"\n a \"\"\" b\n\"\"\"", "\"\"\"\n a"] {
            assert!(decode(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn encoding_round_trips() {
        let lit = "\"\"";
        let text = "say \"hi\"\n\\";
        let enc = JavaLiterals.encode(lit, 0..2, text).unwrap();
        assert_eq!(decode(&format!("\"{enc}\"")).unwrap().text, text);
        let block = "\"\"\"\n    x\n    \"\"\"";
        let text = "a \"\"\" b\\\nnext  ";
        let enc = JavaLiterals.encode(block, 0..block.len(), text).unwrap();
        let host = format!("\"\"\"\n    {enc}\n    \"\"\"");
        assert_eq!(decode(&host).unwrap().text, format!("{text}\n"), "{host}");
    }
}
