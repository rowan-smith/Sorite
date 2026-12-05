//! What the AI subsystem may ask of its host (the editor core).
//!
//! The host owns documents, files and permissions. The AI side receives
//! plain data: no file handles, paths it can open, or process handles. The
//! host decides, at every call, whether the workspace currently allows
//! sharing.

use std::path::PathBuf;

use crate::permission::WorkspaceScope;

/// A piece of context the user asked to share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextRequest {
    /// The current selection of an open document.
    Selection { document: u64 },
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
