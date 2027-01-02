//! Jest and Vitest: one file for each test file, a list of
//! ``exports[`name 1`] = `value`;``.

use std::ops::Range;

use crate::Tool;

/// One value of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The full name, the number at its end included.
    pub name: String,
    /// The value as the tests compare it.
    pub value: String,
    /// Where the value is written, between its two backticks.
    pub at: Range<usize>,
}

/// Which of the two wrote the file.
pub fn tool(text: &str) -> Tool {
    if text.starts_with("// Vitest") {
        Tool::Vitest
    } else {
        Tool::Jest
    }
}

/// A text between backticks that starts at `at`: what it says, and where it
/// ends. `None` when it has more than the tools write. With `open` it may
/// end with the text, without a backtick.
pub(crate) fn quoted(text: &str, at: usize, open: bool) -> Option<(String, usize)> {
    let mut said = String::new();
    let mut chars = text[at..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '`' => return Some((said, at + i)),
            '\\' => match chars.next()?.1 {
                c @ ('`' | '\\' | '$') => said.push(c),
                _ => return None,
            },
            '$' if text[at + i..].starts_with("${") => return None,
            // JavaScript reads every line end as one.
            '\r' if text[at + i..].starts_with("\r\n") => {}
            c => said.push(c),
        }
    }
    open.then_some((said, text.len()))
}

/// The entries of a file, and how many could not be read.
pub fn read(text: &str) -> (Vec<Entry>, usize) {
    const OPEN: &str = "exports[`";
    let (mut entries, mut unread, mut at) = (Vec::new(), 0, 0);
    while let Some(found) = text[at..].find(OPEN) {
        let start = at + found;
        at = start + OPEN.len();
        // Within a value the same words can stand at the start of a line,
        // but never outside one that was read.
        if start > 0 && !text[..start].ends_with('\n') {
            continue;
        }
        let entry = (|| {
            let (name, end) = quoted(text, at, false)?;
            let rest = text[end..].strip_prefix("`] = `")?;
            let from = text.len() - rest.len();
            let (value, to) = quoted(text, from, false)?;
            Some(Entry {
                name,
                value,
                at: from..to,
            })
        })();
        match entry {
            Some(entry) => {
                at = entry.at.end;
                entries.push(entry);
            }
            None => unread += 1,
        }
    }
    (entries, unread)
}

fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (i, c) in value.char_indices() {
        if matches!(c, '`' | '\\') || (c == '$' && value[i..].starts_with("${")) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The file with new values in place of those entries. Everything else
/// stays as it is, to the byte.
pub fn with_values(text: &str, mut new: Vec<(Range<usize>, &str)>) -> String {
    new.sort_by_key(|(at, _)| at.start);
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    for (at, value) in new {
        out.push_str(&text[from..at.start]);
        out.push_str(&crate::ends_like(&escaped(value), text));
        from = at.end;
    }
    out.push_str(&text[from..]);
    out
}
