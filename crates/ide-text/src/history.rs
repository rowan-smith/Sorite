//! Undo/redo history.
//!
//! Each history entry is a list of primitive changes recorded in application
//! order. Undo applies their inverses in reverse order. Every state of the
//! document has a [`StateId`]; dirty tracking compares the current state with
//! the state recorded at the last save, so undoing back to the saved text
//! makes the document clean again.

use std::collections::VecDeque;

use crate::SelectionSet;

/// Maximum undo entries kept per document. Older entries are discarded.
pub(crate) const MAX_UNDO_ENTRIES: usize = 10_000;

/// Maximum text and records kept for undo per document. Older entries are
/// discarded; the newest one always stays, whatever its size.
pub const MAX_UNDO_BYTES: usize = 64 * 1024 * 1024;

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
    pub selection_before: SelectionSet,
    pub selection_after: SelectionSet,
    pub hint: EditGroupHint,
}

fn change_bytes(changes: &[ChangeRecord]) -> usize {
    changes
        .iter()
        .map(|c| size_of::<ChangeRecord>() + c.removed.len() + c.inserted.len())
        .sum()
}

impl HistoryEntry {
    fn bytes(&self) -> usize {
        let selections =
            self.selection_before.secondary.len() + self.selection_after.secondary.len();
        size_of::<Self>() + selections * size_of::<crate::Selection>() + change_bytes(&self.changes)
    }
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    /// Bytes of `undo` and `redo` together.
    bytes: usize,
    /// The state before the oldest entry kept: the loaded state until
    /// entries are discarded, then the state the last of those led to.
    base: StateId,
    next_id: StateId,
    /// Set when the caret moves or an explicit boundary is requested.
    sealed: bool,
}

impl History {
    pub fn current_state(&self) -> StateId {
        self.undo.back().map_or(self.base, |entry| entry.id)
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
        selection_before: SelectionSet,
        selection_after: SelectionSet,
        hint: EditGroupHint,
        saved_state: Option<StateId>,
    ) {
        self.bytes -= self.redo.iter().map(HistoryEntry::bytes).sum::<usize>();
        self.redo.clear();
        let sealed = std::mem::replace(&mut self.sealed, false);
        if !sealed
            && hint != EditGroupHint::Standalone
            && let Some(top) = self.undo.back()
            && top.hint == hint
            && Some(top.id) != saved_state
            && let Some(shifts) = Self::merge_shifts(&top.changes, &changes, hint)
        {
            let id = self.fresh_id();
            let top = self.undo.back_mut().expect("checked above");
            self.bytes += changes
                .iter()
                .map(|c| c.removed.len() + c.inserted.len())
                .sum::<usize>();
            for ((previous, next), shift) in top.changes.iter_mut().zip(&changes).zip(shifts) {
                Self::merge(previous, next, shift, hint);
            }
            top.selection_after = selection_after;
            top.id = id;
            return;
        }

        let id = self.fresh_id();
        let entry = HistoryEntry {
            id,
            changes,
            selection_before,
            selection_after,
            hint,
        };
        self.bytes += entry.bytes();
        self.undo.push_back(entry);
        self.bound(MAX_UNDO_ENTRIES, MAX_UNDO_BYTES);
    }

    /// Discard the oldest entries beyond either bound, never the newest.
    fn bound(&mut self, entries: usize, bytes: usize) {
        while self.undo.len() > 1 && (self.undo.len() > entries || self.bytes > bytes) {
            if let Some(old) = self.undo.pop_front() {
                self.bytes -= old.bytes();
                self.base = old.id;
            }
        }
    }

    /// Bytes kept for undo and redo.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether `next` continues `previous` change by change (one cursor, or
    /// the same cursors of a multi-cursor edit), and if so, for each change,
    /// how far the changes of `previous` applied after it moved its text.
    ///
    /// A multi-change entry must be in the order the replica applies it:
    /// descending start offsets, each in the coordinates before the entry.
    /// Change `j`'s text then moved only by the changes after it (lower
    /// positions). Any other shape is not merged (a separate undo step,
    /// never a wrong one).
    fn merge_shifts(
        previous: &[ChangeRecord],
        next: &[ChangeRecord],
        hint: EditGroupHint,
    ) -> Option<Vec<isize>> {
        if previous.is_empty() || previous.len() != next.len() {
            return None;
        }
        let descending = |c: &[ChangeRecord]| c.windows(2).all(|w| w[0].start > w[1].start);
        if previous.len() > 1 && !(descending(previous) && descending(next)) {
            return None;
        }
        let delta = |c: &ChangeRecord| {
            c.inserted.chars().count() as isize - c.removed.chars().count() as isize
        };
        let mut shifts = vec![0isize; previous.len()];
        for j in (0..previous.len().saturating_sub(1)).rev() {
            shifts[j] = shifts[j + 1] + delta(&previous[j + 1]);
        }
        previous
            .iter()
            .zip(next)
            .zip(&shifts)
            .all(|((p, n), &shift)| Self::is_contiguous(p, n, shift, hint))
            .then_some(shifts)
    }

    /// `previous.start + shift` is where `previous` begins in the text that
    /// `next` was made against.
    fn is_contiguous(
        previous: &ChangeRecord,
        next: &ChangeRecord,
        shift: isize,
        hint: EditGroupHint,
    ) -> bool {
        let Some(at) = previous.start.checked_add_signed(shift) else {
            return false;
        };
        match hint {
            EditGroupHint::Typing => {
                next.removed.is_empty()
                    && previous.removed.is_empty()
                    && next.start == at + previous.inserted.chars().count()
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
                    && (next.start + removed_len == at || next.start == at)
            }
            EditGroupHint::Standalone => false,
        }
    }

    fn merge(previous: &mut ChangeRecord, next: &ChangeRecord, shift: isize, hint: EditGroupHint) {
        match hint {
            EditGroupHint::Typing => previous.inserted.push_str(&next.inserted),
            EditGroupHint::Deleting => {
                let at = previous.start.wrapping_add_signed(shift);
                if next.start < at {
                    // Backspace: the merged deletion starts `removed` earlier,
                    // in the entry's own coordinates.
                    let mut removed = next.removed.clone();
                    removed.push_str(&previous.removed);
                    previous.removed = removed;
                    previous.start -= next.removed.chars().count();
                } else {
                    previous.removed.push_str(&next.removed);
                }
            }
            EditGroupHint::Standalone => {}
        }
    }

    pub fn pop_undo(&mut self) -> Option<HistoryEntry> {
        self.sealed = true;
        self.undo.pop_back()
    }

    pub fn push_redo(&mut self, entry: HistoryEntry) {
        self.redo.push(entry);
    }

    pub fn pop_redo(&mut self) -> Option<HistoryEntry> {
        self.sealed = true;
        self.redo.pop()
    }

    pub fn push_undo_from_redo(&mut self, entry: HistoryEntry) {
        self.undo.push_back(entry);
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.bytes = 0;
        self.base = 0;
        self.sealed = false;
    }
}
