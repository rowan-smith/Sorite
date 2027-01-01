//! Who changed a line last (P4E-034): what the popup of Git Lens says.

use std::path::PathBuf;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::vcs::history::{AnnotationState, LineOrigin};
use ide_vcs::AnnotatedRevision;

/// The extension that shows it.
pub const EXTENSION: &str = "sorite.git-lens";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineChange {
    Revision {
        repo_root: PathBuf,
        revision: Box<AnnotatedRevision>,
        /// Reviews its message names, as (label, web address).
        reviews: Vec<(String, String)>,
    },
    Uncommitted,
    Unsaved,
    /// Version control is being asked, or the text is newer than its
    /// answer.
    Reading,
    /// There is no answer, and why.
    Unknown(String),
}

/// What is known of 0-based `line` of `doc`.
pub fn line_change(ide: &Ide, doc: DocumentId, line: usize) -> LineChange {
    let known = match ide.last_changes(doc) {
        Some(AnnotationState::Ready(known)) => known,
        Some(AnnotationState::Failed(why)) => return LineChange::Unknown(why.clone()),
        Some(AnnotationState::Loading) | None => return LineChange::Reading,
    };
    if ide.document(doc).map(|d| d.revision().0) != Some(known.revision) {
        return LineChange::Reading;
    }
    match known.lines.get(line) {
        Some(LineOrigin::Revision(r)) => match known.revisions.get(*r as usize) {
            Some(revision) => LineChange::Revision {
                repo_root: known.repo_root.clone(),
                revision: Box::new(revision.clone()),
                reviews: ide.vcs_named_reviews(&known.repo_root, &revision.subject),
            },
            None => LineChange::Unknown("the revision is not in the answer".into()),
        },
        Some(LineOrigin::Uncommitted) => LineChange::Uncommitted,
        Some(LineOrigin::Unsaved) => LineChange::Unsaved,
        // The empty line after the last line break is no line of the file.
        None => LineChange::Unknown("this is the end of the file".into()),
    }
}
