//! `.properties` of Java: a key and a text in each line.

use std::ops::Range;

use crate::{Edit, Entry, New, Texts, line_end};

/// A line with the ones that go on in the next: its bytes without the end.
fn whole_line(text: &str, from: usize) -> (Range<usize>, usize) {
    let mut at = from;
    loop {
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        let next = (end + 1).min(text.len());
        let line = text[from..end].trim_end_matches('\r');
        let slashes = line.len() - line.trim_end_matches('\\').len();
        if slashes.is_multiple_of(2) || next >= text.len() {
            return (from..from + line.len(), next);
        }
        at = next;
    }
}

pub(crate) fn read(text: &str) -> Texts {
    let mut out = Texts::default();
    let (mut from, mut note, mut note_from) = (0, Vec::new(), None);
    while from < text.len() {
        let begun = from;
        let end = text[from..].find('\n').map_or(text.len(), |n| from + n);
        let first = text[from..end].trim();
        if first.is_empty() {
            note.clear();
            note_from = None;
            from = end + 1;
            continue;
        }
        if first.starts_with(['#', '!']) {
            note.push(first.trim_start_matches(['#', '!']).trim());
            note_from.get_or_insert(begun);
            from = end + 1;
            continue;
        }
        let (at, next) = whole_line(text, from);
        from = next.max(at.end + 1);
        let line = &text[at.clone()];
        let blank = [' ', '\t', '\u{c}'];
        let start = at.start + line.len() - line.trim_start_matches(blank).len();
        let mut key_end = at.end;
        let mut slash = false;
        for (n, c) in text[start..at.end].char_indices() {
            if !slash && (c == '=' || c == ':' || blank.contains(&c)) {
                key_end = start + n;
                break;
            }
            slash = c == '\\' && !slash;
        }
        let rest = &text[key_end..at.end];
        let after = rest.trim_start_matches(blank);
        let after = after.strip_prefix(['=', ':']).unwrap_or(after);
        let value = after.trim_start_matches(blank);
        let text_at = at.end - value.len()..at.end;
        let said = note.join("\n");
        out.entries.push(Entry {
            key: unescaped(&text[start..key_end]),
            form: None,
            text: unescaped(value),
            note: Some(said).filter(|n| !n.trim().is_empty()),
            plural: None,
            unsure: false,
            fixed: false,
            rich: false,
            syntax: None,
            key_at: start..key_end,
            text_at,
            at: note_from.take().unwrap_or(at.start)..at.end,
        });
        note.clear();
    }
    out
}

fn unescaped(written: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(written.len());
    let mut push = |c: char| units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    let mut codes = Vec::new();
    let mut chars = written.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            push(c);
            continue;
        }
        match chars.next() {
            Some('n') => push('\n'),
            Some('t') => push('\t'),
            Some('r') => push('\r'),
            Some('f') => push('\u{c}'),
            // The text goes on in the next line.
            Some('\r' | '\n') => {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
            }
            Some('u') => {
                codes.clear();
                while codes.len() < 4 {
                    match chars.next_if(char::is_ascii_hexdigit) {
                        Some(c) => codes.push(c),
                        None => break,
                    }
                }
                let said: String = codes.iter().collect();
                match u32::from_str_radix(&said, 16) {
                    // Half of a pair becomes one letter with the other.
                    Ok(code) if codes.len() == 4 => {
                        push_unit(&mut push, code);
                    }
                    _ => {}
                }
            }
            Some(c) => push(c),
            None => {}
        }
    }
    decode(&units)
}

/// Halves of pairs are kept in a place of their own until both are there.
const HALVES: u32 = 0xF_0000;

fn push_unit(push: &mut impl FnMut(char), code: u32) {
    match char::from_u32(code) {
        Some(c) => push(c),
        None => push(char::from_u32(HALVES + (code - 0xD800)).unwrap_or('\u{FFFD}')),
    }
}

fn decode(units: &[u16]) -> String {
    let text = String::from_utf16_lossy(units);
    if !text
        .chars()
        .any(|c| (HALVES..HALVES + 0x800).contains(&u32::from(c)))
    {
        return text;
    }
    let mut out: Vec<u16> = Vec::new();
    for c in text.chars() {
        let code = u32::from(c);
        match (HALVES..HALVES + 0x800).contains(&code) {
            true => out.push(u16::try_from(code - HALVES + 0xD800).unwrap_or(0xFFFD)),
            false => out.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
    String::from_utf16_lossy(&out)
}

/// A file that writes other letters as `\u00e4` goes on doing so.
fn writes_codes(file: &str) -> bool {
    file.is_ascii() && file.contains("\\u")
}

pub(crate) fn text(value: &str, file: &str) -> String {
    let codes = writes_codes(file);
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' ' if out.is_empty() => out.push_str("\\ "),
            c if codes && !c.is_ascii() => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out += &format!("\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn key(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '=' | ':' | ' ' | '\\' => out.extend(['\\', c]),
            '#' | '!' if out.is_empty() => out.extend(['\\', c]),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn add(file: &str, all: &Texts, new: &New, after: Option<&Entry>) -> Edit {
    let end = line_end(file);
    let like = after.or(all.entries.last());
    // ` = ` or `=`, as the others are written.
    let between = like.map_or("=", |e| &file[e.key_at.end..e.text_at.start]);
    let between = if between.trim().is_empty() && !between.contains(' ') {
        "="
    } else {
        between
    };
    let value = new.texts.first().map_or("", |(_, t)| t);
    let note: String = (new.note.iter().flat_map(|n| n.lines()))
        .map(|l| format!("# {l}{end}"))
        .collect();
    let line = format!("{note}{}{between}{}", key(&new.key), text(value, file));
    match after {
        Some(after) => Edit {
            at: after.at.end..after.at.end,
            with: format!("{end}{line}"),
        },
        None => Edit {
            at: file.len()..file.len(),
            with: match file.is_empty() || file.ends_with('\n') {
                true => format!("{line}{end}"),
                false => format!("{end}{line}{end}"),
            },
        },
    }
}
