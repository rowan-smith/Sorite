//! High-level editing commands built on [`Document::apply`].

use crate::{AppliedChange, Document, DocumentError, Edit, EditGroupHint, Selection};

const INDENT: &str = "    ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditCommand {
    /// Insert typed text, replacing the selection.
    Type(String),
    /// Insert pasted or programmatic text as a single undo step.
    Insert(String),
    /// Insert a line break and copy the current line's indentation.
    Newline,
    Backspace,
    DeleteForward,
    DeleteWordBackward,
    /// Insert indentation at the caret or replace the selection with it.
    Indent,
}

impl Document {
    /// Execute `command` against `selection`, updating it in place.
    pub fn execute(
        &mut self,
        selection: &mut Selection,
        command: EditCommand,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        let before = selection.clamped(self.len_chars());
        let range = before.range();
        let (edit, hint) = match command {
            EditCommand::Type(text) => {
                let hint = if before.is_empty() && text.chars().count() == 1 {
                    EditGroupHint::Typing
                } else {
                    EditGroupHint::Standalone
                };
                (Edit::replace(range, text), hint)
            }
            EditCommand::Insert(text) => (Edit::replace(range, text), EditGroupHint::Standalone),
            EditCommand::Newline => {
                let line = self.char_to_line(before.start());
                let line_start = self.line_to_char(line);
                let indent: String = (line_start..before.start())
                    .map_while(|i| self.char_at(i).filter(|c| *c == ' ' || *c == '\t'))
                    .collect();
                (
                    Edit::replace(range, format!("\n{indent}")),
                    EditGroupHint::Standalone,
                )
            }
            EditCommand::Indent => (Edit::replace(range, INDENT), EditGroupHint::Standalone),
            EditCommand::Backspace => {
                if !before.is_empty() {
                    (Edit::delete(range), EditGroupHint::Standalone)
                } else if before.head == 0 {
                    return Ok(Vec::new());
                } else {
                    (
                        Edit::delete(before.head - 1..before.head),
                        EditGroupHint::Deleting,
                    )
                }
            }
            EditCommand::DeleteForward => {
                if !before.is_empty() {
                    (Edit::delete(range), EditGroupHint::Standalone)
                } else if before.head >= self.len_chars() {
                    return Ok(Vec::new());
                } else {
                    (
                        Edit::delete(before.head..before.head + 1),
                        EditGroupHint::Deleting,
                    )
                }
            }
            EditCommand::DeleteWordBackward => {
                if !before.is_empty() {
                    (Edit::delete(range), EditGroupHint::Standalone)
                } else {
                    let target = self
                        .move_selection(before, crate::Movement::WordLeft, false, &mut None)
                        .head;
                    if target == before.head {
                        return Ok(Vec::new());
                    }
                    (Edit::delete(target..before.head), EditGroupHint::Standalone)
                }
            }
        };
        let after = Selection::caret(edit.range.start + edit.text.chars().count());
        let changes = self.apply(vec![edit], before, after, hint)?;
        *selection = after;
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_selection_and_newline_keeps_indent() {
        let mut doc = Document::from_text("    let x;");
        let mut sel = Selection::new(8, 9);
        doc.execute(&mut sel, EditCommand::Type("y".into()))
            .unwrap();
        assert_eq!(doc.text(), "    let y;");
        sel = Selection::caret(doc.len_chars());
        doc.execute(&mut sel, EditCommand::Newline).unwrap();
        assert_eq!(doc.text(), "    let y;\n    ");
        assert_eq!(sel, Selection::caret(doc.len_chars()));
    }

    #[test]
    fn backspace_and_delete_at_boundaries_are_noops() {
        let mut doc = Document::from_text("ab");
        let mut sel = Selection::caret(0);
        assert!(
            doc.execute(&mut sel, EditCommand::Backspace)
                .unwrap()
                .is_empty()
        );
        sel = Selection::caret(2);
        assert!(
            doc.execute(&mut sel, EditCommand::DeleteForward)
                .unwrap()
                .is_empty()
        );
        doc.execute(&mut sel, EditCommand::Backspace).unwrap();
        assert_eq!(doc.text(), "a");
        assert!(doc.is_dirty());
    }

    #[test]
    fn backspace_over_multibyte_char() {
        let mut doc = Document::from_text("a😀");
        let mut sel = Selection::caret(2);
        doc.execute(&mut sel, EditCommand::Backspace).unwrap();
        assert_eq!(doc.text(), "a");
        assert_eq!(sel, Selection::caret(1));
    }

    #[test]
    fn delete_word_backward() {
        let mut doc = Document::from_text("foo bar");
        let mut sel = Selection::caret(7);
        doc.execute(&mut sel, EditCommand::DeleteWordBackward)
            .unwrap();
        assert_eq!(doc.text(), "foo ");
    }

    #[test]
    fn undo_restores_selection_after_typed_word() {
        let mut doc = Document::from_text("");
        let mut sel = Selection::caret(0);
        for ch in "abc".chars() {
            doc.execute(&mut sel, EditCommand::Type(ch.to_string()))
                .unwrap();
        }
        let (_, restored) = doc.undo().unwrap();
        assert_eq!(doc.text(), "");
        assert_eq!(restored, Selection::caret(0));
    }
}
