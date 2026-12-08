//! Changes made to open files by other programs. The page asks the core to
//! check when the window regains focus (`check_external_changes`); clean
//! documents reload by themselves (their new text arrives as
//! `documentChanged`), and a document with unsaved edits is flagged:
//! `diskChanged` tells the page, which offers Reload, Compare and Keep mine.
//! Keep mine acknowledges exactly the version the core saw, so the next
//! save overwrites that version and no newer one.

use ide_core::documents::DiskState;
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireDiskState {
    InSync,
    /// Changed on disk while the buffer has unsaved edits (or the change
    /// could not be loaded).
    ModifiedOnDisk,
    DeletedOnDisk,
    /// The path is now a link, folder or special file: save is refused.
    ReplacedOnDisk,
    Inaccessible,
}

impl From<DiskState> for WireDiskState {
    fn from(s: DiskState) -> Self {
        match s {
            DiskState::InSync => Self::InSync,
            DiskState::ModifiedOnDisk => Self::ModifiedOnDisk,
            DiskState::DeletedOnDisk => Self::DeletedOnDisk,
            DiskState::ReplacedOnDisk => Self::ReplacedOnDisk,
            DiskState::Inaccessible => Self::Inaccessible,
        }
    }
}

impl Owner {
    /// Check every open file in the background (results via the poll).
    pub fn check_external_changes(&mut self) {
        self.ide.check_external_changes_async();
    }

    pub fn disk_state(&self, doc: &str) -> Result<WireDiskState, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self.ide.document(id).expect("exists").disk_state.into())
    }

    /// Keep the buffer over the version on disk the core reported.
    pub fn keep_buffer(&mut self, doc: &str) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        self.ide.keep_buffer_over_disk(id);
        Ok(())
    }

    /// After a poll: `diskChanged` for documents whose state moved.
    pub(crate) fn report_disk_changes(&mut self) {
        let mut changed = Vec::new();
        for (id, seen) in &mut self.disk_seen {
            let Some(doc) = self.ide.document(*id) else {
                continue;
            };
            let state = WireDiskState::from(doc.disk_state);
            if *seen != Some(state) {
                // A document first seen in sync needs no word.
                if seen.is_some() || state != WireDiskState::InSync {
                    changed.push((*id, state));
                }
                *seen = Some(state);
            }
        }
        for (id, state) in changed {
            self.emit(Event::DiskChanged {
                doc: id.as_u64().to_string(),
                state,
            });
        }
    }
}
