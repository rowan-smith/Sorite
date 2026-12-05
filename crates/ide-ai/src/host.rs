//! What the AI subsystem may ask of its host (the editor core).
//!
//! The host owns documents, files and permissions. The AI side receives
//! plain data: no file handles, paths it can open, or process handles. The
//! host decides, at every call, whether the workspace currently allows
//! sharing.

use std::path::PathBuf;

use crate::permission::WorkspaceScope;

/// A piece of context the user asked to share. Each is a typed call to
/// something the host already has; nothing here builds an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextRequest {
    /// A file the user attached. The host resolves it inside the
    /// workspace (canonical path, no symlink escape) and refuses ignored
    /// and secret files.
    File { path: PathBuf },
    /// The current selection of an open document.
    Selection { document: u64 },
    /// Lines of an open document around a line (1-based), or its start.
    Document {
        document: u64,
        around_line: Option<u32>,
    },
    /// The definition enclosing a line of an open document (function,
    /// method, class), found with the syntax tree.
    SymbolAt { document: u64, line: u32 },
    /// Lines around the caret of an open document, with
    /// [`crate::inline::CURSOR_MARKER`] at the caret (char offset), for
    /// inline suggestions.
    Caret { document: u64, offset: usize },
    /// Current diagnostics, for one open document or the whole folder.
    Diagnostics { document: Option<u64> },
    /// The results of the last Find in Files, bounded.
    SearchResults,
    /// The paused debugger's stack and observed values. Needs its own
    /// consent ([`crate::permission::Operation::ShareDebuggerState`]).
    DebugSnapshot,
    /// Uncommitted changes, where the host has version control support.
    GitChanges,
    /// The structured result of a task run (problems, test results and the
    /// end of its output), read-only and redacted.
    TaskResult { run: u64 },
    /// The discovered project graph: projects, their targets (including
    /// test targets) and the tasks the providers offer. Names only; no
    /// file contents.
    Projects,
}

/// Context returned by the host, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextItem {
    /// File name shown to the model (no directories).
    pub file_name: Option<String>,
    /// Full path, kept on the host side for permission checks only.
    pub path: Option<PathBuf>,
    pub language: String,
    pub text: String,
    pub revision: u64,
    /// 1-based inclusive line range within the file, if a part of one.
    pub lines: Option<(u32, u32)>,
}

impl ContextRequest {
    /// Short human description, for previews and omission notes.
    pub fn describe(&self) -> String {
        match self {
            ContextRequest::File { path } => format!(
                "file {}",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned()
                )
            ),
            ContextRequest::Selection { .. } => "the selection".into(),
            ContextRequest::Document {
                around_line: Some(line),
                ..
            } => {
                format!("code around line {line}")
            }
            ContextRequest::Document { .. } => "the current document".into(),
            ContextRequest::SymbolAt { line, .. } => format!("the definition around line {line}"),
            ContextRequest::Diagnostics { document: Some(_) } => "the document's problems".into(),
            ContextRequest::Diagnostics { document: None } => "the folder's problems".into(),
            ContextRequest::SearchResults => "search results".into(),
            ContextRequest::Caret { .. } => "code around the caret".into(),
            ContextRequest::DebugSnapshot => "debugger state".into(),
            ContextRequest::GitChanges => "uncommitted changes".into(),
            ContextRequest::TaskResult { run } => format!("task run {run}"),
            ContextRequest::Projects => "the project graph".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    #[error("no workspace is open")]
    NoWorkspace,
    #[error("sharing with AI is not allowed here: {0}")]
    Denied(String),
    #[error("{0}")]
    Unavailable(String),
}

/// Implemented by the editor core.
pub trait AiHost {
    /// The open workspace and its permission epoch.
    fn ai_scope(&self) -> Option<WorkspaceScope>;

    /// Whether the workspace currently allows sending content to AI
    /// providers. Checked when preparing, when sending and while a
    /// response is arriving.
    fn sharing_allowed(&self) -> Result<(), HostError>;

    /// Read context for a request.
    fn ai_context(&self, request: &ContextRequest) -> Result<ContextItem, HostError>;
}
