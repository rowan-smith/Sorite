//! Diagnostics for the editor and the Problems panel, from the core's
//! language services (`ide_core` keeps them per document, mapped through
//! edits, and per closed file as last published). The owner announces a
//! change with one `diagnosticsChanged` event; the frontend then pulls what
//! it shows. Offsets are UTF-16; answers are bounded.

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
    /// The rule's code; with `source` it names the rule for `inspection`.
    pub code: Option<String>,
    /// Zero-based line and UTF-16 column.
    pub line: u32,
    pub character: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireInspectionLevel {
    Error,
    Warning,
    Info,
    Hint,
    Off,
}

/// A change to the inspection settings. A rule is `source/code`, `code`
/// or `source` of a problem.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireInspectionAction {
    /// Set the rule's level in the active profile (`null`: the server's).
    Level {
        rule: String,
        level: Option<WireInspectionLevel>,
    },
    /// Turn the rule off for files matching `path` (a workspace-relative
    /// glob; empty: every file).
    Suppress { rule: String, path: String },
    /// Choose the active profile (empty: none).
    Profile { name: String },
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
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        let mut left = MAX_PROBLEMS;
        let mut truncated = false;
        let mut files = Vec::new();
        for file in self.ide.problems() {
            if self.ide.owner_root(&file.path).is_none() {
                continue;
            }
            if left == 0 {
                truncated = true;
                break;
            }
            let take = file.problems.len().min(left);
            truncated |= take < file.problems.len();
            left -= take;
            files.push(WireProblemFile {
                path: self.relative_of(&file.path),
                doc: file.open.map(|id| id.as_u64().to_string()),
                problems: file
                    .problems
                    .iter()
                    .take(take)
                    .map(|p| WireProblem {
                        severity: p.severity.into(),
                        message: bounded(&p.message),
                        source: p.source.as_deref().map(bounded),
                        code: p.code.as_deref().map(bounded),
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

    /// Change a rule's level, suppress it for some files or choose the
    /// profile; the editor and the problems list follow at once.
    pub fn inspection(&mut self, action: &WireInspectionAction) -> Result<(), BridgeError> {
        use ide_core::inspections::Level;
        let result = match action {
            WireInspectionAction::Level { rule, level } => {
                let level = level.map(|l| match l {
                    WireInspectionLevel::Error => Level::Error,
                    WireInspectionLevel::Warning => Level::Warning,
                    WireInspectionLevel::Info => Level::Info,
                    WireInspectionLevel::Hint => Level::Hint,
                    WireInspectionLevel::Off => Level::Off,
                });
                self.ide.set_inspection_level(rule, level)
            }
            WireInspectionAction::Suppress { rule, path } => {
                self.ide.suppress_inspection(rule, path)
            }
            WireInspectionAction::Profile { name } => self.ide.set_inspection_profile(name),
        };
        result.map_err(|e| BridgeError::Refused(bounded(&e)))?;
        self.pump();
        Ok(())
    }

    /// A summary of every diagnostic the frontend can see. Tests use it to
    /// check that every change is marked as an invalidation.
    #[cfg(test)]
    pub(crate) fn diagnostics_fingerprint(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // A document without diagnostics shows nothing: opening one is
        // announced by its own events, not by `diagnosticsChanged`.
        for doc in self.ide.documents().filter(|d| !d.diagnostics.is_empty()) {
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
