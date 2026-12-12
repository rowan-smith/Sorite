//! Change marks in the native editor's gutter (NF-013): lines added,
//! modified or deleted since the version control base (Git: the index),
//! from the hunks the core computes ([`Ide::vcs_document_changes`]), as
//! the WebView editor shows them (src/editor/changes.ts).
//!
//! The core diffs again after a quiet time; until it does, the marks
//! move with edits through the change feed, so a mark stays on its lines
//! while text above it changes. The inline preview with Revert and
//! moving between changes are version control views (NF-019).

use std::ops::Range;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::vcs::diff::DocumentChanges;

use crate::doc::{map_offsets, pos_to_char, utf16_to_char};

/// Marks kept for one document (a file changed everywhere is one long
/// hunk per stretch; the core's diff is bounded too).
pub const MAX_MARKS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    /// Lines removed below the mark's line (above it when `above`).
    Deleted,
}

/// One change, on 0-based lines of the current text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeMark {
    pub lines: Range<usize>,
    pub kind: ChangeKind,
    /// A deletion before the first line: the mark sits on top of line 0.
    pub above: bool,
}

/// The change marks of one document's editor.
#[derive(Debug, Default)]
pub struct Changes {
    /// The core's result the marks were built from.
    seen: Option<DocumentChanges>,
    /// Revision `offsets` are for.
    rev: u64,
    /// Each mark's start of its first line and end of its last line,
    /// UTF-16.
    offsets: Vec<(usize, usize)>,
    marks: Vec<ChangeMark>,
    /// The core may have new marks: ask on the next frame.
    stale: bool,
}

impl Changes {
    /// The core says this document's marks changed.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    pub fn marks(&self) -> &[ChangeMark] {
        &self.marks
    }

    /// The change on `line` with the base's lines it replaced and the
    /// base's name (`Index (staged)`), for the inline preview.
    pub fn preview(&self, line: usize) -> Option<ChangePreview> {
        let i = self.marks.partition_point(|m| m.lines.end <= line);
        let mark = self.marks.get(i).filter(|m| m.lines.start <= line)?;
        let seen = self.seen.as_ref()?;
        Some(ChangePreview {
            mark: mark.clone(),
            base: seen.base_lines.get(i).cloned().unwrap_or_default(),
            base_label: seen.base_label.clone(),
        })
    }

    /// The first line of the next change after `line` (or the previous
    /// one before it), wrapping at the ends (`gotoChange`).
    pub fn step(&self, line: usize, forward: bool) -> Option<usize> {
        step_mark(&self.marks, line, forward)
    }

    /// The mark on `line`, if any (marks are sorted by line).
    pub fn at(&self, line: usize) -> Option<&ChangeMark> {
        let i = self.marks.partition_point(|m| m.lines.end <= line);
        self.marks.get(i).filter(|m| m.lines.start <= line)
    }

    /// Bring the marks to the current text: take the core's result when
    /// it is for the current revision (asking registers interest, so the
    /// core keeps them up to date), otherwise carry the last ones through
    /// the edits made since.
    pub fn update(&mut self, ide: &mut Ide, id: DocumentId) {
        let Some(current) = ide.document(id).map(|d| d.revision().0) else {
            return;
        };
        if self.stale || self.seen.is_none() || self.rev != current {
            self.stale = false;
            let result = ide.vcs_document_changes(id);
            if let Some(result) = result
                && result.revision == current
                && self.seen.as_ref() != Some(&result)
            {
                self.build(ide, id, &result);
                self.seen = Some(result);
                return;
            }
        }
        if self.rev != current {
            if !map_offsets(ide, id, self.rev, &mut self.offsets) {
                self.offsets.clear();
                self.marks.clear();
            }
            self.rev = current;
            let Some(doc) = ide.document(id) else {
                return;
            };
            let t = &doc.text;
            let line_of = |o: usize| t.char_to_line(utf16_to_char(t, o));
            for (m, &(a, b)) in self.marks.iter_mut().zip(&self.offsets) {
                let first = line_of(a);
                let last = if m.kind == ChangeKind::Deleted {
                    first
                } else {
                    line_of(b).max(first)
                };
                m.lines = first..last + 1;
            }
        }
    }

    fn build(&mut self, ide: &Ide, id: DocumentId, result: &DocumentChanges) {
        self.marks.clear();
        self.offsets.clear();
        let Some(doc) = ide.document(id) else {
            return;
        };
        let t = &doc.text;
        self.rev = result.revision;
        let count = t.len_lines().max(1);
        let start_of = |line: usize| t.char_to_utf16_offset(t.line_to_char(line.min(count - 1)));
        let end_of = |line: usize| {
            let end = pos_to_char(
                t,
                ide_editor_view::Pos::new(line.min(count - 1), usize::MAX),
            );
            t.char_to_utf16_offset(end)
        };
        for h in result.hunks.iter().take(MAX_MARKS) {
            let kind = if h.old_len == 0 {
                ChangeKind::Added
            } else if h.new_len == 0 {
                ChangeKind::Deleted
            } else {
                ChangeKind::Modified
            };
            let (lines, offsets) = if kind == ChangeKind::Deleted {
                // The removed lines sat below line `new_start - 1`.
                let line = h.new_start.saturating_sub(1).min(count - 1);
                let at = end_of(line);
                (line..line + 1, (at, at))
            } else {
                let first = h.new_start.min(count - 1);
                let last = (h.new_start + h.new_len)
                    .saturating_sub(1)
                    .clamp(first, count - 1);
                (first..last + 1, (start_of(first), end_of(last)))
            };
            self.marks.push(ChangeMark {
                lines,
                kind,
                above: kind == ChangeKind::Deleted && h.new_start == 0,
            });
            self.offsets.push(offsets);
        }
    }
}

/// A change with what it replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangePreview {
    pub mark: ChangeMark,
    /// The base's lines the change replaced (none for added lines).
    pub base: Vec<String>,
    pub base_label: String,
}

impl ChangePreview {
    /// "Index (staged): 2 lines" / "Added lines: not in Index (staged)".
    pub fn title(&self) -> String {
        match self.mark.kind {
            ChangeKind::Added => format!("Added lines: not in {}", self.base_label),
            _ => {
                let n = self.base.len();
                format!(
                    "{}: {n} line{}",
                    self.base_label,
                    if n == 1 { "" } else { "s" }
                )
            }
        }
    }
}

/// The edit that puts the base's lines back in place of `mark` in `text`
/// (`revertSpec`): the char range to replace and its new text. Deleted
/// lines come back below the marked line (above the first line when the
/// mark says so); added lines go with one line break.
pub fn revert_edit(text: &str, mark: &ChangeMark, base: &[String]) -> (Range<usize>, String) {
    // Char offsets of each line's start and end (without its break).
    let mut starts = vec![0];
    let mut ends = Vec::new();
    let mut at = 0;
    for c in text.chars() {
        if c == '\n' {
            ends.push(at);
            starts.push(at + 1);
        }
        at += 1;
    }
    ends.push(at);
    let lines = starts.len();
    let base_text = base.join("\n");
    let first = mark.lines.start.min(lines - 1);
    match mark.kind {
        ChangeKind::Deleted if mark.above => (0..0, format!("{base_text}\n")),
        ChangeKind::Deleted => (ends[first]..ends[first], format!("\n{base_text}")),
        ChangeKind::Added => {
            let last = mark.lines.end.saturating_sub(1).clamp(first, lines - 1);
            if last + 1 < lines {
                (starts[first]..starts[last + 1], String::new())
            } else if first > 0 {
                (ends[first - 1]..ends[last], String::new())
            } else {
                (starts[first]..ends[last], String::new())
            }
        }
        ChangeKind::Modified => {
            let last = mark.lines.end.saturating_sub(1).clamp(first, lines - 1);
            (starts[first]..ends[last], base_text)
        }
    }
}

/// [`Changes::step`] over `marks` (sorted by line).
pub fn step_mark(marks: &[ChangeMark], line: usize, forward: bool) -> Option<usize> {
    let starts = marks.iter().map(|m| m.lines.start);
    if forward {
        starts
            .clone()
            .find(|&s| s > line)
            .or_else(|| marks.first().map(|m| m.lines.start))
    } else {
        // Before the change the caret is in.
        let current = marks.iter().position(|m| m.lines.contains(&line));
        marks
            .iter()
            .enumerate()
            .rev()
            .find(|(i, m)| m.lines.start < line && Some(*i) != current)
            .map(|(_, m)| m.lines.start)
            .or_else(|| marks.last().map(|m| m.lines.start))
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    /// `diff.test.ts`: each change is found, forwards and backwards, and
    /// the search wraps.
    #[test]
    fn finds_each_change_and_wraps() {
        let mark = |a: usize, b: usize| ChangeMark {
            lines: a..b,
            kind: ChangeKind::Modified,
            above: false,
        };
        let marks = [mark(2, 4), mark(7, 8), mark(12, 15)];
        assert_eq!(step_mark(&marks, 0, true), Some(2));
        assert_eq!(step_mark(&marks, 2, true), Some(7));
        assert_eq!(step_mark(&marks, 3, true), Some(7));
        assert_eq!(step_mark(&marks, 12, true), Some(2), "wraps");
        assert_eq!(step_mark(&marks, 9, false), Some(7));
        assert_eq!(step_mark(&marks, 13, false), Some(7), "not its own change");
        assert_eq!(step_mark(&marks, 1, false), Some(12), "wraps");
        assert_eq!(step_mark(&[], 3, true), None);
    }

    /// `diff.test.ts`: a change goes back to the base's lines.
    #[test]
    fn reverts_a_change_to_the_bases_lines() {
        let apply = |text: &str, kind, lines: Range<usize>, above, base: &[&str]| {
            let mark = ChangeMark { lines, kind, above };
            let base: Vec<String> = base.iter().map(|s| (*s).to_owned()).collect();
            let (range, insert) = revert_edit(text, &mark, &base);
            let chars: Vec<char> = text.chars().collect();
            let mut out: String = chars[..range.start].iter().collect();
            out.push_str(&insert);
            out.extend(&chars[range.end..]);
            out
        };
        let doc = "one\nTWO\nnew\nfour\n";
        // Base: one, two, four. Line 1 modified, line 2 added.
        assert_eq!(
            apply(doc, ChangeKind::Modified, 1..2, false, &["two"]),
            "one\ntwo\nnew\nfour\n"
        );
        assert_eq!(
            apply(doc, ChangeKind::Added, 2..3, false, &[]),
            "one\nTWO\nfour\n"
        );
        // Deleted lines come back below the marked line, or at the top.
        assert_eq!(
            apply(
                "one\nfour\n",
                ChangeKind::Deleted,
                0..1,
                false,
                &["two", "three"]
            ),
            "one\ntwo\nthree\nfour\n"
        );
        assert_eq!(
            apply("b\n", ChangeKind::Deleted, 0..1, true, &["a"]),
            "a\nb\n"
        );
        // An added last line without a newline after it.
        assert_eq!(apply("a\nb", ChangeKind::Added, 1..2, false, &[]), "a");
    }
}
