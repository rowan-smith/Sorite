//! The comparison (diff) tab (NF-019): a port of the WebView's
//! `diffModel.ts`, shaped for the editor view. The core computes every
//! diff ([`ide_core::vcs`] comparisons); this aligns the two sides into
//! rows (side by side, or one column with removed lines above added
//! ones), describes the sides, and turns what the person selected into
//! the lines a provider action applies (Git: stage these lines). Nothing
//! here computes a diff.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use ide_core::vcs::diff::{ComparisonState, ComparisonView, DiffSide, SideView, VcsFileOffer};
use ide_editor_view::{LineDeco, LineMarks, Rgba, Source};
use ide_vcs::diff::{Content, Hunk, LineDiff, Selection};
use ide_vcs::model::Side;

/// Rows of an aligned comparison, at most; past that the rest is not
/// shown (the core's own limit on compared sizes comes first).
pub const MAX_ROWS: usize = 400_000;
/// Width of the line-number column, in characters.
const NUMBER_WIDTH: usize = 6;

/// How a comparison is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    SideBySide,
    Unified,
}

/// One row: the left (old) line and the right (new) line it is shown
/// beside, zero-based, and the hunk it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub hunk: Option<usize>,
}

/// Side by side: equal lines beside each other; inside a hunk the old
/// and new lines pair up in order and the shorter side is padded.
pub fn side_by_side(diff: &LineDiff) -> (Vec<Row>, bool) {
    let mut rows = Vec::new();
    let (mut old, mut new) = (0, 0);
    let push = |row: Row, rows: &mut Vec<Row>| -> bool {
        if rows.len() >= MAX_ROWS {
            return false;
        }
        rows.push(row);
        true
    };
    for (i, h) in diff.hunks.iter().enumerate() {
        while old < h.old_start && new < h.new_start {
            if !push(same(old, new), &mut rows) {
                return (rows, true);
            }
            old += 1;
            new += 1;
        }
        for k in 0..h.old_len.max(h.new_len) {
            let row = Row {
                left: (k < h.old_len).then_some(h.old_start + k),
                right: (k < h.new_len).then_some(h.new_start + k),
                hunk: Some(i),
            };
            if !push(row, &mut rows) {
                return (rows, true);
            }
        }
        old = h.old_start + h.old_len;
        new = h.new_start + h.new_len;
    }
    while old < diff.old_lines && new < diff.new_lines {
        if !push(same(old, new), &mut rows) {
            return (rows, true);
        }
        old += 1;
        new += 1;
    }
    (rows, false)
}

/// One column: equal lines once, and in a hunk its old lines (removed)
/// above its new lines (added).
pub fn unified(diff: &LineDiff) -> (Vec<Row>, bool) {
    let mut rows = Vec::new();
    let (mut old, mut new) = (0, 0);
    let full = |rows: &Vec<Row>| rows.len() >= MAX_ROWS;
    for (i, h) in diff.hunks.iter().enumerate() {
        while old < h.old_start && new < h.new_start {
            if full(&rows) {
                return (rows, true);
            }
            rows.push(same(old, new));
            old += 1;
            new += 1;
        }
        for l in h.old_start..h.old_start + h.old_len {
            if full(&rows) {
                return (rows, true);
            }
            rows.push(Row {
                left: Some(l),
                right: None,
                hunk: Some(i),
            });
        }
        for l in h.new_start..h.new_start + h.new_len {
            if full(&rows) {
                return (rows, true);
            }
            rows.push(Row {
                left: None,
                right: Some(l),
                hunk: Some(i),
            });
        }
        old = h.old_start + h.old_len;
        new = h.new_start + h.new_len;
    }
    while old < diff.old_lines && new < diff.new_lines {
        if full(&rows) {
            return (rows, true);
        }
        rows.push(same(old, new));
        old += 1;
        new += 1;
    }
    (rows, false)
}

fn same(old: usize, new: usize) -> Row {
    Row {
        left: Some(old),
        right: Some(new),
        hunk: None,
    }
}

/// Zero-based inclusive lines chosen on one side; a cursor is a span of
/// its line with `cursor` set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSpan {
    pub from: usize,
    pub to: usize,
    pub cursor: bool,
}

/// Whether a cursor on `line` is on a hunk side starting at `start` with
/// `len` lines (an empty side: the line above it).
fn on_hunk(line: usize, start: usize, len: usize) -> bool {
    if len == 0 {
        line == start.saturating_sub(1)
    } else {
        line >= start && line < start + len
    }
}

/// The lines an action applies (`selectionFor`): every changed line
/// inside a selection, on either side; a selection that is only a cursor
/// picks its whole hunk. `None` when nothing changed is chosen.
pub fn selection_for(hunks: &[Hunk], left: &[LineSpan], right: &[LineSpan]) -> Option<Selection> {
    let mut s = Selection::default();
    for h in hunks {
        for (spans, start, len, old) in [
            (left, h.old_start, h.old_len, true),
            (right, h.new_start, h.new_len, false),
        ] {
            for span in spans {
                if span.cursor {
                    if on_hunk(span.from, start, len) {
                        s.old_lines.extend(h.old_start..h.old_start + h.old_len);
                        s.new_lines.extend(h.new_start..h.new_start + h.new_len);
                    }
                } else if len > 0 {
                    let from = span.from.max(start);
                    let to = span.to.min(start + len - 1);
                    if from <= to {
                        if old {
                            s.old_lines.extend(from..=to);
                        } else {
                            s.new_lines.extend(from..=to);
                        }
                    }
                }
            }
        }
    }
    (!s.old_lines.is_empty() || !s.new_lines.is_empty()).then_some(s)
}

/// The spans of each side that rows `range` (inclusive start, exclusive
/// end) of a layout cover; one row and no extent is a cursor.
pub fn spans_of_rows(
    rows: &[Row],
    range: Range<usize>,
    cursor: bool,
) -> (Vec<LineSpan>, Vec<LineSpan>) {
    let lines = |pick: fn(&Row) -> Option<usize>| -> Vec<LineSpan> {
        let chosen: Vec<usize> = rows
            .get(range.clone())
            .unwrap_or_default()
            .iter()
            .filter_map(pick)
            .collect();
        match (chosen.first(), chosen.last()) {
            (Some(&from), Some(&to)) => vec![LineSpan { from, to, cursor }],
            _ => Vec::new(),
        }
    };
    (lines(|r| r.left), lines(|r| r.right))
}

/// What a side holds, for people (`sideSummary`), when it is not text.
pub fn side_summary(side: &SideView) -> Option<String> {
    let label = short_ids(&side.label);
    match side.content {
        Content::Binary { size } => Some(format!("{label}: binary, {}", format_size(size))),
        Content::TooLarge { size } => Some(format!(
            "{label}: too large to compare ({})",
            format_size(size)
        )),
        Content::Missing => Some(format!("{label}: no such file")),
        Content::Text(_) => None,
    }
}

pub fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if b < KIB * KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{:.1} MiB", b / KIB / KIB)
    }
}

/// A side's label with full revision ids (40 or 64 hexadecimal digits,
/// whatever the provider) cut to their first seven.
pub fn short_ids(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if matches!(word.len(), 40 | 64) && word.bytes().all(|b| b.is_ascii_hexdigit()) {
            out.push_str(&word[..7]);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Notes shown above a comparison (`comparisonNotes`).
pub fn notes(c: &ComparisonView) -> Vec<String> {
    let mut notes = Vec::new();
    let shows_buffer = matches!(c.left.side, ide_core::vcs::diff::DiffSide::Buffer)
        || matches!(c.right.side, ide_core::vcs::diff::DiffSide::Buffer);
    if c.unsaved && !shows_buffer {
        notes.push(
            "The editor has unsaved changes to this file; they are not part of this comparison."
                .into(),
        );
    }
    if let Some(d) = &c.diff {
        if !d.exact {
            notes.push(
                "Too many changes for an exact comparison: the changed part is shown as one change."
                    .into(),
            );
        }
        if d.line_endings_differ {
            notes.push(
                "Line endings differ; lines that differ only in their line ending are not marked."
                    .into(),
            );
        }
        if d.hunks.is_empty() {
            notes.push("No changes.".into());
        }
    }
    notes.extend(side_summary(&c.left));
    notes.extend(side_summary(&c.right));
    notes
}

/// The lines of a text side (no terminators).
pub fn lines_of(side: &SideView) -> Vec<&str> {
    match &side.content {
        Content::Text(t) => {
            let mut lines: Vec<&str> = t
                .split('\n')
                .map(|l| l.strip_suffix('\r').unwrap_or(l))
                .collect();
            if t.ends_with('\n') {
                lines.pop();
            }
            lines
        }
        _ => Vec::new(),
    }
}

/// How a shown row looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Same,
    Removed,
    Added,
    /// Padding beside the other side's lines.
    Empty,
}

/// Colours of a comparison, from the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colours {
    pub removed: Rgba,
    pub added: Rgba,
    pub empty: Rgba,
    pub number: Rgba,
}

/// Which column a [`DiffSource`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Left,
    Right,
    /// Both sides in one column ([`unified`] rows).
    Both,
}

/// One column of a comparison for the editor view: each row is a line,
/// a line number first (muted), padding rows empty. Read-only.
#[derive(Debug)]
pub struct DiffSource {
    lines: Vec<String>,
    looks: Vec<Look>,
    /// Bytes of the number before each line's text.
    prefix: usize,
    colours: Colours,
    revision: u64,
}

impl DiffSource {
    pub fn new(
        c: &ComparisonView,
        rows: &[Row],
        column: Column,
        colours: Colours,
        revision: u64,
    ) -> Self {
        let left = lines_of(&c.left);
        let right = lines_of(&c.right);
        let prefix = NUMBER_WIDTH + 3;
        let mut lines = Vec::with_capacity(rows.len());
        let mut looks = Vec::with_capacity(rows.len());
        for r in rows {
            let (line, text, look) = match column {
                Column::Left => match r.left {
                    Some(l) => (Some(l), left.get(l), look_of(r, true)),
                    None => (None, None, Look::Empty),
                },
                Column::Right => match r.right {
                    Some(l) => (Some(l), right.get(l), look_of(r, false)),
                    None => (None, None, Look::Empty),
                },
                Column::Both => match (r.left, r.right) {
                    (Some(l), None) => (Some(l), left.get(l), Look::Removed),
                    (None, Some(l)) | (Some(_), Some(l)) => {
                        (Some(l), right.get(l), look_of(r, false))
                    }
                    (None, None) => (None, None, Look::Empty),
                },
            };
            let sign = match look {
                Look::Removed => '-',
                Look::Added => '+',
                Look::Same | Look::Empty => ' ',
            };
            let number = line.map_or_else(String::new, |l| (l + 1).to_string());
            lines.push(format!(
                "{number:>NUMBER_WIDTH$} {sign} {}",
                text.copied().unwrap_or("")
            ));
            looks.push(look);
        }
        Self {
            lines,
            looks,
            prefix,
            colours,
            revision,
        }
    }

    pub fn line(&self, i: usize) -> &str {
        self.lines.get(i).map_or("", String::as_str)
    }

    pub fn look(&self, i: usize) -> Look {
        self.looks.get(i).copied().unwrap_or(Look::Same)
    }
}

fn look_of(r: &Row, left: bool) -> Look {
    match (r.hunk, left) {
        (None, _) => Look::Same,
        (Some(_), true) => Look::Removed,
        (Some(_), false) => Look::Added,
    }
}

impl Source for DiffSource {
    fn revision(&self) -> u64 {
        self.revision
    }
    fn len_lines(&self) -> usize {
        self.lines.len().max(1)
    }
    fn line_len(&self, line: usize) -> usize {
        self.line(line).len()
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }
    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(s) = self.line(line).get(range) {
            out.push_str(s);
        }
    }
    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        let end = self.prefix.min(self.line_len(line));
        if range.start < end {
            out.spans.push((0..end, self.colours.number));
        }
    }
    fn marks(&self, line: usize, out: &mut LineMarks) {
        out.background = match self.look(line) {
            Look::Same => None,
            Look::Removed => Some(self.colours.removed),
            Look::Added => Some(self.colours.added),
            Look::Empty => Some(self.colours.empty),
        };
    }
}

/// The lines an action applies, from what is chosen in the shown rows:
/// a cursor (`true`) on a changed row picks its whole hunk; a range picks
/// the changed lines of its rows, on both sides. `None` when nothing
/// changed is chosen. Works for both layouts, padding rows included.
pub fn selection_of_rows(
    hunks: &[Hunk],
    rows: &[Row],
    chosen: &[(Range<usize>, bool)],
) -> Option<Selection> {
    let mut s = Selection::default();
    for (range, cursor) in chosen {
        if *cursor {
            if let Some(h) = rows
                .get(range.start)
                .and_then(|r| r.hunk)
                .and_then(|i| hunks.get(i))
            {
                s.old_lines.extend(h.old_start..h.old_start + h.old_len);
                s.new_lines.extend(h.new_start..h.new_start + h.new_len);
            }
            continue;
        }
        for r in rows.get(range.clone()).unwrap_or_default() {
            if r.hunk.is_none() {
                continue;
            }
            if let Some(l) = r.left {
                s.old_lines.insert(l);
            }
            if let Some(l) = r.right {
                s.new_lines.insert(l);
            }
        }
    }
    (!s.old_lines.is_empty() || !s.new_lines.is_empty()).then_some(s)
}

/// The line of one side shown beside `line` of the other (`from_new`:
/// `line` is on the right, new side). Inside a change, the first line of
/// the other side's part of it (or the line after, when it has none).
pub fn map_line(hunks: &[Hunk], line: usize, from_new: bool) -> usize {
    // Lines before the first hunk that starts after `line` keep the
    // offset of the hunks before them.
    let mut delta: isize = 0;
    for h in hunks {
        let (start, len, other, other_len) = if from_new {
            (h.new_start, h.new_len, h.old_start, h.old_len)
        } else {
            (h.old_start, h.old_len, h.new_start, h.new_len)
        };
        if line < start {
            break;
        }
        if line < start + len {
            let into = line - start;
            return other + into.min(other_len.saturating_sub(1));
        }
        delta = (other + other_len) as isize - (start + len) as isize;
    }
    (line as isize + delta).max(0) as usize
}

/// The first row of each hunk, in order.
pub fn change_starts(rows: &[Row]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut last = None;
    for (i, r) in rows.iter().enumerate() {
        if r.hunk.is_some() && r.hunk != last {
            starts.push(i);
        }
        last = r.hunk;
    }
    starts
}

/// The row of the next (or previous) change from row `from`, wrapping
/// round; `None` when there is no change.
pub fn next_change(rows: &[Row], from: usize, forward: bool) -> Option<usize> {
    let starts = change_starts(rows);
    if forward {
        starts
            .iter()
            .copied()
            .find(|&s| s > from)
            .or(starts.first().copied())
    } else {
        starts
            .iter()
            .rev()
            .copied()
            .find(|&s| s < from)
            .or(starts.last().copied())
    }
}

/// A comparison a provider offers for a file, as the core is asked for
/// it: the provider's working tree is the file on disk (what its actions
/// apply to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub left: DiffSide,
    pub right: DiffSide,
}

fn side_of(side: &Side) -> DiffSide {
    match side {
        Side::Working => DiffSide::Disk,
        Side::Revision(r) => DiffSide::Revision(r.clone()),
    }
}

/// The comparisons of `offer`, in the provider's order.
pub fn choices(offer: &VcsFileOffer) -> Vec<Choice> {
    offer
        .comparisons
        .iter()
        .map(|c| Choice {
            id: c.id.clone(),
            label: c.label.clone(),
            left: side_of(&c.left),
            right: side_of(&c.right),
        })
        .collect()
}

/// What a comparison tab keeps: the file, the comparisons it can switch
/// between, the layout and the last refusal to show. One per open tab
/// (the core keeps at most its own bounded number of comparisons).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub path: PathBuf,
    pub choices: Vec<Choice>,
    pub chosen: usize,
    /// Opened without a chosen comparison: when it shows no change, the
    /// next one that may is opened instead.
    pub auto: bool,
    pub layout: Layout,
    pub notice: Option<String>,
    /// The working side is shown in an editor and can be changed (then
    /// the comparison reads the editor's text, not the file on disk).
    pub editing: bool,
    /// Opened by the core for a caller (a revision's change, a revision
    /// against the current file): its one choice only names it, and it is
    /// never asked for again with other sides.
    pub fixed: bool,
    /// Lines differing only in whitespace count as equal (P4-023); the
    /// comparison then offers no actions.
    pub ignore_whitespace: bool,
}

impl Page {
    pub fn new(path: PathBuf, choices: Vec<Choice>, chosen: usize, auto: bool) -> Self {
        Self {
            path,
            choices,
            chosen,
            auto,
            layout: Layout::default(),
            notice: None,
            editing: false,
            fixed: false,
            ignore_whitespace: false,
        }
    }

    /// A page for a comparison the core already opened, named `label`.
    pub fn fixed(path: PathBuf, label: String) -> Self {
        let mut page = Self::new(
            path,
            vec![Choice {
                id: String::new(),
                label,
                left: DiffSide::Disk,
                right: DiffSide::Disk,
            }],
            0,
            false,
        );
        page.fixed = true;
        page
    }

    /// Whether the right side is the working copy, which an editor can
    /// change.
    pub fn can_edit(&self) -> bool {
        !self.fixed && self.choice().is_some_and(|c| c.right == DiffSide::Disk)
    }

    /// The sides to ask the core for now: while editing, the editor's
    /// text in place of the file on disk.
    pub fn sides(&self) -> Option<(DiffSide, DiffSide)> {
        if self.fixed {
            return None;
        }
        let c = self.choice()?;
        let right = if self.editing && c.right == DiffSide::Disk {
            DiffSide::Buffer
        } else {
            c.right.clone()
        };
        Some((c.left.clone(), right))
    }

    pub fn choice(&self) -> Option<&Choice> {
        self.choices.get(self.chosen)
    }

    /// The tab's name: the file's name and what is compared.
    pub fn title(&self) -> String {
        let name = self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        match self.choice() {
            Some(c) => format!("{name} ({})", short_label(&c.label)),
            None => name,
        }
    }

    /// When an automatically chosen comparison came back with nothing
    /// to show, the next comparison to open in its place.
    pub fn next_when_empty(&self, state: &ComparisonState) -> Option<usize> {
        let ComparisonState::Ready(view) = state else {
            return None;
        };
        let empty = view.diff.as_ref().is_some_and(|d| d.hunks.is_empty())
            && view.left.token == view.right.token;
        (self.auto && empty && self.chosen + 1 < self.choices.len()).then_some(self.chosen + 1)
    }
}

/// A provider's comparison label without its detail in brackets
/// ("Unstaged changes (index ↔ working tree)" is "Unstaged changes").
pub fn short_label(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label).trim()
}

/// The pages of the open comparison tabs, by the core's comparison id.
#[derive(Debug, Default)]
pub struct Pages {
    pages: HashMap<u64, Page>,
}

impl Pages {
    pub fn insert(&mut self, id: u64, page: Page) {
        self.pages.insert(id, page);
    }
    pub fn get(&self, id: u64) -> Option<&Page> {
        self.pages.get(&id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.pages.get_mut(&id)
    }
    pub fn forget(&mut self, id: u64) -> Option<Page> {
        self.pages.remove(&id)
    }
    pub fn len(&self) -> usize {
        self.pages.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(old_start: usize, old_len: usize, new_start: usize, new_len: usize) -> Hunk {
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
        }
    }

    fn diff(hunks: Vec<Hunk>, old_lines: usize, new_lines: usize) -> LineDiff {
        LineDiff {
            hunks,
            exact: true,
            line_endings_differ: false,
            old_lines,
            new_lines,
        }
    }

    #[test]
    fn sides_are_aligned_and_padded() {
        // a b c d  ->  a B B2 c (b replaced by two lines, d removed)
        let d = diff(vec![h(1, 1, 1, 2), h(3, 1, 4, 0)], 4, 4);
        let (rows, cut) = side_by_side(&d);
        assert!(!cut);
        let pairs: Vec<(Option<usize>, Option<usize>)> =
            rows.iter().map(|r| (r.left, r.right)).collect();
        assert_eq!(
            pairs,
            [
                (Some(0), Some(0)),
                (Some(1), Some(1)),
                (None, Some(2)),
                (Some(2), Some(3)),
                (Some(3), None),
            ]
        );
        assert_eq!(rows[2].hunk, Some(0));
        assert_eq!(rows[4].hunk, Some(1));
        let (rows, _) = unified(&d);
        let pairs: Vec<(Option<usize>, Option<usize>)> =
            rows.iter().map(|r| (r.left, r.right)).collect();
        assert_eq!(
            pairs,
            [
                (Some(0), Some(0)),
                (Some(1), None),
                (None, Some(1)),
                (None, Some(2)),
                (Some(2), Some(3)),
                (Some(3), None),
            ]
        );
    }

    #[test]
    fn a_cursor_takes_its_hunk_and_a_selection_its_changed_lines() {
        let hunks = [h(2, 2, 2, 3), h(10, 0, 11, 1), h(20, 1, 21, 0)];
        let cursor = |line| LineSpan {
            from: line,
            to: line,
            cursor: true,
        };
        let span = |from, to| LineSpan {
            from,
            to,
            cursor: false,
        };
        let s = selection_for(&hunks, &[], &[cursor(3)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [2, 3]);
        assert_eq!(s.new_lines.into_iter().collect::<Vec<_>>(), [2, 3, 4]);
        let s = selection_for(&hunks, &[span(0, 2)], &[span(4, 12)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [2]);
        assert_eq!(s.new_lines.into_iter().collect::<Vec<_>>(), [4, 11]);
        // A deletion is chosen from the line above it on the right.
        let s = selection_for(&hunks, &[], &[cursor(20)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [20]);
        assert!(s.new_lines.is_empty());
        assert_eq!(selection_for(&hunks, &[cursor(0)], &[cursor(0)]), None);
    }

    #[test]
    fn rows_become_spans_of_each_side() {
        let d = diff(vec![h(1, 1, 1, 2)], 3, 4);
        let (rows, _) = side_by_side(&d);
        let (left, right) = spans_of_rows(&rows, 1..3, false);
        assert_eq!(
            left,
            [LineSpan {
                from: 1,
                to: 1,
                cursor: false
            }]
        );
        assert_eq!(
            right,
            [LineSpan {
                from: 1,
                to: 2,
                cursor: false
            }]
        );
        let (left, right) = spans_of_rows(&rows, 2..3, true);
        assert!(left.is_empty(), "padding has no left line");
        let s = selection_for(&d.hunks, &left, &right).unwrap();
        assert_eq!(s.old_lines.len() + s.new_lines.len(), 3, "the whole hunk");
    }

    #[test]
    fn sizes_and_sides_are_described() {
        assert_eq!(format_size(2048), "2.0 KiB");
        assert_eq!(format_size(12), "12 bytes");
        let side = |content| SideView {
            side: ide_core::vcs::diff::DiffSide::Disk,
            label: "On disk".into(),
            content,
            token: String::new(),
        };
        assert_eq!(
            side_summary(&side(Content::Binary { size: 2048 })).as_deref(),
            Some("On disk: binary, 2.0 KiB")
        );
        assert_eq!(
            side_summary(&side(Content::Missing)).as_deref(),
            Some("On disk: no such file")
        );
        assert_eq!(side_summary(&side(Content::Text("x".into()))), None);
        assert_eq!(
            lines_of(&side(Content::Text("a\r\nb\n".into()))),
            ["a", "b"]
        );
        assert_eq!(lines_of(&side(Content::Text("a\nb".into()))), ["a", "b"]);
    }

    #[test]
    fn rows_choose_lines_for_both_layouts() {
        let d = diff(vec![h(1, 1, 1, 2), h(3, 1, 4, 0)], 4, 4);
        let (rows, _) = side_by_side(&d);
        // A cursor on the padding row beside an added line takes hunk 0.
        let s = selection_of_rows(&d.hunks, &rows, &[(2..3, true)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [1]);
        assert_eq!(s.new_lines.into_iter().collect::<Vec<_>>(), [1, 2]);
        // A cursor on an unchanged row takes nothing.
        assert!(selection_of_rows(&d.hunks, &rows, &[(0..1, true)]).is_none());
        // A range takes only its changed lines.
        let (rows, _) = unified(&d);
        let s = selection_of_rows(&d.hunks, &rows, &[(0..3, false)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [1]);
        assert_eq!(s.new_lines.into_iter().collect::<Vec<_>>(), [1]);
        // The deleted last line, by cursor, in the unified layout.
        let s = selection_of_rows(&d.hunks, &rows, &[(5..6, true)]).unwrap();
        assert_eq!(s.old_lines.into_iter().collect::<Vec<_>>(), [3]);
        assert!(s.new_lines.is_empty());
    }

    #[test]
    fn changes_are_found_forwards_and_backwards_and_wrap() {
        let d = diff(vec![h(1, 1, 1, 2), h(3, 1, 4, 0)], 4, 4);
        let (rows, _) = side_by_side(&d);
        assert_eq!(change_starts(&rows), [1, 4]);
        assert_eq!(next_change(&rows, 0, true), Some(1));
        assert_eq!(next_change(&rows, 1, true), Some(4));
        assert_eq!(next_change(&rows, 4, true), Some(1));
        assert_eq!(next_change(&rows, 4, false), Some(1));
        assert_eq!(next_change(&rows, 0, false), Some(4));
        let (none, _) = side_by_side(&diff(vec![], 2, 2));
        assert_eq!(next_change(&none, 0, true), None);
    }

    #[test]
    fn an_automatic_comparison_moves_on_when_it_shows_nothing() {
        let choice = |id: &str, label: &str| Choice {
            id: id.into(),
            label: label.into(),
            left: DiffSide::Revision(":index".into()),
            right: DiffSide::Disk,
        };
        let mut page = Page::new(
            PathBuf::from("/w/src/a.rs"),
            vec![
                choice("p.one", "Unstaged changes (index ↔ working tree)"),
                choice("p.two", "Staged changes"),
            ],
            0,
            true,
        );
        assert_eq!(page.title(), "a.rs (Unstaged changes)");
        let side = |token: &str| SideView {
            side: DiffSide::Disk,
            label: "x".into(),
            content: Content::Text("a\n".into()),
            token: token.into(),
        };
        let view = |tokens: (&str, &str), hunks: Vec<Hunk>| {
            ComparisonState::Ready(Box::new(ComparisonView {
                id: 1,
                path: page.path.clone(),
                old_path: None,
                provider: "p".into(),
                repo_root: PathBuf::from("/w"),
                left: side(tokens.0),
                right: side(tokens.1),
                diff: Some(diff(hunks, 1, 1)),
                actions: vec![],
                unsaved: false,
                ignore_whitespace: false,
            }))
        };
        assert_eq!(page.next_when_empty(&view(("t", "t"), vec![])), Some(1));
        assert_eq!(
            page.next_when_empty(&view(("t", "t"), vec![h(0, 1, 0, 1)])),
            None
        );
        assert_eq!(page.next_when_empty(&ComparisonState::Loading), None);
        page.auto = false;
        assert_eq!(page.next_when_empty(&view(("t", "t"), vec![])), None);
        page.auto = true;
        page.chosen = 1;
        assert_eq!(page.next_when_empty(&view(("t", "t"), vec![])), None);
    }

    #[test]
    fn lines_map_across_the_sides() {
        // a b c d  ->  a B B2 c (b replaced by two lines, d removed)
        let hunks = [h(1, 1, 1, 2), h(3, 1, 4, 0)];
        let new_to_old: Vec<usize> = (0..4).map(|l| map_line(&hunks, l, true)).collect();
        assert_eq!(new_to_old, [0, 1, 1, 2]);
        let old_to_new: Vec<usize> = (0..4).map(|l| map_line(&hunks, l, false)).collect();
        assert_eq!(old_to_new, [0, 1, 3, 4]);
        // Past the end keeps the last offset.
        assert_eq!(map_line(&hunks, 10, false), 10);
        assert_eq!(map_line(&[], 5, true), 5);
    }

    #[test]
    fn editing_reads_the_editor_in_place_of_the_disk() {
        let mut page = Page::new(
            PathBuf::from("/w/a.rs"),
            vec![
                Choice {
                    id: "p.work".into(),
                    label: "Working".into(),
                    left: DiffSide::Revision(":index".into()),
                    right: DiffSide::Disk,
                },
                Choice {
                    id: "p.staged".into(),
                    label: "Staged".into(),
                    left: DiffSide::Revision("HEAD".into()),
                    right: DiffSide::Revision(":index".into()),
                },
            ],
            0,
            false,
        );
        assert!(page.can_edit());
        assert_eq!(page.sides().unwrap().1, DiffSide::Disk);
        page.editing = true;
        assert_eq!(page.sides().unwrap().1, DiffSide::Buffer);
        page.chosen = 1;
        assert!(!page.can_edit());
        assert_eq!(page.sides().unwrap().1, DiffSide::Revision(":index".into()));
    }

    #[test]
    fn a_fixed_page_is_never_asked_for_again() {
        let page = Page::fixed(PathBuf::from("/w/a.rs"), "c1 change".into());
        assert_eq!(page.title(), "a.rs (c1 change)");
        assert!(page.sides().is_none());
        assert!(!page.can_edit());
    }

    #[test]
    fn full_revision_ids_in_labels_are_shortened() {
        let sha = "d84e3b15da3cd2b810aeb834d4b6509bdbb32287";
        assert_eq!(short_ids(sha), "d84e3b1");
        assert_eq!(short_ids(&format!("{sha}: src/a.rs")), "d84e3b1: src/a.rs");
        assert_eq!(short_ids("Working tree"), "Working tree");
        assert_eq!(short_ids("deadbeef"), "deadbeef");
    }
}
