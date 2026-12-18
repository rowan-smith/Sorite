//! Go to definition, references and code actions, from the core's language
//! services. The core decides what happens: one definition navigates (the
//! frontend hears `navigate` and shows the document, attaching a view to a
//! document the core opened itself), several definitions or references
//! become a location list (`locationsChanged`), and a code action's edit
//! becomes a proposal the user reviews before anything changes
//! (`reviewRequested`; applied with `Ide::apply_reviewed`, bound to the
//! text the review showed). Requests go through `semantic_request`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use ide_core::IdeEvent;
use ide_core::documents::DocumentId;
use ide_core::transaction::{EditProposal, FilePreview};
use serde::{Deserialize, Serialize};

use crate::diagnostics::bounded;
use crate::documents::OpenedDocument;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Location entries returned.
pub const MAX_LOCATIONS: usize = 2000;
/// Files and edits of a review returned (the review applies to what was
/// shown, so larger proposals are refused rather than cut).
pub const MAX_REVIEW_FILES: usize = 200;
pub const MAX_REVIEW_EDITS: usize = 2000;
/// Longest before/after text of one edit sent for review.
pub const MAX_REVIEW_TEXT_BYTES: usize = 16 * 1024;

#[derive(Debug, Default)]
pub(crate) struct NavState {
    locations_seen: u64,
    review: Option<PendingReview>,
}

#[derive(Debug)]
struct PendingReview {
    proposal: EditProposal,
    preview: Vec<FilePreview>,
    /// The proposal's file operations as checked for the review.
    operations: Vec<ide_core::resources::ResourcePreview>,
    /// The agent's proposal: its answer goes back to the run.
    agent: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireLocation {
    /// Workspace-relative, or the file name outside the folder.
    pub path: String,
    pub outside: bool,
    /// Zero-based line and UTF-16 column.
    pub line: u32,
    pub character: u32,
    pub preview: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocationsReply {
    pub title: String,
    /// References (a panel) rather than definitions (a picker).
    pub references: bool,
    pub items: Vec<WireLocation>,
    pub truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireLocationAction {
    /// Go to entry `index` (the list stays open).
    Open {
        index: usize,
    },
    Close,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReviewEdit {
    /// Zero-based first line.
    pub line: usize,
    /// The whole lines touched, before and after.
    pub before: String,
    pub after: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReviewFile {
    pub path: String,
    pub is_new: bool,
    pub edits: Vec<WireReviewEdit>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReview {
    pub title: String,
    pub explanation: String,
    pub evidence: Vec<String>,
    pub files: Vec<WireReviewFile>,
    /// File operations (a rename that moves a file, say) run after the
    /// text edits, in order; accepted or rejected with the whole change.
    pub operations: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ReviewOutcome {
    Applied,
    Cancelled,
    /// Nothing was changed (a file moved on since the review, or the edits
    /// no longer apply).
    Conflicts {
        messages: Vec<String>,
    },
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_REVIEW_TEXT_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_REVIEW_TEXT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

impl Owner {
    /// Forward events a core call returned (or `poll` reported).
    pub(crate) fn handle_ide_events(&mut self, events: Vec<IdeEvent>) {
        for event in events {
            match event {
                IdeEvent::Notice(notice) => self.emit_notice(&notice),
                IdeEvent::Changed => {
                    self.emit(Event::Changed);
                }
                IdeEvent::Saved(id) => {
                    self.emit(Event::Saved {
                        doc: id.as_u64().to_string(),
                        state: self.ide.replica_state(id).map(Into::into),
                    });
                }
                IdeEvent::SaveFailed { id, error } => {
                    self.emit(Event::SaveFailed {
                        doc: id.as_u64().to_string(),
                        message: error.to_string(),
                    });
                }
                IdeEvent::Navigate(id) => self.emit_navigate(id),
                IdeEvent::Review(proposal) => self.start_review(*proposal),
            }
        }
    }

    fn emit_navigate(&mut self, id: DocumentId) {
        let Some(doc) = self.ide.document(id) else {
            return;
        };
        // The core also reports a finished background open; an open the
        // frontend asked for is answered by its reply instead.
        if self.pending_opens.iter().any(|p| p.path == doc.path) {
            return;
        }
        let caret = doc.text.char_to_utf16(doc.selection.head);
        self.emit(Event::Navigate {
            doc: id.as_u64().to_string(),
            line: caret.line,
            character: caret.character,
        });
    }

    pub(crate) fn start_review(&mut self, proposal: EditProposal) {
        self.open_review(proposal, false);
    }

    /// Review the agent's proposal; applying or closing answers the run.
    pub(crate) fn start_agent_review(&mut self, proposal: EditProposal) {
        if !self.open_review(proposal, true) {
            self.ide.ai_mut().agent_review_done(None);
        }
    }

    /// Show a proposal for review; false when it was refused at once.
    fn open_review(&mut self, proposal: EditProposal, agent: bool) -> bool {
        let preview = match self.ide.preview_proposal(&proposal) {
            Ok(preview) => preview,
            Err(conflicts) => {
                let message = conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                self.emit_notice(&ide_core::Notice::Warning(format!(
                    "The change cannot be applied: {message}"
                )));
                return false;
            }
        };
        let operations = match self.ide.preview_proposal_resources(&proposal) {
            Ok(operations) => operations,
            Err(conflicts) => {
                let message = conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                self.emit_notice(&ide_core::Notice::Warning(format!(
                    "The change cannot be applied: {message}"
                )));
                return false;
            }
        };
        if preview.is_empty() && operations.is_empty() {
            self.emit_notice(&ide_core::Notice::Info("Nothing to change".into()));
            return false;
        }
        let edits: usize = preview.iter().map(|f| f.edits.len()).sum();
        if preview.len() > MAX_REVIEW_FILES
            || edits > MAX_REVIEW_EDITS
            || operations.len() > MAX_REVIEW_FILES
        {
            self.emit_notice(&ide_core::Notice::Warning(format!(
                "“{}” changes {} files ({edits} edits), more than can be reviewed here",
                proposal.title,
                preview.len()
            )));
            return false;
        }
        // A newer proposal replaces one not yet answered.
        if let Some(old) = self.nav.review.replace(PendingReview {
            proposal,
            preview,
            operations,
            agent,
        }) && old.agent
        {
            self.ide.ai_mut().agent_review_done(None);
        }
        self.emit(Event::ReviewRequested);
        true
    }

    /// Announce a changed location list (after any job or poll).
    pub(crate) fn check_locations(&mut self) {
        // No list is 0, so a session without one never announces it.
        let fingerprint = self.ide.locations().map_or(0, |list| {
            let mut h = DefaultHasher::new();
            list.title.hash(&mut h);
            list.references.hash(&mut h);
            for item in &list.items {
                item.path.hash(&mut h);
                (item.position.line, item.position.character).hash(&mut h);
            }
            h.finish() | 1
        });
        if fingerprint != self.nav.locations_seen {
            self.nav.locations_seen = fingerprint;
            self.emit(Event::LocationsChanged);
        }
    }

    pub fn locations(&self) -> Option<LocationsReply> {
        let list = self.ide.locations()?;
        Some(LocationsReply {
            title: bounded(&list.title),
            references: list.references,
            truncated: list.items.len() > MAX_LOCATIONS,
            items: list
                .items
                .iter()
                .take(MAX_LOCATIONS)
                .map(|item| WireLocation {
                    path: self.relative_of(&item.path),
                    outside: self.ide.owner_root(&item.path).is_none(),
                    line: item.position.line,
                    character: item.position.character,
                    preview: item.preview.as_deref().map(bounded),
                })
                .collect(),
        })
    }

    pub fn location_action(&mut self, action: &WireLocationAction) -> Result<(), BridgeError> {
        match action {
            WireLocationAction::Open { index } => {
                let len = self.ide.locations().map_or(0, |l| l.items.len());
                if *index >= len {
                    return Err(BridgeError::invalid("no such location"));
                }
                let events = self.ide.open_location(*index);
                self.handle_ide_events(events);
            }
            WireLocationAction::Close => self.ide.close_locations(),
        }
        Ok(())
    }

    /// One more view of a document the core already has open (one it
    /// opened itself to navigate, or one the frontend opened before).
    pub fn attach_document(&mut self, doc: &str) -> Result<OpenedDocument, BridgeError> {
        let id = self.document_id(doc)?;
        let path = self.ide.document(id).expect("exists").path.clone();
        let relative = self.relative_of(&path);
        Ok(self.opened(id, &relative))
    }

    pub fn review_state(&self) -> Option<WireReview> {
        let review = self.nav.review.as_ref()?;
        Some(WireReview {
            title: bounded(&review.proposal.title),
            explanation: bounded(&review.proposal.explanation),
            evidence: review
                .proposal
                .evidence
                .iter()
                .take(50)
                .map(|e| bounded(e))
                .collect(),
            files: review
                .preview
                .iter()
                .map(|f| WireReviewFile {
                    path: self.relative_of(&f.path),
                    is_new: f.is_new,
                    edits: f
                        .edits
                        .iter()
                        .map(|e| WireReviewEdit {
                            line: e.line,
                            before: cut(&e.before),
                            after: cut(&e.after),
                        })
                        .collect(),
                })
                .collect(),
            operations: review
                .operations
                .iter()
                .map(|p| self.describe_op(&p.op))
                .collect(),
        })
    }

    /// Apply the reviewed proposal (all its edits but `rejected`, as
    /// `[file, edit]` indices into the review), or drop it.
    pub fn review_answer(
        &mut self,
        apply: bool,
        rejected: &[(usize, usize)],
    ) -> Result<ReviewOutcome, BridgeError> {
        let review = self
            .nav
            .review
            .take()
            .ok_or_else(|| BridgeError::NotFound("review".into()))?;
        if !apply {
            if review.agent {
                self.ide.ai_mut().agent_review_done(None);
            }
            return Ok(ReviewOutcome::Cancelled);
        }
        if rejected.len() > MAX_REVIEW_EDITS {
            return Err(BridgeError::invalid("too many rejected edits"));
        }
        // Review indices name preview files and their edits; the core's
        // acceptance takes the proposal's change and edit indices.
        let rejected: Vec<(usize, usize)> = rejected
            .iter()
            .filter_map(|&(file, edit)| {
                let f = review.preview.get(file)?;
                Some((f.change, f.edits.get(edit)?.edit))
            })
            .collect();
        let accepted = |change: usize, edit: usize| !rejected.contains(&(change, edit));
        match self.ide.apply_reviewed_with_resources(
            &review.proposal,
            &accepted,
            &review.preview,
            &review.operations,
        ) {
            Ok(_) => {
                self.emit_notice(&ide_core::Notice::Info(format!(
                    "Applied “{}”. Review and save the changed files.",
                    review.proposal.title
                )));
                if review.agent {
                    let files = ide_core::ai_session::AiSession::proposal_files(
                        &self.ide,
                        &review.proposal,
                    );
                    self.ide.ai_mut().agent_review_done(Some(files));
                }
                Ok(ReviewOutcome::Applied)
            }
            Err(conflicts) => {
                if review.agent {
                    self.ide.ai_mut().agent_review_done(None);
                }
                Ok(ReviewOutcome::Conflicts {
                    messages: conflicts.iter().map(|c| bounded(&c.to_string())).collect(),
                })
            }
        }
    }
}
