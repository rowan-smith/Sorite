//! What a tab that shows a file as bytes shows (P4E-058): which rows are in
//! view, where the cursor is, what is selected, and how places and bytes are
//! written and read.

use ide_core::hex_view::tools::compare::Comparison;
use ide_core::hex_view::tools::find::Pattern;
use ide_core::hex_view::tools::numbers::{self, Reading};
use ide_core::hex_view::{Bytes, Doing};

use super::diff::format_size;

/// Most bytes that are copied at once.
pub const MAX_COPY: u64 = 1024 * 1024;

/// What is typed into the find field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Hex,
    Text,
    Utf16,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Hex, Self::Text, Self::Utf16];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "Hex",
            Self::Text => "Text (UTF-8)",
            Self::Utf16 => "Text (UTF-16)",
        }
    }
}

/// Where the cursor is asked to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    /// The beginning of the row.
    Home,
    End,
    /// The beginning of the file.
    First,
    Last,
}

/// What is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copy {
    Hex,
    Text,
    /// `{ 0x7F, 0x45 }`, as in C.
    Array,
    Offset,
}

/// What a tab shows of a file.
#[derive(Debug, Clone)]
pub struct HexPage {
    /// The first row in view.
    pub top: u64,
    pub cursor: u64,
    /// The other end of the selection.
    anchor: Option<u64>,
    /// Bytes in a row.
    pub columns: u64,
    /// Rows in view.
    pub rows: u64,
    pub kind: Kind,
    pub find: String,
    pub go_to: String,
    /// Numbers are read with their largest part first.
    pub big: bool,
    /// What could not be done, for the line under the fields.
    pub problem: Option<String>,
    /// A copy that waits for its bytes.
    pub copying: Option<(Copy, u64, u64)>,
    /// What was found last was shown.
    pub shown_found: Option<u64>,
}

impl Default for HexPage {
    fn default() -> Self {
        Self {
            top: 0,
            cursor: 0,
            anchor: None,
            columns: 16,
            rows: 1,
            kind: Kind::Hex,
            find: String::new(),
            go_to: String::new(),
            big: false,
            problem: None,
            copying: None,
            shown_found: None,
        }
    }
}

impl HexPage {
    /// How many rows the file has.
    pub fn all_rows(&self, size: u64) -> u64 {
        size.div_ceil(self.columns)
    }

    /// Say how much is in view. The byte at the top stays there.
    pub fn fit(&mut self, columns: u64, rows: u64, size: u64) {
        let (columns, rows) = (columns.max(1), rows.max(1));
        if columns != self.columns {
            self.top = self.top * self.columns / columns;
            self.columns = columns;
        }
        self.rows = rows;
        self.cursor = self.cursor.min(size.saturating_sub(1));
        self.scroll_to(self.top, size);
    }

    /// Show `row` at the top, as far as the file goes.
    pub fn scroll_to(&mut self, row: u64, size: u64) {
        let last = self.all_rows(size).saturating_sub(self.rows);
        self.top = row.min(last);
    }

    /// The bytes in view.
    pub fn in_view(&self) -> (u64, u64) {
        let from = self.top * self.columns;
        (from, from + self.rows * self.columns)
    }

    /// The bytes that are selected: the one at the cursor, at least.
    pub fn selected(&self) -> (u64, u64) {
        let other = self.anchor.unwrap_or(self.cursor);
        (self.cursor.min(other), self.cursor.max(other) + 1)
    }

    /// Whether more than the cursor's byte was chosen.
    pub fn has_selection(&self) -> bool {
        self.anchor.is_some_and(|a| a != self.cursor)
    }

    /// Put the cursor at `at`, with everything from where it was selected
    /// when `extend`, and bring it into view.
    pub fn put(&mut self, at: u64, extend: bool, size: u64) {
        let at = at.min(size.saturating_sub(1));
        self.anchor = extend.then(|| self.anchor.unwrap_or(self.cursor));
        self.cursor = at;
        let row = at / self.columns;
        if row < self.top {
            self.scroll_to(row, size);
        } else if row >= self.top + self.rows {
            self.scroll_to(row + 1 - self.rows, size);
        }
    }

    /// Select `len` bytes at `at`, with some rows before them.
    pub fn select(&mut self, at: u64, len: u64, size: u64) {
        let seen = self.in_view();
        self.cursor = at.min(size.saturating_sub(1));
        let end = at.saturating_add(len).min(size).saturating_sub(1);
        self.anchor = (end > at).then_some(end);
        if at < seen.0 || end >= seen.1 {
            let row = self.cursor / self.columns;
            self.scroll_to(row.saturating_sub(self.rows / 4), size);
        }
    }

    pub fn select_all(&mut self, size: u64) {
        (self.cursor, self.anchor) = (0, Some(size.saturating_sub(1)));
    }

    pub fn go(&mut self, to: Move, extend: bool, size: u64) {
        let (at, columns) = (self.cursor, self.columns);
        let last = size.saturating_sub(1);
        let page = self.rows.saturating_sub(1).max(1) * columns;
        let down = |by: u64| match at.checked_add(by) {
            Some(to) if to <= last => to,
            _ => at,
        };
        let to = match to {
            Move::Left => at.saturating_sub(1),
            Move::Right => (at + 1).min(last),
            Move::Up => at.checked_sub(columns).unwrap_or(at),
            Move::Down => down(columns),
            Move::PageUp => at.checked_sub(page).unwrap_or(at % columns),
            Move::PageDown if down(page) == at => last,
            Move::PageDown => down(page),
            Move::Home => at - at % columns,
            Move::End => (at - at % columns + columns - 1).min(last),
            Move::First => 0,
            Move::Last => last,
        };
        self.put(to, extend, size);
    }

    /// What to look for.
    ///
    /// # Errors
    ///
    /// What is wrong with what was typed.
    pub fn pattern(&self) -> Result<Pattern, String> {
        match self.kind {
            Kind::Hex => Pattern::hex(&self.find),
            Kind::Text => Pattern::text(&self.find, false),
            Kind::Utf16 => Pattern::text(&self.find, true),
        }
    }

    /// Where a search begins: after what is selected, or before it.
    pub fn search_from(&self, back: bool, size: u64) -> u64 {
        let (from, _) = self.selected();
        match back {
            true => from,
            // A file that was not searched yet is searched from its cursor.
            false if self.shown_found == Some(from) => (from + 1).min(size),
            false => from,
        }
    }

    /// Ask for a copy of what is selected.
    pub fn copy(&mut self, what: Copy) {
        let (from, to) = self.selected();
        match to - from > MAX_COPY && what != Copy::Offset {
            true => {
                let most = format_size(MAX_COPY);
                self.problem = Some(format!("At most {most} are copied at once."));
            }
            false => self.copying = Some((what, from, to)),
        }
    }

    /// The text of the copy that waits, once its bytes are there.
    pub fn copied(&mut self, file: &Bytes) -> Option<String> {
        let (what, from, to) = self.copying?;
        let to = to.min(file.size());
        if what == Copy::Offset {
            self.copying = None;
            return Some(format!("0x{from:X}"));
        }
        let bytes = file.some(from, to.saturating_sub(from) as usize);
        if (bytes.len() as u64) < to.saturating_sub(from) {
            return None;
        }
        self.copying = None;
        Some(written(&bytes, what))
    }
}

/// Bytes as a text.
fn written(bytes: &[u8], what: Copy) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    match what {
        Copy::Text => return String::from_utf8_lossy(bytes).replace('\0', "\u{FFFD}"),
        Copy::Array => {
            out.push_str("{ ");
            for (n, b) in bytes.iter().enumerate() {
                let _ = write!(out, "{}0x{b:02X}", if n > 0 { ", " } else { "" });
            }
            out.push_str(" }");
        }
        Copy::Hex | Copy::Offset => {
            for (n, b) in bytes.iter().enumerate() {
                let _ = write!(out, "{}{b:02X}", if n > 0 { " " } else { "" });
            }
        }
    }
    out
}

/// How many digits an offset of the file has: at least eight.
pub fn digits(size: u64) -> usize {
    let last = size.saturating_sub(1);
    let n = (16 - (last.leading_zeros() / 4) as usize).max(8);
    n + n % 2
}

/// The character that stands for a byte beside the hexadecimal digits.
pub fn shown(b: u8) -> char {
    match b {
        0x20..=0x7E => b as char,
        _ => '·',
    }
}

/// Read an offset: `0x1F`, `31`, `1F` with a letter in it, and `+` or `-`
/// for a distance from `cursor`.
///
/// # Errors
///
/// What is wrong with it.
pub fn offset(text: &str, cursor: u64, size: u64) -> Result<u64, String> {
    let text = text.trim().replace(['_', ' '], "");
    let (sign, number) = match text.chars().next() {
        Some(c @ ('+' | '-')) => (Some(c), &text[1..]),
        _ => (None, text.as_str()),
    };
    let hex = (number.strip_prefix("0x")).or_else(|| number.strip_prefix("0X"));
    let digits = number.chars().any(|c| c.is_ascii_alphabetic());
    let n = match hex {
        Some(hex) => u64::from_str_radix(hex, 16),
        None if digits => u64::from_str_radix(number, 16),
        None => number.parse(),
    };
    let n = n.map_err(|_| "Type an offset such as 0x1F, 31 or +16.".to_owned())?;
    let to = match sign {
        Some('+') => cursor.checked_add(n),
        Some(_) => cursor.checked_sub(n),
        None => Some(n),
    };
    to.filter(|to| *to < size).ok_or_else(|| {
        let last = size.saturating_sub(1);
        format!("The file ends at 0x{last:X} ({last}).")
    })
}

/// A whole row in words, for a screen reader.
pub fn said(file: &Bytes, from: u64, columns: u64) -> String {
    let bytes = file.some(from, columns as usize);
    if bytes.is_empty() {
        return format!("0x{from:X}: not read yet");
    }
    let text: String = bytes.iter().map(|b| shown(*b)).collect();
    format!("0x{from:X}: {}, {text}", written(&bytes, Copy::Hex))
}

/// Where the cursor is and what is selected.
pub fn place(page: &HexPage, file: &Bytes) -> String {
    if file.size() == 0 {
        return "The file is empty.".into();
    }
    let (from, to) = page.selected();
    let at = format!("Offset 0x{from:X} ({from})");
    match (page.has_selection(), file.byte(from)) {
        (true, _) => format!("{at}, {} bytes selected", to - from),
        (false, Some(b)) => format!("{at}, byte 0x{b:02X} ({b})"),
        (false, None) => at,
    }
}

/// The bytes at the cursor as numbers.
pub fn readings(page: &HexPage, file: &Bytes) -> Vec<Reading> {
    let (from, _) = page.selected();
    numbers::read(&file.some(from, numbers::WIDTH), page.big)
}

/// What is done with the whole file, and how far it is.
pub fn doing(file: &Bytes) -> Option<String> {
    let (what, reached) = file.doing()?;
    let what = match what {
        Doing::Finding => "Looking",
        Doing::Comparing => "Comparing",
    };
    let of = reached.min(file.size()) as f64 / file.size().max(1) as f64;
    Some(format!("{what}… {:.0} %", of * 100.0))
}

/// What came of the last search, when it is nothing that can be seen.
pub fn found(file: &Bytes) -> Option<String> {
    let found = file.found()?;
    match found.at {
        None => Some("Not in this file.".into()),
        Some(_) if found.wrapped => Some("Found at the other end of the file.".into()),
        Some(_) => None,
    }
}

/// What a comparison says in a sentence.
pub fn compared(c: &Comparison, other: &Bytes) -> String {
    let name = other.name();
    let n = c.changes.len();
    match n {
        0 => format!("Every byte is the same as in {name}."),
        _ => format!(
            "{} {} from {name}{}.",
            if c.rough { "At least " } else { "" }.to_owned() + &n.to_string(),
            if n == 1 { "difference" } else { "differences" },
            match c.rough {
                true => ", the last of them not narrowed down",
                false => "",
            }
        ),
    }
}

/// What the difference with number `n` is, in both files.
pub fn change(c: &Comparison, n: usize) -> Option<String> {
    let change = c.changes.get(n)?;
    let (old, new) = (
        change.old.end - change.old.start,
        change.new.end - change.new.start,
    );
    let count = |n: u64| format!("{n} {}", if n == 1 { "byte" } else { "bytes" });
    let what = match (old, new) {
        (_, 0) => format!("{} only here", count(old)),
        (0, _) => format!("{} only in the other file", count(new)),
        (a, b) if a == b => format!("{} changed", count(a)),
        (a, b) => format!("{} here, {} there", count(a), count(b)),
    };
    Some(format!("{} of {}: {what}", n + 1, c.changes.len()))
}

/// The difference after the byte at `at`, or before it, and round.
pub fn next_change(c: &Comparison, at: u64, back: bool) -> Option<usize> {
    let last = c.changes.len().checked_sub(1)?;
    Some(match back {
        false => {
            let n = c.changes.partition_point(|c| c.old.start <= at);
            if n > last { 0 } else { n }
        }
        true => {
            let n = c.changes.partition_point(|c| c.old.start < at);
            n.checked_sub(1).unwrap_or(last)
        }
    })
}
