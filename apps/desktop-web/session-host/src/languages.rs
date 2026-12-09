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
    /// The schema a structured file (JSON, YAML, TOML) is checked with.
    pub schema: Option<WireSchemaStatus>,
}

/// A Markdown preview: inert HTML the core wrote (no script, no remote
/// content; links carry `data-href`, blocks `data-src` char offsets).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireMarkdownPreview {
    pub revision: String,
    pub html: String,
    /// Only the start of a very large file is shown.
    pub truncated: bool,
}

/// A structured file's schema and why it applies.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireSchemaStatus {
    /// Built-in schema name, URL or path.
    pub name: String,
    /// Why it applies ("built in for `Cargo.toml`", "referenced by the file").
    pub provenance: String,
    /// Why it is not used (not downloaded, outside the workspace, invalid).
    pub problem: Option<String>,
    /// A URL that `schema_download` can fetch (after a native confirmation).
    pub downloadable: Option<String>,
    pub downloading: bool,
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
            schema: self.ide.schema_status(id).map(|s| WireSchemaStatus {
                name: s.name,
                provenance: s.provenance,
                problem: s.problem,
                downloadable: s.downloadable,
                downloading: s.downloading,
            }),
        }
    }

    /// The URL `schema_download` would fetch for `doc`, for the host's
    /// confirmation dialog (`None`: nothing to download).
    pub fn schema_download_url(&self, doc: &str) -> Result<Option<String>, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self.ide.schema_status(id).and_then(|s| s.downloadable))
    }

    /// Download the document's schema. `confirmed` comes from the host's
    /// native dialog only; the page cannot set it.
    pub fn schema_download(&mut self, doc: &str, confirmed: bool) -> Result<String, BridgeError> {
        let id = self.document_id(doc)?;
        let url = self
            .ide
            .download_schema(id, confirmed)
            .map_err(BridgeError::Refused)?;
        self.report_language_changes();
        Ok(url)
    }

    /// The preview of a Markdown document (`None` for other documents).
    pub fn markdown_preview(&self, doc: &str) -> Result<Option<WireMarkdownPreview>, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self
            .ide
            .markdown_preview(id)
            .map(|(revision, p)| WireMarkdownPreview {
                revision: revision.to_string(),
                html: p.html,
                truncated: p.truncated,
            }))
    }

    /// Follow a link of a Markdown document (from its preview): a heading
    /// of the document, or a file inside the workspace folder. Web links
    /// are refused.
    pub fn markdown_follow_link(&mut self, doc: &str, dest: &str) -> Result<(), BridgeError> {
        if dest.len() > 4096 {
            return Err(BridgeError::invalid("link destination"));
        }
        let id = self.document_id(doc)?;
        let events = self
            .ide
            .follow_markdown_link(id, dest)
            .map_err(BridgeError::Refused)?;
        self.handle_ide_events(events);
        Ok(())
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
