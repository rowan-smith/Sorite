//! High-level editing commands built on [`Document::apply`].

use crate::{AppliedChange, Document, DocumentError, Edit, EditGroupHint, Selection};

/// One level of indentation, as Indent and auto-indent insert it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentUnit {
    /// This many spaces (1–16).
    Spaces(u8),
    Tab,
}

impl IndentUnit {
    pub fn text(self) -> String {
        match self {
            Self::Spaces(n) => " ".repeat(usize::from(n.clamp(1, 16))),
            Self::Tab => "\t".into(),
        }
    }
}

impl Default for IndentUnit {
    fn default() -> Self {
        Self::Spaces(4)
    }
}

/// Opening and closing characters for auto-closing and smart indentation.
const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"')];

/// Typing conveniences. Both are on by default and can be turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditOptions {
    /// Newline after an opening bracket indents one more level; between a
    /// pair it also puts the closing bracket on its own line.
    pub auto_indent: bool,
    /// Typing an opening bracket or quote inserts its partner, typing the
    /// partner steps over it, and Backspace inside an empty pair removes
    /// both. With a selection, the opener wraps it.
    pub auto_close: bool,
    /// What one indentation level inserts (EditorConfig or settings).
    pub indent_unit: IndentUnit,
}

impl Default for EditOptions {
    fn default() -> Self {
        Self {
            auto_indent: true,
            auto_close: true,
            indent_unit: IndentUnit::Spaces(4),
        }
    }
}

impl EditOptions {
    /// No conveniences: every command does exactly what it names.
    pub const PLAIN: Self = Self {
        auto_indent: false,
        auto_close: false,
        indent_unit: IndentUnit::Spaces(4),
    };
}

fn closer_for(open: char) -> Option<char> {
    PAIRS.iter().find(|(o, _)| *o == open).map(|(_, c)| *c)
}

fn is_closer(ch: char) -> bool {
    PAIRS.iter().any(|(_, c)| *c == ch)
}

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
    /// Execute `command` against `selection` exactly as named, updating the
    /// selection in place. See [`execute_with`](Self::execute_with).
    pub fn execute(
        &mut self,
        selection: &mut Selection,
        command: EditCommand,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        self.execute_with(selection, command, EditOptions::PLAIN)
    }

    /// Execute `command` with typing conveniences. Every command is one
    /// undoable step (typing still merges into words).
    pub fn execute_with(
        &mut self,
        selection: &mut Selection,
        command: EditCommand,
        options: EditOptions,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        let before = selection.clamped(self.len_chars());
        if let Some(result) = self.smart(selection, before, &command, options) {
            return result;
        }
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
            EditCommand::Indent => (
                Edit::replace(range, options.indent_unit.text()),
                EditGroupHint::Standalone,
            ),
            EditCommand::Backspace => {
                if !before.is_empty() {
                    (Edit::delete(range), EditGroupHint::Standalone)
                } else if before.head == 0 {
                    return Ok(Vec::new());
                } else {
                    (
                        Edit::delete(self.prev_grapheme_boundary(before.head)..before.head),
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
                        Edit::delete(before.head..self.next_grapheme_boundary(before.head)),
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

impl Document {
    /// The convenience behaviour for `command`, if any applies.
    fn smart(
        &mut self,
        selection: &mut Selection,
        before: Selection,
        command: &EditCommand,
        options: EditOptions,
    ) -> Option<Result<Vec<AppliedChange>, DocumentError>> {
        let next = self.char_at(before.head);
        let prev = before.head.checked_sub(1).and_then(|i| self.char_at(i));
        let (edits, after) = match command {
            EditCommand::Type(text) if options.auto_close => {
                let mut chars = text.chars();
                let (Some(ch), None) = (chars.next(), chars.next()) else {
                    return None;
                };
                if !before.is_empty() {
                    // Wrap the selection, keeping it selected.
                    let close = closer_for(ch)?;
                    let range = before.range();
                    let inner = self.slice_to_string(range.clone());
                    let len = inner.chars().count();
                    let edit = Edit::replace(range.clone(), format!("{ch}{inner}{close}"));
                    (
                        vec![edit],
                        Selection::new(range.start + 1, range.start + 1 + len),
                    )
                } else if is_closer(ch) && next == Some(ch) {
                    // Step over the closer that is already there.
                    *selection = Selection::caret(before.head + 1);
                    return Some(Ok(Vec::new()));
                } else {
                    let close = closer_for(ch)?;
                    let next_ok = next.is_none_or(|n| n.is_whitespace() || is_closer(n));
                    let quote_ok =
                        ch != '"' || !prev.is_some_and(|p| p.is_alphanumeric() || p == '"');
                    if !(next_ok && quote_ok) {
                        return None;
                    }
                    (
                        vec![Edit::insert(before.head, format!("{ch}{close}"))],
                        Selection::caret(before.head + 1),
                    )
                }
            }
            EditCommand::Backspace if options.auto_close && before.is_empty() => {
                let (Some(p), Some(n)) = (prev, next) else {
                    return None;
                };
                if closer_for(p) != Some(n) {
                    return None;
                }
                (
                    vec![Edit::delete(before.head - 1..before.head + 1)],
                    Selection::caret(before.head - 1),
                )
            }
            EditCommand::Newline if options.auto_indent => {
                let start = before.start();
                let line_start = self.line_to_char(self.char_to_line(start));
                let indent: String = (line_start..start)
                    .map_while(|i| self.char_at(i).filter(|c| *c == ' ' || *c == '\t'))
                    .collect();
                let opener = (line_start..start)
                    .rev()
                    .filter_map(|i| self.char_at(i))
                    .find(|c| !c.is_whitespace())
                    .filter(|c| matches!(c, '(' | '[' | '{'))?;
                // An existing tab indentation keeps using tabs.
                let unit = if indent.starts_with('\t') {
                    "\t".to_owned()
                } else {
                    options.indent_unit.text()
                };
                let inner = format!("\n{indent}{unit}");
                let caret = start + inner.chars().count();
                let text = if self.char_at(before.end()) == closer_for(opener) {
                    format!("{inner}\n{indent}")
                } else {
                    inner
                };
                (
                    vec![Edit::replace(before.range(), text)],
                    Selection::caret(caret),
                )
            }
            _ => return None,
        };
        let result = self.apply(edits, before, after, EditGroupHint::Standalone);
        if result.is_ok() {
            *selection = after;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, at: usize, commands: &[EditCommand]) -> (Document, Selection) {
        let mut doc = Document::from_text(text);
        let mut sel = Selection::caret(at);
        for command in commands {
            doc.execute_with(&mut sel, command.clone(), EditOptions::default())
                .unwrap();
        }
        (doc, sel)
    }

    fn typed(s: &str) -> Vec<EditCommand> {
        s.chars()
            .map(|c| EditCommand::Type(c.to_string()))
            .collect()
    }

    #[test]
    fn brackets_close_step_over_and_delete_as_pairs() {
        let (doc, sel) = run("", 0, &typed("f(x"));
        assert_eq!(doc.text(), "f(x)");
        assert_eq!(sel, Selection::caret(3));
        let (doc, sel) = run("", 0, &typed("f(x)"));
        assert_eq!(doc.text(), "f(x)", "typing the closer steps over it");
        assert_eq!(sel, Selection::caret(4));
        let (doc, _) = run(
            "",
            0,
            &[typed("[").as_slice(), &[EditCommand::Backspace]].concat(),
        );
        assert_eq!(doc.text(), "", "backspace in an empty pair removes both");
        // Before a word, an opener is just a character.
        let (doc, _) = run("x", 0, &typed("("));
        assert_eq!(doc.text(), "(x");
        // A quote after a word character is an apostrophe-like literal.
        let (doc, _) = run("a", 1, &typed("\""));
        assert_eq!(doc.text(), "a\"");
    }

    #[test]
    fn opener_wraps_the_selection_and_undo_is_one_step() {
        let mut doc = Document::from_text("a + b");
        let mut sel = Selection::new(0, 5);
        doc.execute_with(
            &mut sel,
            EditCommand::Type("(".into()),
            EditOptions::default(),
        )
        .unwrap();
        assert_eq!(doc.text(), "(a + b)");
        assert_eq!(sel, Selection::new(1, 6));
        doc.undo().unwrap();
        assert_eq!(doc.text(), "a + b");
    }

    #[test]
    fn newline_indents_after_an_opener_and_splits_a_pair() {
        let (doc, sel) = run("    fn f() {}", 12, &[EditCommand::Newline]);
        assert_eq!(doc.text(), "    fn f() {\n        \n    }");
        assert_eq!(
            doc.char_to_position(sel.head),
            crate::TextPosition::new(1, 8)
        );
        let (doc, _) = run("\tif x {", 7, &[EditCommand::Newline]);
        assert_eq!(doc.text(), "\tif x {\n\t\t");
        let (mut doc, mut sel) = run("x", 1, &[EditCommand::Newline]);
        assert_eq!(doc.text(), "x\n", "no opener: plain newline");
        doc.execute_with(&mut sel, EditCommand::Newline, EditOptions::default())
            .unwrap();
        doc.undo().unwrap();
        assert_eq!(doc.text(), "x\n", "one undo step per newline");
    }

    #[test]
    fn conveniences_can_be_turned_off() {
        let mut doc = Document::from_text("{}");
        let mut sel = Selection::caret(1);
        doc.execute(&mut sel, EditCommand::Newline).unwrap();
        assert_eq!(doc.text(), "{\n}");
        let mut doc = Document::from_text("");
        let mut sel = Selection::caret(0);
        doc.execute(&mut sel, EditCommand::Type("(".into()))
            .unwrap();
        assert_eq!(doc.text(), "(");
    }

    #[test]
    fn backspace_and_delete_remove_whole_clusters() {
        let text = "a👨\u{200d}👩\u{200d}👧e\u{301}";
        let mut doc = Document::from_text(text);
        let mut sel = Selection::caret(doc.len_chars());
        doc.execute(&mut sel, EditCommand::Backspace).unwrap();
        assert_eq!(doc.text(), "a👨\u{200d}👩\u{200d}👧");
        doc.execute(&mut sel, EditCommand::Backspace).unwrap();
        assert_eq!(doc.text(), "a");
        let mut doc = Document::from_text(text);
        let mut sel = Selection::caret(1);
        doc.execute(&mut sel, EditCommand::DeleteForward).unwrap();
        assert_eq!(doc.text(), "ae\u{301}");
    }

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
