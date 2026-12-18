//! The Local History view: copies of the active file (opt-in per workspace
//! folder), deleted files that have copies, and recent file operations. A
//! port of the WebView's `HistoryPanel.tsx` and session-host `history.rs`.
//!
//! The core keeps the copies and reads them in the background; comparing
//! or restoring first asks for a copy's text and acts when it arrives
//! ([`HistoryView::request`], [`HistoryView::poll`]). Restoring is a
//! reviewed proposal: nothing is written until the user applies the
//! review and saves.

use std::time::{Duration, SystemTime};

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::history::{FileHistory, HistoryEntry};
use ide_core::workspace::RootId;

use super::explorer::Key;
use super::files;

/// Deleted files listed at most.
pub const MAX_DELETED: usize = 500;
/// Characters of a copy id the view passes on (the core's ids are short).
pub const MAX_ID: usize = 128;

/// One copy of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub time: SystemTime,
    pub label: String,
    pub bytes: u64,
}

impl From<&HistoryEntry> for Entry {
    fn from(e: &HistoryEntry) -> Self {
        Self {
            id: e.id.clone(),
            time: e.time,
            label: e.label.clone(),
            bytes: e.bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copies {
    Off,
    Excluded(String),
    Loading,
    /// Newest first.
    Ready(Vec<Entry>),
}

/// History of the active file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    pub file: Key,
    /// The folder that owns it: history is on or off per folder.
    pub folder: RootId,
    pub folder_label: String,
    pub enabled: bool,
    pub copies: Copies,
}

/// The history of the active document's file, or `None` when no file in
/// the workspace is active.
pub fn file_state(ide: &mut Ide, active: Option<DocumentId>) -> Option<FileState> {
    let path = ide.document(active?)?.path.clone();
    let file = Key::from_local(ide, &path)?;
    let root = ide.roots().iter().find(|r| r.id() == file.root)?;
    let (folder_label, root_path) = (root.label().to_string(), root.root().to_path_buf());
    let enabled = ide.history_enabled(&root_path);
    let copies = match ide.file_history(&path) {
        FileHistory::Off => Copies::Off,
        FileHistory::Excluded(reason) => Copies::Excluded(reason.to_string()),
        FileHistory::Loading => Copies::Loading,
        FileHistory::Ready(entries) => {
            Copies::Ready(entries.iter().rev().map(Entry::from).collect())
        }
    };
    Some(FileState {
        folder: file.root,
        file,
        folder_label,
        enabled,
        copies,
    })
}

/// A deleted file with a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    pub file: Key,
    pub shown: String,
    pub entry: Entry,
}

/// Deleted files that have copies, newest first; `None` while the store
/// is read.
pub fn deleted(ide: &mut Ide) -> Option<Vec<Deleted>> {
    let files = ide.deleted_with_history()?;
    Some(
        files
            .iter()
            .rev()
            .take(MAX_DELETED)
            .filter_map(|(path, entry)| {
                let file = Key::from_local(ide, path)?;
                Some(Deleted {
                    shown: files::place_text(ide, &file),
                    file,
                    entry: Entry::from(entry),
                })
            })
            .collect(),
    )
}

/// Turn copies on or off for a workspace folder.
pub fn set_enabled(ide: &mut Ide, folder: RootId, on: bool) -> Result<(), String> {
    let root = ide
        .roots()
        .iter()
        .find(|r| r.id() == folder)
        .map(|r| r.root().to_path_buf())
        .ok_or("not a folder of this workspace")?;
    ide.set_history_enabled(&root, on)
}

/// Remove every copy of a folder's files (asked first by the view).
pub fn clear(ide: &mut Ide, folder: RootId) {
    if let Some(root) = ide
        .roots()
        .iter()
        .find(|r| r.id() == folder)
        .map(|r| r.root().to_path_buf())
    {
        ide.clear_history(Some(&root));
    }
}

/// What to do with a copy's text once it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    /// Show it beside the active editor.
    Compare,
    /// Propose it as the file's content, for review.
    Restore(Key),
}

/// A copy's text arrived, or could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ready {
    Text {
        then: Then,
        id: String,
        text: String,
    },
    Failed(String),
}

/// The view's own state: one read waiting at a time (a new request
/// replaces it), and whether Clear History is being confirmed.
#[derive(Debug, Default)]
pub struct HistoryView {
    pending: Option<(String, Then)>,
    pub confirm_clear: bool,
}

impl HistoryView {
    /// Ask for a copy's text; answered now when it is already read.
    pub fn request(&mut self, ide: &mut Ide, id: &str, then: Then) -> Option<Ready> {
        if id.len() > MAX_ID {
            return Some(Ready::Failed("not a copy of this workspace".into()));
        }
        if let Err(err) = ide.request_history_text(id) {
            return Some(Ready::Failed(err));
        }
        self.pending = Some((id.to_string(), then));
        self.poll(ide)
    }

    /// Whether a read is waiting.
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// The waiting read, once the core has it.
    pub fn poll(&mut self, ide: &Ide) -> Option<Ready> {
        let (id, _) = self.pending.as_ref()?;
        let result = ide.history_text(id)?.clone();
        let (id, then) = self.pending.take()?;
        Some(match result {
            Ok(text) => Ready::Text { then, id, text },
            Err(message) => Ready::Failed(message),
        })
    }
}

/// A file operation's state, in words (`operationStatus`).
pub fn operation_status(op: &files::Operation) -> String {
    if op.running {
        "running…".into()
    } else if op.undone {
        "undone".into()
    } else if op.failed.is_some() {
        format!("{} of {} done", op.completed, op.steps.len())
    } else {
        "done".into()
    }
}

/// When a copy was taken, relative to `now` ("just now", "5 min ago",
/// "3 h ago", "2 days ago").
pub fn age(time: SystemTime, now: SystemTime) -> String {
    let d = now.duration_since(time).unwrap_or(Duration::ZERO).as_secs();
    match d {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86_400 => format!("{} h ago", d / 3600),
        _ => {
            let days = d / 86_400;
            format!("{days} day{} ago", if days == 1 { "" } else { "s" })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_read_like_the_webview() {
        let mut op = files::Operation {
            id: ide_core::resources::ResourceTxnId(1),
            title: "Move a".into(),
            steps: vec!["a".into(), "b".into()],
            completed: 1,
            failed: Some("Step 2 of 2 failed: x".into()),
            running: false,
            undone: false,
            undoable: true,
        };
        assert_eq!(operation_status(&op), "1 of 2 done");
        op.failed = None;
        assert_eq!(operation_status(&op), "done");
        op.undone = true;
        assert_eq!(operation_status(&op), "undone");
        op.running = true;
        assert_eq!(operation_status(&op), "running…");
    }

    #[test]
    fn ages_are_short() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10 * 86_400);
        let ago = |s| age(now - Duration::from_secs(s), now);
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(300), "5 min ago");
        assert_eq!(ago(7200), "2 h ago");
        assert_eq!(ago(86_400), "1 day ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
        // A clock that went back is "just now", never a panic.
        assert_eq!(age(now + Duration::from_secs(9), now), "just now");
    }
}
