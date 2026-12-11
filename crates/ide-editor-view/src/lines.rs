//! Whole-line operations: move, copy and delete the lines of every
//! selection, as CodeMirror's `moveLineUp`, `copyLineDown` and
//! `deleteLine` do in the WebView editor.
//!
//! An operation is computed from the text the view reads through
//! [`Source`] and handed to the host as one [`Intent::Replace`]: ascending,
//! non-overlapping changes plus the selections after them. The host applies
//! it as one transaction and one undo step. Line terminators are moved, not
//! rewritten, so a CRLF file stays CRLF.

use crate::{Change, Intent, Pos, Sel, Source};

/// A whole-line operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineOp {
    /// Swap the selected lines with the line above (`true`) or below.
    Move(bool),
    /// Copy the selected lines (`true`: Copy Line Up). As in CodeMirror,
    /// the selections end on the upper copy for Up and on the lower copy
    /// for Down.
    Copy(bool),
    /// Delete the selected lines.
    Delete,
}

/// The lines `from..=to` touched by one or more selections.
#[derive(Debug, Clone)]
struct Block {
    from: usize,
    to: usize,
    /// Indexes of the selections inside, in the caller's order.
    sels: Vec<usize>,
}

/// Group selections into line blocks. A selection that ends at the start
/// of a line does not include that line (unless it is empty). Blocks that
/// overlap or touch are merged, so no two changes overlap.
fn blocks(sels: &[Sel]) -> Vec<Block> {
    let mut order: Vec<usize> = (0..sels.len()).collect();
    order.sort_by_key(|&i| sels[i].start());
    let mut out: Vec<Block> = Vec::new();
    for i in order {
        let s = sels[i];
        let from = s.start().line;
        let mut to = s.end().line;
        if !s.is_empty() && s.end().byte == 0 && to > from {
            to -= 1;
        }
        match out.last_mut() {
            Some(last) if from <= last.to + 1 => {
                last.to = last.to.max(to);
                last.sels.push(i);
            }
            _ => out.push(Block {
                from,
                to,
                sels: vec![i],
            }),
        }
    }
    out
}

fn read_line(src: &dyn Source, line: usize, out: &mut String) {
    src.read(line, 0..src.line_len(line), out);
}

/// The text of lines `from..=to` with the terminators between them (not
/// the last line's own).
fn read_lines(src: &dyn Source, from: usize, to: usize) -> String {
    let mut out = String::new();
    for line in from..=to {
        read_line(src, line, &mut out);
        if line < to {
            out.push_str(src.line_break(line));
        }
    }
    out
}

/// A terminator to add where the text has none to move (after the last
/// line): the one of the line before, else a line feed.
fn new_break(src: &dyn Source, line: usize) -> &'static str {
    let last = src.len_lines().saturating_sub(1);
    if line < last {
        return src.line_break(line);
    }
    match line.checked_sub(1) {
        Some(before) => src.line_break(before),
        None => "\n",
    }
}

fn shifted(s: Sel, lines: isize) -> Sel {
    let at = |p: Pos| Pos::new((p.line as isize + lines) as usize, p.byte);
    Sel {
        anchor: at(s.anchor),
        head: at(s.head),
        upstream: s.upstream,
    }
}

/// Compute `op` over `sels` (primary first). `None` when nothing changes
/// (moving the first line up, an empty document).
pub fn line_op(src: &dyn Source, sels: &[Sel], op: LineOp) -> Option<Intent> {
    if sels.is_empty() || src.len_lines() == 0 {
        return None;
    }
    let last = src.len_lines() - 1;
    let mut changes = Vec::new();
    let mut after = sels.to_vec();
    // Lines added (or removed) by the blocks before the current one.
    let mut delta: isize = 0;
    for b in blocks(sels) {
        let n = (b.to - b.from + 1) as isize;
        match op {
            LineOp::Move(true) => {
                if b.from == 0 {
                    continue;
                }
                let above = b.from - 1;
                let mut text = read_lines(src, b.from, b.to);
                text.push_str(src.line_break(above));
                read_line(src, above, &mut text);
                // Terminators keep their order from the top of the file.
                changes.push(Change {
                    start: Pos::new(above, 0),
                    end: Pos::new(b.to, src.line_len(b.to)),
                    text,
                });
                for &i in &b.sels {
                    after[i] = shifted(sels[i], delta - 1);
                }
            }
            LineOp::Move(false) => {
                if b.to >= last {
                    for &i in &b.sels {
                        after[i] = shifted(sels[i], delta);
                    }
                    continue;
                }
                let below = b.to + 1;
                let mut text = String::new();
                read_line(src, below, &mut text);
                text.push_str(src.line_break(b.to));
                text.push_str(&read_lines(src, b.from, b.to));
                changes.push(Change {
                    start: Pos::new(b.from, 0),
                    end: Pos::new(below, src.line_len(below)),
                    text,
                });
                for &i in &b.sels {
                    after[i] = shifted(sels[i], delta + 1);
                }
            }
            LineOp::Copy(up) => {
                let at = Pos::new(b.to, src.line_len(b.to));
                let mut text = new_break(src, b.to).to_owned();
                text.push_str(&read_lines(src, b.from, b.to));
                changes.push(Change {
                    start: at,
                    end: at,
                    text,
                });
                for &i in &b.sels {
                    after[i] = shifted(sels[i], delta + if up { 0 } else { n });
                }
                delta += n;
            }
            LineOp::Delete => {
                let (start, end, caret_line) = if b.to < last {
                    (Pos::new(b.from, 0), Pos::new(b.to + 1, 0), b.to + 1)
                } else if b.from > 0 {
                    (
                        Pos::new(b.from - 1, src.line_len(b.from - 1)),
                        Pos::new(b.to, src.line_len(b.to)),
                        b.from - 1,
                    )
                } else {
                    (Pos::new(0, 0), Pos::new(b.to, src.line_len(b.to)), b.from)
                };
                changes.push(Change {
                    start,
                    end,
                    text: String::new(),
                });
                // As CodeMirror, each caret moves down a line and keeps its
                // column; below the last line that is the end of the line
                // that is now last.
                let new_line = (b.from.min(caret_line) as isize + delta) as usize;
                for &i in &b.sels {
                    let byte = if caret_line > b.to {
                        src.floor_boundary(caret_line, sels[i].head.byte)
                    } else if caret_line < b.from {
                        src.line_len(caret_line)
                    } else {
                        0
                    };
                    after[i] = Sel::caret(Pos::new(new_line, byte));
                }
                delta -= n;
            }
        }
    }
    if changes.is_empty() {
        return None;
    }
    // Deleting lines can put several carets on one spot: keep one.
    let mut seen = Vec::new();
    let mut selections = Vec::with_capacity(after.len());
    for s in after {
        if !seen.contains(&(s.anchor, s.head)) {
            seen.push((s.anchor, s.head));
            selections.push(s);
        }
    }
    Some(Intent::Replace {
        changes,
        selections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Lines;

    fn run(text: &str, sels: &[Sel], op: LineOp) -> (String, Vec<Sel>) {
        let mut src = Lines::new(text);
        match line_op(&src, sels, op) {
            Some(Intent::Replace {
                changes,
                selections,
            }) => {
                src.apply(&changes);
                (src.text(), selections)
            }
            None => (src.text(), sels.to_vec()),
            Some(other) => panic!("unexpected {other:?}"),
        }
    }

    fn caret(line: usize, byte: usize) -> Sel {
        Sel::caret(Pos::new(line, byte))
    }

    #[test]
    fn lines_move_up_and_down_with_their_carets() {
        let (t, s) = run("a\nb\nc", &[caret(1, 1)], LineOp::Move(true));
        assert_eq!(t, "b\na\nc");
        assert_eq!(s, vec![caret(0, 1)]);
        let (t, s) = run("a\nb\nc", &[caret(1, 0)], LineOp::Move(false));
        assert_eq!(t, "a\nc\nb");
        assert_eq!(s, vec![caret(2, 0)]);
        // At the edges nothing moves.
        let (t, _) = run("a\nb", &[caret(0, 0)], LineOp::Move(true));
        assert_eq!(t, "a\nb");
        let (t, _) = run("a\nb", &[caret(1, 0)], LineOp::Move(false));
        assert_eq!(t, "a\nb");
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line() {
        let sel = Sel::new(Pos::new(0, 0), Pos::new(2, 0));
        let (t, s) = run("a\nb\nc\nd", &[sel], LineOp::Move(false));
        assert_eq!(t, "c\na\nb\nd");
        assert_eq!(s, vec![Sel::new(Pos::new(1, 0), Pos::new(3, 0))]);
    }

    #[test]
    fn several_carets_move_their_blocks_together() {
        // Carets on lines 1 and 2 touch: one block of two lines.
        let (t, s) = run(
            "a\nb\nc\nd",
            &[caret(1, 0), caret(2, 0)],
            LineOp::Move(true),
        );
        assert_eq!(t, "b\nc\na\nd");
        assert_eq!(s, vec![caret(0, 0), caret(1, 0)]);
        // Separate blocks move separately.
        let (t, s) = run(
            "a\nb\nc\nd\ne",
            &[caret(3, 0), caret(1, 0)],
            LineOp::Move(true),
        );
        assert_eq!(t, "b\na\nd\nc\ne");
        assert_eq!(s, vec![caret(2, 0), caret(0, 0)]);
    }

    #[test]
    fn copies_go_below_or_above() {
        let (t, s) = run("a\nb", &[caret(0, 1)], LineOp::Copy(false));
        assert_eq!(t, "a\na\nb");
        assert_eq!(s, vec![caret(1, 1)]);
        let (t, s) = run("a\nb", &[caret(1, 1)], LineOp::Copy(true));
        assert_eq!(t, "a\nb\nb");
        assert_eq!(s, vec![caret(1, 1)]);
        // Two blocks: the second shifts by the first copy too.
        let (t, s) = run("a\nb\nc", &[caret(0, 0), caret(2, 0)], LineOp::Copy(false));
        assert_eq!(t, "a\na\nb\nc\nc");
        assert_eq!(s, vec![caret(1, 0), caret(4, 0)]);
    }

    #[test]
    fn deleting_keeps_the_column_on_the_next_line() {
        let (t, s) = run("abc\nde\nfghi", &[caret(1, 1)], LineOp::Delete);
        assert_eq!(t, "abc\nfghi");
        assert_eq!(s, vec![caret(1, 1)]);
        // The last line: the caret goes to the end of the line above.
        let (t, s) = run("abc\nde", &[caret(1, 1)], LineOp::Delete);
        assert_eq!(t, "abc");
        assert_eq!(s, vec![caret(0, 3)]);
        // The only line.
        let (t, s) = run("abc", &[caret(0, 2)], LineOp::Delete);
        assert_eq!(t, "");
        assert_eq!(s, vec![caret(0, 0)]);
        // Two carets on one line: one block; each keeps its column.
        let (t, s) = run("a\nb\ncd", &[caret(1, 0), caret(1, 1)], LineOp::Delete);
        assert_eq!(t, "a\ncd");
        assert_eq!(s, vec![caret(1, 0), caret(1, 1)]);
        // Carets that land on one spot become one.
        let (t, s) = run("ab\nc", &[caret(1, 0), caret(1, 1)], LineOp::Delete);
        assert_eq!(t, "ab");
        assert_eq!(s, vec![caret(0, 2)]);
        // Two blocks.
        let (t, s) = run("a\nb\nc\nd", &[caret(0, 0), caret(2, 0)], LineOp::Delete);
        assert_eq!(t, "b\nd");
        assert_eq!(s, vec![caret(0, 0), caret(1, 0)]);
    }
}
