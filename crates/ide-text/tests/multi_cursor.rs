//! Multi-range transactions (Phase 2.5 task 005): a multi-cursor edit is
//! one undo step, undo and redo restore every selection range, and typing
//! or deleting at several cursors merges like it does at one.

use ide_text::{Document, Edit, EditGroupHint, Selection, SelectionSet};

/// Carets at `offsets` (ascending): the primary is the first.
fn carets(offsets: &[usize]) -> SelectionSet {
    SelectionSet::new(
        Selection::caret(offsets[0]),
        offsets[1..].iter().map(|&o| Selection::caret(o)).collect(),
    )
}

/// Insert `text` at every caret, as a replica sends it: descending order,
/// each range in the coordinates before the edit. Returns the carets after.
fn type_at(doc: &mut Document, at: &[usize], text: &str, hint: EditGroupHint) -> Vec<usize> {
    let edits = at.iter().rev().map(|&o| Edit::insert(o, text)).collect();
    let n = text.chars().count();
    let after: Vec<usize> = at
        .iter()
        .enumerate()
        .map(|(i, &o)| o + n * (i + 1))
        .collect();
    doc.apply_set(edits, carets(at), carets(&after), hint)
        .unwrap();
    after
}

/// Backspace one char before every caret (descending order).
fn backspace_at(doc: &mut Document, at: &[usize]) -> Vec<usize> {
    let edits = at.iter().rev().map(|&o| Edit::delete(o - 1..o)).collect();
    let after: Vec<usize> = at.iter().enumerate().map(|(i, &o)| o - 1 - i).collect();
    doc.apply_set(edits, carets(at), carets(&after), EditGroupHint::Deleting)
        .unwrap();
    after
}

#[test]
fn typing_a_word_at_three_cursors_is_one_undo_step() {
    let mut doc = Document::from_text("a\nb\nc\n");
    let mut at = vec![1, 3, 5];
    for ch in ["x", "y", "z"] {
        at = type_at(&mut doc, &at, ch, EditGroupHint::Typing);
    }
    assert_eq!(doc.text(), "axyz\nbxyz\ncxyz\n");
    let (_, selection) = doc.undo_set().expect("one step");
    assert_eq!(doc.text(), "a\nb\nc\n", "the whole word at every cursor");
    assert_eq!(selection, carets(&[1, 3, 5]), "every caret restored");
    assert!(!doc.can_undo(), "it was one step");
    let (_, selection) = doc.redo_set().unwrap();
    assert_eq!(doc.text(), "axyz\nbxyz\ncxyz\n");
    assert_eq!(selection, carets(&[4, 9, 14]));
}

#[test]
fn a_space_ends_the_word_at_every_cursor() {
    let mut doc = Document::from_text("a\nb\n");
    let mut at = vec![1, 3];
    for ch in ["x", " ", "y"] {
        at = type_at(&mut doc, &at, ch, EditGroupHint::Typing);
    }
    assert_eq!(doc.text(), "ax y\nbx y\n");
    doc.undo_set().unwrap();
    assert_eq!(doc.text(), "ax \nbx \n");
    doc.undo_set().unwrap();
    assert_eq!(doc.text(), "a\nb\n");
}

#[test]
fn backspace_at_two_cursors_merges_and_undoes_exactly() {
    let mut doc = Document::from_text("abcd\nefgh\n");
    let mut at = vec![4, 9];
    for _ in 0..3 {
        at = backspace_at(&mut doc, &at);
    }
    assert_eq!(doc.text(), "a\ne\n");
    let (_, selection) = doc.undo_set().unwrap();
    assert_eq!(doc.text(), "abcd\nefgh\n");
    assert_eq!(selection, carets(&[4, 9]));
    assert!(!doc.can_undo());
}

#[test]
fn different_cursor_counts_or_orders_do_not_merge() {
    let mut doc = Document::from_text("a\nb\nc\n");
    type_at(&mut doc, &[1, 3], "x", EditGroupHint::Typing);
    // One more cursor appeared: a new step.
    type_at(&mut doc, &[2, 5, 7], "y", EditGroupHint::Typing);
    assert_eq!(doc.text(), "axy\nbxy\ncy\n");
    doc.undo_set().unwrap();
    assert_eq!(doc.text(), "ax\nbx\nc\n");
    // Ascending order (each range after the previous edit) is applied
    // correctly but never merged.
    let mut doc = Document::from_text("a\nb\n");
    let edits = vec![Edit::insert(1, "x"), Edit::insert(4, "x")];
    doc.apply_set(
        edits,
        carets(&[1, 3]),
        carets(&[2, 5]),
        EditGroupHint::Typing,
    )
    .unwrap();
    let edits = vec![Edit::insert(2, "y"), Edit::insert(6, "y")];
    doc.apply_set(
        edits,
        carets(&[2, 5]),
        carets(&[3, 7]),
        EditGroupHint::Typing,
    )
    .unwrap();
    assert_eq!(doc.text(), "axy\nbxy\n");
    doc.undo_set().unwrap();
    assert_eq!(doc.text(), "ax\nbx\n");
    doc.undo_set().unwrap();
    assert_eq!(doc.text(), "a\nb\n");
}

/// Random multi-cursor typing and backspacing: undoing everything returns
/// the original text, and redoing everything returns the final text.
#[test]
fn random_multi_cursor_sessions_undo_and_redo_exactly() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for _ in 0..200 {
        let lines = 2 + next(5) as usize;
        let original: String = (0..lines).map(|i| format!("line{i} é😀\n")).collect();
        let mut doc = Document::from_text(&original);
        // A caret at the end of each line's text.
        let mut at: Vec<usize> = Vec::new();
        let mut offset = 0;
        for i in 0..lines {
            let len = format!("line{i} é😀").chars().count();
            at.push(offset + len);
            offset += len + 1;
        }
        for _ in 0..(1 + next(30)) {
            let roll = next(10);
            if roll < 6 {
                let ch = ["a", "b", " ", "ß", "🙂"][next(5) as usize];
                at = type_at(&mut doc, &at, ch, EditGroupHint::Typing);
            } else if roll < 9 {
                at = backspace_at(&mut doc, &at);
            } else {
                doc.break_undo_group();
            }
        }
        let fin = doc.text();
        let mut steps = 0;
        while doc.undo_set().is_some() {
            steps += 1;
        }
        assert_eq!(doc.text(), original);
        for _ in 0..steps {
            doc.redo_set().unwrap();
        }
        assert_eq!(doc.text(), fin);
    }
}
