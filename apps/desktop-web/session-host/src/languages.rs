//! Language status for the status bar: the document's language, whether
//! it is parsed, and the state of its language server. Servers start
//! lazily (the first document that needs one, in a trusted folder) and
//! stop after the core's idle grace once no document needs them; the
//! owner announces each change for an open document as `languageChanged`
//! and the page pulls the status.

use ide_core::SemanticStatus;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use serde::Serialize;

use crate::diagnostics::bounded;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireService {
    /// The language has no configured server.
    NoServer,
    /// The active profile turns the server off.
    Disabled {
        server: String,
    },
    /// The folder is not trusted; servers may run workspace code.
    Restricted {
        server: String,
    },
    /// The file is outside the open folder.
    Outside,
    Starting {
        server: String,
    },
    Running {
        server: String,
    },
    Stopping {
        server: String,
    },
    /// Not running: not needed yet, or stopped after the idle grace.
    Stopped {
        server: String,
    },
    /// Crashed; restarts if documents still need it.
    Crashed {
        server: String,
        message: String,
    },
    /// Will not restart by itself.
    Failed {
        server: String,
        message: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireLanguageStatus {
    pub language: String,
    /// A grammar parses the document.
    pub parsed: bool,
    /// The language has a grammar but the document is too large for it.
    pub syntax_too_large: bool,
    pub service: WireService,
}

impl From<SemanticStatus> for WireService {
    fn from(s: SemanticStatus) -> Self {
        match s {
            SemanticStatus::NoServer => Self::NoServer,
            SemanticStatus::DisabledByProfile { server } => Self::Disabled { server },
            SemanticStatus::RestrictedWorkspace { server } => Self::Restricted { server },
            SemanticStatus::OutsideWorkspace => Self::Outside,
            SemanticStatus::Service { server, state, .. } => match state {
                ServiceState::Starting => Self::Starting { server },
                ServiceState::Running => Self::Running { server },
                ServiceState::Stopping => Self::Stopping { server },
                ServiceState::Stopped => Self::Stopped { server },
                ServiceState::Crashed { message } => Self::Crashed {
                    server,
                    message: bounded(&message),
                },
                ServiceState::Failed { message } => Self::Failed {
                    server,
                    message: bounded(&message),
                },
            },
        }
    }
}

impl Owner {
    pub fn language_status(&self, doc: &str) -> Result<WireLanguageStatus, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self.status_of(id))
    }

    pub(crate) fn status_of(&self, id: DocumentId) -> WireLanguageStatus {
        let s = self.ide.language_status(id);
        WireLanguageStatus {
            language: s.language,
            parsed: s.grammar.is_some(),
            syntax_too_large: s.syntax_too_large,
            service: s.semantic.into(),
        }
    }

    /// After a poll: `languageChanged` for open documents whose status moved.
    pub(crate) fn report_language_changes(&mut self) {
        let mut changed = Vec::new();
        let ids: Vec<DocumentId> = self.language_seen.keys().copied().collect();
        for id in ids {
            if self.ide.document(id).is_none() {
                continue;
            }
            let status = self.status_of(id);
            if self.language_seen.get(&id) != Some(&status) {
                self.language_seen.insert(id, status);
                changed.push(id);
            }
        }
        for id in changed {
            self.emit(Event::LanguageChanged {
                doc: id.as_u64().to_string(),
            });
        }
    }
}
