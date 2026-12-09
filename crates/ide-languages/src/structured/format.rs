//! Formatting JSON and JSON with comments: re-indents tokens, keeps every
//! comment and string as written, one member or element per line, and
//! `{}` / `[]` for empty containers. Texts with syntax errors are never
//! formatted (the caller checks the analysis first).

/// Format `text` with `unit` as one indentation level.
pub fn format_json(text: &str, unit: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut level = 0usize;
    let mut i = 0usize;
    let newline = |out: &mut String, level: usize| {
        let trimmed = out.trim_end_matches([' ', '\t']).len();
        out.truncate(trimmed);
        out.push('\n');
        for _ in 0..level {
            out.push_str(unit);
        }
    };
    let at_line_start =
        |out: &str| out.trim_end_matches([' ', '\t']).ends_with('\n') || out.is_empty();
    // The next significant byte from `from` (skipping whitespace only).
    let next_significant = |from: usize| {
        bytes[from..]
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map(|p| from + p)
    };
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(bytes.len());
                out.push_str(&text[start..i]);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(text.len(), |e| i + e);
                if !at_line_start(&out) {
                    out.push(' ');
                }
                out.push_str(text[i..end].trim_end());
                newline(&mut out, level);
                i = end;
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..]
                    .find("*/")
                    .map_or(text.len(), |e| i + 2 + e + 2);
                if !at_line_start(&out) {
                    out.push(' ');
                }
                out.push_str(&text[i..end]);
                // A comment on its own line stays on its own line.
                if text[end..]
                    .trim_start_matches([' ', '\t'])
                    .starts_with(['\n', '\r'])
                {
                    newline(&mut out, level);
                } else {
                    out.push(' ');
                }
                i = end;
                continue;
            }
            b'{' | b'[' => {
                let close = if b == b'{' { b'}' } else { b']' };
                match next_significant(i + 1) {
                    Some(n) if bytes[n] == close => {
                        out.push(b as char);
                        out.push(close as char);
                        i = n + 1;
                        continue;
                    }
                    _ => {
                        out.push(b as char);
                        level += 1;
                        newline(&mut out, level);
                    }
                }
            }
            b'}' | b']' => {
                level = level.saturating_sub(1);
                let trimmed = out.trim_end().len();
                out.truncate(trimmed);
                newline(&mut out, level);
                out.push(b as char);
            }
            b',' => {
                out.push(',');
                newline(&mut out, level);
            }
            b':' => out.push_str(": "),
            b if b.is_ascii_whitespace() => {}
            _ => {
                let start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(
                        bytes[i],
                        b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"' | b'/'
                    )
                {
                    i += 1;
                }
                if start == i {
                    i += 1; // a stray byte: keep it
                }
                out.push_str(&text[start..i]);
                continue;
            }
        }
        i += 1;
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_keeps_comments_strings_and_empty_containers() {
        let text = "{\"a\":1,\"b\":[1,2,{}],// note\n\"c\":{\"d\":\"x,{y}\" /* keep */},\"e\":[],}";
        assert_eq!(
            format_json(text, "  "),
            "{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2,\n    {}\n  ],\n  // note\n  \"c\": {\n    \"d\": \"x,{y}\" /* keep */\n  },\n  \"e\": [],\n}\n"
        );
        // Already formatted text is unchanged.
        let once = format_json("{\"k\": [true, null]}", "\t");
        assert_eq!(format_json(&once, "\t"), once);
        assert_eq!(once, "{\n\t\"k\": [\n\t\ttrue,\n\t\tnull\n\t]\n}\n");
    }
}
