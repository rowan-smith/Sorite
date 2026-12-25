//! The check a language server runs after a save (contract 3.31).
//!
//! rust-analyzer finds some problems itself and leaves the rest to `cargo
//! check`, which it starts when a document is saved. Until that check has
//! run on the current text, "no problems" is not known. A provider names
//! the check and the work-done progress it is reported with
//! ([`ide_language_api::SaveCheck`]); this module tells whether one is due,
//! running or done. Nothing here waits or times out.

use std::collections::HashSet;

use ide_language_api::SaveCheck;
use serde_json::Value;

/// Checks running at once that are told apart; more are ignored.
const MAX_RUNNING: usize = 64;

/// Whether the server's check covers the documents as it has them now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// A document changed since the last save the server was told of.
    Outdated,
    /// Asked for and not finished.
    Running,
    /// Finished, and no open document changed since it was asked for.
    Done,
}

/// The check of one connection (a new process starts a new tracker).
#[derive(Debug)]
pub(crate) struct Tracker {
    declared: Option<SaveCheck>,
    /// Asked for and not yet reported as begun. The server checks once by
    /// itself when it has loaded the project.
    owed: bool,
    running: HashSet<String>,
    changed: bool,
}

impl Tracker {
    pub(crate) fn new(declared: &Option<SaveCheck>) -> Self {
        Self {
            declared: declared.clone(),
            owed: true,
            running: HashSet::new(),
            changed: false,
        }
    }

    /// What the server calls its check, if it has one.
    pub(crate) fn state(&self) -> Option<(CheckState, &str)> {
        let declared = self.declared.as_ref()?;
        let state = if self.changed {
            CheckState::Outdated
        } else if self.owed || !self.running.is_empty() {
            CheckState::Running
        } else {
            CheckState::Done
        };
        Some((state, declared.name.as_str()))
    }

    /// An open document's text changed.
    pub(crate) fn text_changed(&mut self) {
        self.changed = true;
    }

    /// The server was told of a save, so it starts a check (again).
    pub(crate) fn saved(&mut self) {
        self.changed = false;
        self.owed = true;
    }

    /// Whether `method` with `params` reports this check; it is applied.
    pub(crate) fn notification(&mut self, method: &str, params: &Value) -> bool {
        let Some(declared) = self.declared.as_ref().filter(|_| method == "$/progress") else {
            return false;
        };
        let Some(token) = params
            .get("token")
            .and_then(Value::as_str)
            .filter(|t| t.starts_with(&declared.progress))
        else {
            return false;
        };
        match params.pointer("/value/kind").and_then(Value::as_str) {
            Some("begin") if self.running.len() < MAX_RUNNING => {
                self.running.insert(token.to_owned());
                self.owed = false;
            }
            Some("end") => {
                self.running.remove(token);
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tracker() -> Tracker {
        Tracker::new(&Some(SaveCheck {
            name: "cargo check".into(),
            progress: "rust-analyzer/flycheck/".into(),
        }))
    }

    fn progress(t: &mut Tracker, token: &str, kind: &str) -> bool {
        t.notification(
            "$/progress",
            &json!({"token": token, "value": {"kind": kind, "title": "cargo check"}}),
        )
    }

    #[test]
    fn a_save_is_checked_once_its_progress_has_ended() {
        let state = |t: &Tracker| t.state().unwrap().0;
        let token = "rust-analyzer/flycheck/0";
        let mut t = tracker();
        assert_eq!(state(&t), CheckState::Running, "the first is the server's");
        assert!(progress(&mut t, token, "begin"));
        assert!(progress(&mut t, token, "end"));
        assert_eq!(state(&t), CheckState::Done);

        t.text_changed();
        assert_eq!(state(&t), CheckState::Outdated);
        // The end of a check asked for earlier says nothing about this save.
        progress(&mut t, token, "begin");
        t.saved();
        progress(&mut t, token, "end");
        assert_eq!(state(&t), CheckState::Running);
        progress(&mut t, token, "begin");
        assert_eq!(state(&t), CheckState::Running);
        // Edited meanwhile: the running check is about older text.
        t.text_changed();
        progress(&mut t, token, "end");
        assert_eq!(state(&t), CheckState::Outdated);
    }

    #[test]
    fn other_progress_and_servers_without_a_check_are_left_alone() {
        let mut t = tracker();
        assert!(!progress(&mut t, "rustAnalyzer/Indexing", "begin"));
        assert!(!t.notification("$/progress", &json!({"token": 3, "value": {}})));
        let mut none = Tracker::new(&None);
        assert!(!progress(&mut none, "rust-analyzer/flycheck/0", "begin"));
        assert_eq!(none.state(), None);
    }
}
