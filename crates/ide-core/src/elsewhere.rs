//! Documents whose file is in another place (P4-039A, ADR 0117), such as a
//! folder of a WSL distribution. Experimental, in no product build.
//!
//! The text the person edits is here, with its undo and its recovery copy,
//! and nothing on the way of a key press asks the other place. To the core
//! such a document is one without a file: nothing here reads, watches,
//! saves, runs or analyses it. Who holds the connection
//! (`ide-remote`) reads the edits from the change feed and says here what
//! became of the file.

use std::path::PathBuf;

use ide_text::{Document, Edit, EditGroupHint, Revision, SaveMarker};

use super::{DocumentId, Ide};
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic};

impl Ide {
    /// A document that is `text` in the file `name` elsewhere. The name
    /// gives it its language and its title and is never opened here.
    pub fn open_elsewhere(&mut self, name: PathBuf, text: &str) -> DocumentId {
        let id = self.insert_document(name, Document::from_text(text), None);
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.untitled = true;
        }
        id
    }

    /// Whether `id` is still a document without a file here: Save As gives
    /// it one, and then it has left the other place.
    pub fn is_elsewhere(&self, id: DocumentId) -> bool {
        self.documents.get(&id).is_some_and(|d| d.untitled)
    }

    /// Its text is on its way to the file. The marker says which text.
    pub fn elsewhere_saving(&mut self, id: DocumentId) -> Option<(SaveMarker, Revision)> {
        let doc = self.documents.get_mut(&id)?;
        Some((doc.text.begin_save(), doc.revision()))
    }

    /// The text of `marker` is in the file; later edits stay unsaved.
    pub fn elsewhere_saved(&mut self, id: DocumentId, marker: SaveMarker) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.text.finish_save(marker);
        }
    }

    /// The file's text replaces what is here, and counts as saved. Unlike a
    /// reload it is an edit: undo brings back what was here.
    pub fn elsewhere_replaced(&mut self, id: DocumentId, text: &str) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let fresh = Document::from_text(text);
        let before = doc.selection;
        let after = before.clamped(fresh.len_chars());
        let all = Edit::replace(0..doc.text.len_chars(), fresh.text());
        doc.text.break_undo_group();
        let Ok(changes) = doc
            .text
            .apply(vec![all], before, after, EditGroupHint::Standalone)
        else {
            return;
        };
        let marker = doc.text.begin_save();
        doc.text.finish_save(marker);
        doc.selection = after;
        doc.diagnostics.clear();
        doc.diagnostics_freshness = DiagnosticsFreshness::None;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        self.after_changes(id, &changes);
    }

    /// What the other place's language server says of the text as it is now
    /// here. The next edit clears it until there is a new answer.
    pub fn elsewhere_problems(&mut self, id: DocumentId, problems: Vec<DocumentDiagnostic>) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let end = doc.text.len_chars();
        doc.diagnostics = problems
            .into_iter()
            .filter(|p| p.range.start <= p.range.end && p.range.end <= end)
            .collect();
        doc.diagnostics_freshness = DiagnosticsFreshness::Unversioned;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
    }
}
