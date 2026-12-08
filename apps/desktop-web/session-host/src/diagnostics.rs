//! Diagnostics for the editor and the Problems panel, from the core's
//! language services (`ide_core` keeps them per document, mapped through
//! edits, and per closed file as last published). The owner announces a
//! change with one `diagnosticsChanged` event; the frontend then pulls what
//! it shows. Offsets are UTF-16; answers are bounded.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use ide_core::documents::Severity;
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Diagnostics returned for one document.
pub const MAX_DOCUMENT_DIAGNOSTICS: usize = 2000;
/// Problems returned for the whole folder.
pub const MAX_PROBLEMS: usize = 5000;
/// Longest message sent (longer ones are cut at a character boundary).
pub const MAX_MESSAGE_BYTES: usize = 4096;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

impl From<Severity> for WireSeverity {
    fn from(s: Severity) -> Self {
        match s {
            Severity::Error => Self::Error,
            Severity::Warning => Self::Warning,
            Severity::Information => Self::Information,
            Severity::Hint => Self::Hint,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireDiagnostic {
    pub from: usize,
    pub to: usize,
    pub severity: WireSeverity,
    pub message: String,
    pub source: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReply {
    /// The core revision the ranges belong to.
    pub revision: String,
    pub items: Vec<WireDiagnostic>,
    pub truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireProblem {
    pub severity: WireSeverity,
    pub message: String,
    pub source: Option<String>,
    /// Zero-based line and UTF-16 column.
    pub line: u32,
    pub character: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireProblemFile {
    /// Workspace-relative path (files outside the folder are left out).
    pub path: String,
    /// The open document, if any.
    pub doc: Option<String>,
    pub problems: Vec<WireProblem>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProblemsReply {
    /// Most severe files first, problems by severity then position.
    pub files: Vec<WireProblemFile>,
    pub truncated: bool,
    /// Files the core did not keep because its own limit was hit.
    pub dropped_files: usize,
}

pub(crate) fn bounded(message: &str) -> String {
    if message.len() <= MAX_MESSAGE_BYTES {
        return message.to_owned();
    }
    let mut end = MAX_MESSAGE_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &message[..end])
}

impl Owner {
    pub fn document_diagnostics(&self, doc: &str) -> Result<DiagnosticsReply, BridgeError> {
        let id = self.document_id(doc)?;
        let document = self.ide.document(id).expect("exists");
        let text = &document.text;
        Ok(DiagnosticsReply {
            revision: text.revision().0.to_string(),
            truncated: document.diagnostics.len() > MAX_DOCUMENT_DIAGNOSTICS,
            items: document
                .diagnostics
                .iter()
                .take(MAX_DOCUMENT_DIAGNOSTICS)
                .map(|d| WireDiagnostic {
                    from: text.char_to_utf16_offset(d.range.start),
                    to: text.char_to_utf16_offset(d.range.end),
                    severity: d.severity.into(),
                    message: bounded(&d.message),
                    source: d.source.as_deref().map(bounded),
                })
                .collect(),
        })
    }

    pub fn problems(&self) -> Result<ProblemsReply, BridgeError> {
        let root = self
            .ide
            .workspace()
            .ok_or(BridgeError::NoWorkspace)?
            .root()
            .to_path_buf();
        let mut left = MAX_PROBLEMS;
        let mut truncated = false;
        let mut files = Vec::new();
        for file in self.ide.problems() {
            let Ok(relative) = file.path.strip_prefix(&root) else {
                continue;
            };
            if left == 0 {
                truncated = true;
                break;
            }
            let take = file.problems.len().min(left);
            truncated |= take < file.problems.len();
            left -= take;
            files.push(WireProblemFile {
                path: relative.to_string_lossy().replace('\\', "/"),
                doc: file.open.map(|id| id.as_u64().to_string()),
                problems: file
                    .problems
                    .iter()
                    .take(take)
                    .map(|p| WireProblem {
                        severity: p.severity.into(),
                        message: bounded(&p.message),
                        source: p.source.as_deref().map(bounded),
                        line: p.position.line,
                        character: p.position.character,
                    })
                    .collect(),
            });
        }
        Ok(ProblemsReply {
            files,
            truncated,
            dropped_files: self.ide.problems_dropped(),
        })
    }

    /// A cheap summary of every diagnostic the frontend can see, to tell
    /// whether `diagnosticsChanged` is due.
    pub(crate) fn diagnostics_fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for doc in self.ide.documents() {
            doc.id.as_u64().hash(&mut h);
            doc.diagnostics.len().hash(&mut h);
            for d in &doc.diagnostics {
                (d.range.start, d.range.end, d.severity.rank()).hash(&mut h);
                d.message.hash(&mut h);
            }
        }
        for file in self.ide.problems() {
            if file.open.is_none() {
                file.path.hash(&mut h);
                file.problems.len().hash(&mut h);
            }
        }
        h.finish()
    }
}
