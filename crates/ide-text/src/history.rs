//! Undo/redo history.
//!
//! Each history entry is a list of primitive changes recorded in application
//! order. Undo applies their inverses in reverse order. Every state of the
//! document has a [`StateId`]; dirty tracking compares the current state with
//! the state recorded at the last save, so undoing back to the saved text
//! makes the document clean again.

use crate::Selection;

/// Maximum undo entries kept per document. Older entries are discarded.
pub(crate) const MAX_UNDO_ENTRIES: usize = 10_000;

/// Identifies a document state in the history. `0` is the loaded state.
pub(crate) type StateId = u64;

/// Hint telling the history whether an edit may merge with the previous one,
/// so that typing a word is undone as one step rather than per character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditGroupHint {
    /// Never merge with neighbouring edits (paste, programmatic edits).
    Standalone,
    /// Single-character insertion while typing.
    Typing,
    /// Single-character deletion (backspace/delete).
    Deleting,
}

/// A primitive change in char offsets, recorded against the document state
/// immediately before it was applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangeRecord {
    pub start: usize,
    pub removed: String,
    pub inserted: String,
}

impl ChangeRecord {
    pub fn inserted_end(&self) -> usize {
        self.start + self.inserted.chars().count()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HistoryEntry {
    pub id: StateId,
    pub changes: Vec<ChangeRecord>,
    pub selection_before: Selection,
    pub selection_after: Selection,
    pub hint: EditGroupHint,
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    next_id: StateId,
    /// Set when the caret moves or an explicit boundary is requested.
    sealed: bool,
}

impl History {
    pub fn current_state(&self) -> StateId {
        self.undo.last().map_or(0, |entry| entry.id)
    }

    pub fn seal(&mut self) {
        self.sealed = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn fresh_id(&mut self) -> StateId {
        self.next_id += 1;
        self.next_id
    }

    /// Record a new edit. `saved_state` prevents merging into the entry that
    /// represents the saved text, so undo can always return to it.
    pub fn record(
        &mut self,
        changes: Vec<ChangeRecord>,
        selection_before: Selection,
        selection_after: Selection,
        hint: EditGroupHint,
        saved_state: Option<StateId>,
    ) {
        self.redo.clear();
        let sealed = std::mem::replace(&mut self.sealed, false);
        if !sealed
            && hint != EditGroupHint::Standalone
            && let Some(top) = self.undo.last()
            && top.hint == hint
            && Some(top.id) != saved_state
            && changes.len() == 1
            && top.changes.len() == 1
            && Self::is_contiguous(&top.changes[0], &changes[0], hint)
        {
            let id = self.fresh_id();
            let top = self.undo.last_mut().expect("checked above");
            Self::merge(&mut top.changes[0], &changes[0], hint);
            top.selection_after = selection_after;
            top.id = id;
            return;
        }

        let id = self.fresh_id();
        self.undo.push(HistoryEntry {
            id,
            changes,
            selection_before,
            selection_after,
            hint,
        });
        if self.undo.len() > MAX_UNDO_ENTRIES {
            let excess = self.undo.len() - MAX_UNDO_ENTRIES;
            self.undo.drain(..excess);
        }
    }

    fn is_contiguous(previous: &ChangeRecord, next: &ChangeRecord, hint: EditGroupHint) -> bool {
        match hint {
            EditGroupHint::Typing => {
                next.removed.is_empty()
                    && previous.removed.is_empty()
                    && next.start == previous.inserted_end()
                    && !next.inserted.contains('\n')
                    && !previous.inserted.ends_with(char::is_whitespace)
            }
            EditGroupHint::Deleting => {
                let removed_len = next.removed.chars().count();
                next.inserted.is_empty()
                    && previous.inserted.is_empty()
                    && !next.removed.contains('\n')
                    // Backspace: next deletion ends where the previous began.
                    // Delete-forward: next deletion starts at the same offset.
                    && (next.start + removed_len == previous.start || next.start == previous.start)
            }
            EditGroupHint::Standalone => false,
        }
    }

    fn merge(previous: &mut ChangeRecord, next: &ChangeRecord, hint: EditGroupHint) {
        match hint {
            EditGroupHint::Typing => previous.inserted.push_str(&next.inserted),
            EditGroupHint::Deleting => {
                if next.start < previous.start {
                    let mut removed = next.removed.clone();
                    removed.push_str(&previous.removed);
                    previous.removed = removed;
                    previous.start = next.start;
                } else {
                    previous.removed.push_str(&next.removed);
                }
            }
            EditGroupHint::Standalone => {}
        }
    }

    pub fn pop_undo(&mut self) -> Option<HistoryEntry> {
        self.sealed = true;
        self.undo.pop()
    }

    pub fn push_redo(&mut self, entry: HistoryEntry) {
        self.redo.push(entry);
    }

    pub fn pop_redo(&mut self) -> Option<HistoryEntry> {
        self.sealed = true;
        self.redo.pop()
    }

    pub fn push_undo_from_redo(&mut self, entry: HistoryEntry) {
        self.undo.push(entry);
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.sealed = false;
    }
}
