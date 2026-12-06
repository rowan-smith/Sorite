//! Caret movement. All movement is computed on the document text; the UI
//! supplies page sizes and keeps the preferred column across vertical moves.

use crate::{Document, Selection, TextPosition};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Movement {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    /// Toggles between the first non-whitespace character and column 0.
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
    PageUp(usize),
    PageDown(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Punctuation,
}

fn classify(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

impl Document {
    /// Move or extend `selection`. `preferred_column` keeps the column across
    /// consecutive vertical moves; horizontal moves reset it.
    pub fn move_selection(
        &self,
        selection: Selection,
        movement: Movement,
        extend: bool,
        preferred_column: &mut Option<usize>,
    ) -> Selection {
        let selection = selection.clamped(self.len_chars());
        // Collapsing a selection with Left/Right moves to its edge.
        if !extend && !selection.is_empty() {
            match movement {
                Movement::Left => return Selection::caret(selection.start()),
                Movement::Right => return Selection::caret(selection.end()),
                _ => {}
            }
        }
        let head = selection.head;
        let vertical = matches!(
            movement,
            Movement::Up | Movement::Down | Movement::PageUp(_) | Movement::PageDown(_)
        );
        if !vertical {
            *preferred_column = None;
        }
        let new_head = match movement {
            Movement::Left => self.prev_grapheme_boundary(head),
            Movement::Right => self.next_grapheme_boundary(head),
            Movement::Up => self.vertical(head, -1, preferred_column),
            Movement::Down => self.vertical(head, 1, preferred_column),
            Movement::PageUp(lines) => {
                self.vertical(head, -(lines.max(1) as isize), preferred_column)
            }
            Movement::PageDown(lines) => {
                self.vertical(head, lines.max(1) as isize, preferred_column)
            }
            Movement::WordLeft => self.word_left(head),
            Movement::WordRight => self.word_right(head),
            Movement::LineStart => self.smart_line_start(head),
            Movement::LineEnd => {
                let line = self.char_to_line(head);
                self.line_to_char(line) + self.line_len_chars(line)
            }
            Movement::DocumentStart => 0,
            Movement::DocumentEnd => self.len_chars(),
        };
        if extend {
            Selection::new(selection.anchor, new_head)
        } else {
            Selection::caret(new_head)
        }
    }

    fn vertical(&self, head: usize, delta: isize, preferred_column: &mut Option<usize>) -> usize {
        let position = self.char_to_position(head);
        let column = *preferred_column.get_or_insert(position.column);
        let target = position.line as isize + delta;
        if target < 0 {
            return 0;
        }
        let last_line = self.len_lines().saturating_sub(1);
        if target as usize > last_line {
            return self.len_chars();
        }
        // Never land inside a cluster such as `e` + combining accent.
        self.snap_to_grapheme(self.position_to_char(TextPosition::new(target as usize, column)))
    }

    fn smart_line_start(&self, head: usize) -> usize {
        let line = self.char_to_line(head);
        let start = self.line_to_char(line);
        let len = self.line_len_chars(line);
        let indent = (0..len)
            .take_while(|&i| {
                self.char_at(start + i)
                    .is_some_and(|c| c == ' ' || c == '\t')
            })
            .count();
        let first_non_ws = start + indent;
        if head == first_non_ws {
            start
        } else {
            first_non_ws
        }
    }

    fn word_left(&self, head: usize) -> usize {
        let mut pos = head;
        while pos > 0
            && self
                .char_at(pos - 1)
                .is_some_and(|c| classify(c) == CharClass::Whitespace)
        {
            pos -= 1;
        }
        if pos == 0 {
            return 0;
        }
        let class = classify(self.char_at(pos - 1).unwrap_or(' '));
        while pos > 0 && self.char_at(pos - 1).is_some_and(|c| classify(c) == class) {
            pos -= 1;
        }
        pos
    }

    fn word_right(&self, head: usize) -> usize {
        let len = self.len_chars();
        let mut pos = head;
        while pos < len
            && self
                .char_at(pos)
                .is_some_and(|c| classify(c) == CharClass::Whitespace)
        {
            pos += 1;
        }
        if pos >= len {
            return len;
        }
        let class = classify(self.char_at(pos).unwrap_or(' '));
        while pos < len && self.char_at(pos).is_some_and(|c| classify(c) == class) {
            pos += 1;
        }
        pos
    }

    /// The word (or run of same-class characters) touching `offset`, used for
    /// double-click selection and "go to definition" lookups.
    pub fn word_range_at(&self, offset: usize) -> std::ops::Range<usize> {
        let len = self.len_chars();
        let offset = offset.min(len);
        let class = match self.char_at(offset).or_else(|| {
            offset
                .checked_sub(1)
                .and_then(|previous| self.char_at(previous))
        }) {
            Some(ch) => classify(ch),
            None => return offset..offset,
        };
        if class == CharClass::Whitespace {
            return offset..offset;
        }
        let mut start = offset;
        while start > 0
            && self
                .char_at(start - 1)
                .is_some_and(|c| classify(c) == class)
        {
            start -= 1;
        }
        let mut end = offset;
        while end < len && self.char_at(end).is_some_and(|c| classify(c) == class) {
            end += 1;
        }
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(doc: &Document, at: usize, movement: Movement) -> usize {
        doc.move_selection(Selection::caret(at), movement, false, &mut None)
            .head
    }

    #[test]
    fn horizontal_and_word_movement() {
        let doc = Document::from_text("let foo_bar = 1;");
        assert_eq!(mv(&doc, 0, Movement::Left), 0);
        assert_eq!(mv(&doc, 0, Movement::WordRight), 3);
        assert_eq!(mv(&doc, 3, Movement::WordRight), 11);
        assert_eq!(mv(&doc, 11, Movement::WordLeft), 4);
        assert_eq!(mv(&doc, 16, Movement::Right), 16);
        assert_eq!(doc.word_range_at(6), 4..11);
    }

    #[test]
    fn vertical_movement_keeps_preferred_column() {
        let doc = Document::from_text("long line\nab\nanother line");
        let mut preferred = None;
        let s = doc.move_selection(Selection::caret(7), Movement::Down, false, &mut preferred);
        assert_eq!(doc.char_to_position(s.head), TextPosition::new(1, 2));
        let s = doc.move_selection(s, Movement::Down, false, &mut preferred);
        assert_eq!(doc.char_to_position(s.head), TextPosition::new(2, 7));
        let s = doc.move_selection(s, Movement::Down, false, &mut preferred);
        assert_eq!(s.head, doc.len_chars());
    }

    #[test]
    fn smart_home_toggles() {
        let doc = Document::from_text("    indented");
        assert_eq!(mv(&doc, 8, Movement::LineStart), 4);
        assert_eq!(mv(&doc, 4, Movement::LineStart), 0);
        assert_eq!(mv(&doc, 0, Movement::LineEnd), 12);
    }

    #[test]
    fn extend_and_collapse() {
        let doc = Document::from_text("abcdef");
        let s = doc.move_selection(Selection::caret(2), Movement::Right, true, &mut None);
        let s = doc.move_selection(s, Movement::Right, true, &mut None);
        assert_eq!(s, Selection::new(2, 4));
        assert_eq!(
            doc.move_selection(s, Movement::Left, false, &mut None),
            Selection::caret(2)
        );
    }

    #[test]
    fn caret_steps_over_whole_clusters() {
        // "a", "e" + combining acute, a ZWJ family, "b".
        let doc = Document::from_text("ae\u{301}👨\u{200d}👩\u{200d}👧b\nxe\u{301}");
        assert_eq!(mv(&doc, 1, Movement::Right), 3);
        assert_eq!(mv(&doc, 3, Movement::Right), 8);
        assert_eq!(mv(&doc, 8, Movement::Left), 3);
        assert_eq!(mv(&doc, 3, Movement::Left), 1);
        // Moving up from column 2 of "xé" lands on a boundary, not between
        // "e" and its accent.
        let below = doc.position_to_char(TextPosition::new(1, 2));
        assert!(doc.is_grapheme_boundary(mv(&doc, below, Movement::Up)));
        assert_eq!(mv(&doc, below, Movement::Up), 1);
    }

    #[test]
    fn movement_over_multibyte_text() {
        let doc = Document::from_text("é😀\n中");
        assert_eq!(mv(&doc, 1, Movement::Right), 2);
        assert_eq!(
            doc.char_to_position(mv(&doc, 1, Movement::Down)),
            TextPosition::new(1, 1)
        );
    }
}
