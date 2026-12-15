//! One dialog at a time (NF-024). A dialog the person opens replaces
//! nothing, because the open one is modal. A dialog raised by an event
//! (a save conflict, a closing window, a change proposed for review)
//! must not replace the one the person is using: it waits, and shows
//! when that one closes. In an unattended run (a measurement that no one
//! watches) no dialog is shown and the request is refused, as in the
//! WebView host.

use std::collections::VecDeque;

/// Dialogs that may wait at once; a further one is refused.
pub const MAX_WAITING: usize = 4;

/// What happened to an offered dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Shown,
    /// Another dialog is open: it shows when that one closes.
    Waiting,
    Refused(Refusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// No one is watching this run.
    Unattended,
    /// [`MAX_WAITING`] dialogs already wait.
    TooMany,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Refusal::Unattended => "no dialogs in unattended runs",
            Refusal::TooMany => "too many dialogs are waiting",
        }
    }
}

/// Dialogs raised by events, waiting for the open one to close.
#[derive(Debug)]
pub struct Waiting<T> {
    queue: VecDeque<T>,
    /// Requests refused so far.
    pub refused: u64,
}

impl<T> Default for Waiting<T> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            refused: 0,
        }
    }
}

impl<T> Waiting<T> {
    /// Offer `dialog`: shown in `current` when nothing is open, else kept
    /// waiting; refused in unattended runs or past [`MAX_WAITING`].
    pub fn offer(&mut self, current: &mut Option<T>, dialog: T, unattended: bool) -> Offer {
        if unattended {
            self.refused += 1;
            return Offer::Refused(Refusal::Unattended);
        }
        if current.is_none() {
            *current = Some(dialog);
            return Offer::Shown;
        }
        if self.queue.len() >= MAX_WAITING {
            self.refused += 1;
            return Offer::Refused(Refusal::TooMany);
        }
        self.queue.push_back(dialog);
        Offer::Waiting
    }

    /// After the open dialog closed: show the next waiting one, oldest
    /// first. Nothing happens while one is open.
    pub fn advance(&mut self, current: &mut Option<T>) {
        if current.is_none() {
            *current = self.queue.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Whether a waiting dialog matches `f` (not to ask the same twice).
    pub fn any(&self, f: impl Fn(&T) -> bool) -> bool {
        self.queue.iter().any(f)
    }

    /// Keep only the waiting dialogs `keep` says still apply (a document
    /// that closed, a proposal that was withdrawn).
    pub fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.queue.retain(keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raised_dialog_waits_for_the_open_one_and_shows_in_order() {
        let mut w = Waiting::default();
        let mut current = None;
        assert_eq!(w.offer(&mut current, "settings", false), Offer::Shown);
        assert_eq!(w.offer(&mut current, "conflict", false), Offer::Waiting);
        assert_eq!(w.offer(&mut current, "exit", false), Offer::Waiting);
        assert_eq!(current, Some("settings"), "the open dialog is kept");
        w.advance(&mut current);
        assert_eq!(current, Some("settings"), "nothing moves while one is open");
        current = None;
        w.advance(&mut current);
        assert_eq!(current, Some("conflict"));
        current = None;
        w.advance(&mut current);
        assert_eq!(current, Some("exit"));
        current = None;
        w.advance(&mut current);
        assert_eq!(current, None);
        assert!(w.is_empty());
    }

    #[test]
    fn unattended_runs_and_a_full_queue_refuse() {
        let mut w = Waiting::default();
        let mut current = None;
        assert_eq!(
            w.offer(&mut current, 0, true),
            Offer::Refused(Refusal::Unattended)
        );
        assert_eq!(current, None);
        w.offer(&mut current, 1, false);
        for i in 0..MAX_WAITING {
            assert_eq!(w.offer(&mut current, 10 + i, false), Offer::Waiting);
        }
        assert_eq!(
            w.offer(&mut current, 99, false),
            Offer::Refused(Refusal::TooMany)
        );
        assert_eq!(w.refused, 2);
        assert_eq!(w.len(), MAX_WAITING);
        assert!(w.any(|d| *d == 10));
        w.retain(|d| *d != 10);
        assert!(!w.any(|d| *d == 10));
        assert_eq!(w.len(), MAX_WAITING - 1);
    }
}
