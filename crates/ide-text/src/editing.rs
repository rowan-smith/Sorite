//! High-level editing commands built on [`Document::apply`].

use crate::{AppliedChange, Document, DocumentError, Edit, EditGroupHint, Selection, SelectionSet};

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

/// Lines [`detect_indent`] reads at most.
pub const DETECT_INDENT_LINES: usize = 10_000;

/// The indentation a text already uses (P4-023), read from at most
/// [`DETECT_INDENT_LINES`] lines: tabs when more lines start with a tab
/// than with spaces, otherwise the most common step in leading spaces
/// between neighbouring lines with text (2 to 8; a smaller step wins a
/// tie). `None` when too few lines are indented to tell.
pub fn detect_indent<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<IndentUnit> {
    let mut tabs = 0usize;
    let mut spaced = 0usize;
    let mut steps = [0usize; 9];
    let mut previous: Option<usize> = None;
    for line in lines.into_iter().take(DETECT_INDENT_LINES) {
        let line = line.trim_end_matches(['\n', '\r']);
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            previous = None;
            continue;
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        if spaces > 0 {
            spaced += 1;
        }
        // A continuation such as ` * ` in a block comment steps by one;
        // only steps of two or more count.
        if let Some(before) = previous {
            let step = spaces.abs_diff(before);
            if (2..=8).contains(&step) {
                steps[step] += 1;
            }
        }
        previous = Some(spaces);
    }
    if tabs + spaced < 2 {
        return None;
    }
    if tabs > spaced {
        return Some(IndentUnit::Tab);
    }
    let (step, count) =
        steps.iter().enumerate().skip(2).fold(
            (0, 0),
            |best, (step, &n)| if n > best.1 { (step, n) } else { best },
        );
    (count > 0).then_some(IndentUnit::Spaces(step as u8))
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
        match self.plan(before, &command, options) {
            Plan::Nothing => Ok(Vec::new()),
            Plan::Move(after) => {
                *selection = after;
                Ok(Vec::new())
            }
            Plan::Edit { edit, after, hint } => {
                let changes = self.apply(vec![edit], before, after, hint)?;
                *selection = after;
                Ok(changes)
            }
        }
    }

    /// Execute `command` at every selection of `selections` (multi-cursor)
    /// with the same typing rules as [`execute_with`](Self::execute_with),
    /// as one transaction and one undo step that restores every selection.
    ///
    /// The set is first [normalized](SelectionSet::normalized), so ranges
    /// that share text act once. Each selection's edit is worked out
    /// against the text before the command; where two edits would overlap
    /// (Backspace in an empty pair next to another caret), the first one
    /// in document order wins and the other selection only moves with the
    /// text. Afterwards the set is normalized again, so carets that met
    /// become one. Consecutive typing or deleting merges into one undo step
    /// exactly as with one caret. A set with no secondaries takes the
    /// single-selection path unchanged.
    pub fn execute_each_with(
        &mut self,
        selections: &mut SelectionSet,
        command: EditCommand,
        options: EditOptions,
    ) -> Result<Vec<AppliedChange>, DocumentError> {
        if selections.secondary.is_empty() {
            return self.execute_with(&mut selections.primary, command, options);
        }
        let before = selections.clone().clamped(self.len_chars()).normalized();
        if before.secondary.is_empty() {
            let mut one = before.primary;
            let result = self.execute_with(&mut one, command, options);
            if result.is_ok() {
                *selections = one.into();
            }
            return result;
        }
        let (ordered, primary) = before.ordered();
        let mut plans: Vec<Plan> = ordered
            .iter()
            .map(|sel| self.plan(*sel, &command, options))
            .collect();
        // Edits never overlap: a later one that would is dropped.
        let mut reached = 0;
        let mut first = true;
        for plan in &mut plans {
            if let Plan::Edit { edit, .. } = plan {
                if !first && edit.range.start < reached {
                    *plan = Plan::Nothing;
                    continue;
                }
                first = false;
                reached = edit.range.end;
            }
        }
        // Map every selection to the text after all the edits.
        let mut kept: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
        let mut after: Vec<Selection> = Vec::with_capacity(plans.len());
        let mut hints = Vec::new();
        let mut edits = Vec::new();
        for (sel, plan) in ordered.iter().zip(plans) {
            match plan {
                Plan::Nothing => after.push(map_selection(*sel, &kept)),
                Plan::Move(to) => after.push(map_selection(to, &kept)),
                Plan::Edit {
                    edit,
                    after: to,
                    hint,
                } => {
                    let shift = shift_before(&kept);
                    after.push(Selection::new(
                        offset(to.anchor, shift),
                        offset(to.head, shift),
                    ));
                    kept.push((edit.range.clone(), edit.text.chars().count()));
                    hints.push(hint);
                    edits.push(edit);
                }
            }
        }
        let primary_after = after[primary];
        let secondary_after: Vec<Selection> = after
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != primary)
            .map(|(_, s)| *s)
            .collect();
        let after = SelectionSet::new(primary_after, secondary_after);
        if edits.is_empty() {
            *selections = after.normalized();
            return Ok(Vec::new());
        }
        let hint = if hints.iter().all(|h| *h == hints[0]) {
            hints[0]
        } else {
            EditGroupHint::Standalone
        };
        // `apply_set` takes edits in descending order, each in the
        // coordinates before the call.
        edits.reverse();
        let changes = self.apply_set(edits, before, after.clone(), hint)?;
        *selections = after.clamped(self.len_chars()).normalized();
        Ok(changes)
    }
}

/// What a command does at one selection, against the unchanged text.
enum Plan {
    /// Nothing changes and the selection stays.
    Nothing,
    /// No edit; the selection moves (typing over a closer).
    Move(Selection),
    /// One edit, the selection after it (in the coordinates after this
    /// edit alone) and its undo grouping.
    Edit {
        edit: Edit,
        after: Selection,
        hint: EditGroupHint,
    },
}

/// How far the kept edits (all before the position) moved the text.
fn shift_before(kept: &[(std::ops::Range<usize>, usize)]) -> isize {
    kept.iter()
        .map(|(range, inserted)| *inserted as isize - range.len() as isize)
        .sum()
}

fn offset(at: usize, shift: isize) -> usize {
    at.saturating_add_signed(shift)
}

/// A position that no edit of its own moved, after the kept edits: inside
/// a replaced range it lands at the end of the replacement.
fn map_position(at: usize, kept: &[(std::ops::Range<usize>, usize)]) -> usize {
    let mut shift = 0isize;
    for (range, inserted) in kept {
        if at >= range.end {
            shift += *inserted as isize - range.len() as isize;
        } else if at > range.start {
            return offset(range.start + inserted, shift);
        }
    }
    offset(at, shift)
}

fn map_selection(sel: Selection, kept: &[(std::ops::Range<usize>, usize)]) -> Selection {
    Selection::new(map_position(sel.anchor, kept), map_position(sel.head, kept))
}

impl Document {
    /// The edit `command` makes at `before` (clamped), conveniences first.
    fn plan(&self, before: Selection, command: &EditCommand, options: EditOptions) -> Plan {
        if let Some(plan) = self.smart(before, command, options) {
            return plan;
        }
        let range = before.range();
        let (edit, hint) = match command {
            EditCommand::Type(text) => {
                let hint = if before.is_empty() && text.chars().count() == 1 {
                    EditGroupHint::Typing
                } else {
                    EditGroupHint::Standalone
                };
                (Edit::replace(range, text.clone()), hint)
            }
            EditCommand::Insert(text) => (
                Edit::replace(range, text.clone()),
                EditGroupHint::Standalone,
            ),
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
                    return Plan::Nothing;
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
                    return Plan::Nothing;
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
                        return Plan::Nothing;
                    }
                    (Edit::delete(target..before.head), EditGroupHint::Standalone)
                }
            }
        };
        let after = Selection::caret(edit.range.start + edit.text.chars().count());
        Plan::Edit { edit, after, hint }
    }

    /// The convenience behaviour for `command`, if any applies.
    fn smart(
        &self,
        before: Selection,
        command: &EditCommand,
        options: EditOptions,
    ) -> Option<Plan> {
        let next = self.char_at(before.head);
        let prev = before.head.checked_sub(1).and_then(|i| self.char_at(i));
        let (edit, after) = match command {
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
                    (edit, Selection::new(range.start + 1, range.start + 1 + len))
                } else if is_closer(ch) && next == Some(ch) {
                    // Step over the closer that is already there.
                    return Some(Plan::Move(Selection::caret(before.head + 1)));
                } else {
                    let close = closer_for(ch)?;
                    let next_ok = next.is_none_or(|n| n.is_whitespace() || is_closer(n));
                    let quote_ok =
                        ch != '"' || !prev.is_some_and(|p| p.is_alphanumeric() || p == '"');
                    if !(next_ok && quote_ok) {
                        return None;
                    }
                    (
                        Edit::insert(before.head, format!("{ch}{close}")),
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
                    Edit::delete(before.head - 1..before.head + 1),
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
                (Edit::replace(before.range(), text), Selection::caret(caret))
            }
            _ => return None,
        };
        Some(Plan::Edit {
            edit,
            after,
            hint: EditGroupHint::Standalone,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indentation_is_detected_from_the_text() {
        let two = "function a() {\n  if (x) {\n    y();\n  }\n  /**\n   * doc\n   */\n}\n";
        assert_eq!(detect_indent(two.lines()), Some(IndentUnit::Spaces(2)));
        let four = "fn a() {\n    if x {\n        y();\n    }\n}\nfn b() {\n    z();\n}\n";
        assert_eq!(detect_indent(four.lines()), Some(IndentUnit::Spaces(4)));
        let tabs = "fn a() {\n\tif x {\n\t\ty();\n\t}\n}\n";
        assert_eq!(detect_indent(tabs.lines()), Some(IndentUnit::Tab));
        assert_eq!(
            detect_indent("one\ntwo\n".lines()),
            None,
            "nothing indented"
        );
        assert_eq!(
            detect_indent("a\n b\n".lines()),
            None,
            "one line is too few"
        );
    }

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
    fn carets(text: &str, at: &[usize]) -> (Document, SelectionSet) {
        let set = SelectionSet::new(
            Selection::caret(at[0]),
            at[1..].iter().map(|a| Selection::caret(*a)).collect(),
        );
        (Document::from_text(text), set)
    }

    fn each(doc: &mut Document, set: &mut SelectionSet, commands: &[EditCommand]) {
        for command in commands {
            doc.execute_each_with(set, command.clone(), EditOptions::default())
                .unwrap();
        }
    }

    fn heads(set: &SelectionSet) -> (usize, Vec<usize>) {
        (
            set.primary.head,
            set.secondary.iter().map(|s| s.head).collect(),
        )
    }

    #[test]
    fn every_caret_gets_the_typing_rules_and_one_undo_step() {
        let (mut doc, mut set) = carets("a\nb\nc", &[1, 3, 5]);
        each(&mut doc, &mut set, &typed("(x"));
        assert_eq!(doc.text(), "a(x)\nb(x)\nc(x)");
        assert_eq!(heads(&set), (3, vec![8, 13]));
        each(&mut doc, &mut set, &typed(")"));
        assert_eq!(doc.text(), "a(x)\nb(x)\nc(x)", "each caret steps over");
        assert_eq!(heads(&set), (4, vec![9, 14]));
        doc.undo_set().unwrap();
        assert_eq!(doc.text(), "a()\nb()\nc()", "typed text is one step");
        let (_, restored) = doc.undo_set().unwrap();
        assert_eq!(
            doc.text(),
            "a\nb\nc",
            "the pairs are one step, as with one caret"
        );
        assert_eq!(heads(&restored), (1, vec![3, 5]));
        doc.redo_set().unwrap();
        doc.redo_set().unwrap();
        assert_eq!(doc.text(), "a(x)\nb(x)\nc(x)");
    }

    #[test]
    fn several_carets_indent_newlines_and_delete_pairs() {
        let (mut doc, mut set) = carets("  f {}\n  g {}", &[5, 12]);
        each(&mut doc, &mut set, &[EditCommand::Newline]);
        assert_eq!(doc.text(), "  f {\n      \n  }\n  g {\n      \n  }");
        let (mut doc, mut set) = carets("[] []", &[1, 4]);
        each(&mut doc, &mut set, &[EditCommand::Backspace]);
        assert_eq!(doc.text(), " ");
        assert_eq!(heads(&set), (0, vec![1]));
        doc.undo_set().unwrap();
        assert_eq!(doc.text(), "[] []");
    }

    #[test]
    fn selections_that_share_text_act_once_and_carets_that_meet_merge() {
        // The second caret sits inside the first's selection.
        let mut doc = Document::from_text("abcdef");
        let mut set = SelectionSet::new(Selection::new(1, 4), vec![Selection::caret(3)]);
        doc.execute_each_with(&mut set, EditCommand::Type("x".into()), EditOptions::PLAIN)
            .unwrap();
        assert_eq!(doc.text(), "axef");
        assert_eq!(set, SelectionSet::from(Selection::caret(2)));
        // Backspace in an empty pair next to another caret: the first edit
        // wins and the other caret moves with the text, then they merge.
        let (mut doc, mut set) = carets("()", &[1, 2]);
        each(&mut doc, &mut set, &[EditCommand::Backspace]);
        assert_eq!(doc.text(), "");
        assert_eq!(set, SelectionSet::from(Selection::caret(0)));
        // Deleting at adjacent carets until they meet.
        let (mut doc, mut set) = carets("ab", &[2, 1]);
        each(&mut doc, &mut set, &[EditCommand::Backspace]);
        assert_eq!(doc.text(), "");
        assert_eq!(set, SelectionSet::from(Selection::caret(0)));
    }

    #[test]
    fn the_primary_keeps_its_place_and_nothing_happens_at_boundaries() {
        let (mut doc, mut set) = carets("ab", &[2, 0]);
        each(&mut doc, &mut set, &[EditCommand::Backspace]);
        assert_eq!(doc.text(), "a", "the caret at the start does nothing");
        assert_eq!(
            heads(&set),
            (1, vec![0]),
            "primary is still the moved caret"
        );
        let (mut doc, mut set) = carets("ab", &[0, 0]);
        each(&mut doc, &mut set, &[EditCommand::Backspace]);
        assert_eq!(doc.text(), "ab");
        assert_eq!(set, SelectionSet::from(Selection::caret(0)));
        assert!(!doc.can_undo());
    }

    #[test]
    fn one_selection_behaves_exactly_like_execute_with() {
        for text in ["", "a", "(|)", "  if x {", "«ab»"] {
            for command in [
                EditCommand::Type("(".into()),
                EditCommand::Type(")".into()),
                EditCommand::Newline,
                EditCommand::Backspace,
                EditCommand::Indent,
            ] {
                let mut one = Document::from_text(text);
                let mut sel = Selection::caret(text.chars().count());
                one.execute_with(&mut sel, command.clone(), EditOptions::default())
                    .unwrap();
                let mut set_doc = Document::from_text(text);
                let mut set = SelectionSet::from(Selection::caret(text.chars().count()));
                set_doc
                    .execute_each_with(&mut set, command, EditOptions::default())
                    .unwrap();
                assert_eq!(one.text(), set_doc.text());
                assert_eq!(SelectionSet::from(sel), set);
            }
        }
    }

    #[test]
    fn typed_words_at_several_carets_merge_into_one_undo_step() {
        let (mut doc, mut set) = carets("\n", &[0, 1]);
        for ch in "word".chars() {
            doc.execute_each_with(
                &mut set,
                EditCommand::Type(ch.to_string()),
                EditOptions::PLAIN,
            )
            .unwrap();
        }
        assert_eq!(doc.text(), "word\nword");
        doc.undo_set().unwrap();
        assert_eq!(doc.text(), "\n");
    }
}
