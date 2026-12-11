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
    /// An inspected compiled artifact (Phase 3 021): its summary, or one
    /// of its read-only virtual documents labelled with how the text came
    /// to be (original, decompiled, disassembled, generated).
    Artifact {
        artifact: u64,
        document: Option<String>,
    },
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

/// A context source as the host registered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSourceInfo {
    /// The source's id (see [`ContextRequest::source`]).
    pub id: std::borrow::Cow<'static, str>,
    /// Lower is asked first.
    pub priority: u8,
}

/// Ids of the context sources this crate can ask for, with the priority a
/// host without a registry uses (attachments, then nearby code, then
/// related information, then search results).
pub const STANDARD_CONTEXT_SOURCES: [ContextSourceInfo; 12] = [
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.file"),
        priority: 0,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.selection"),
        priority: 1,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.document"),
        priority: 1,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.caret"),
        priority: 1,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.symbol"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.diagnostics"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.projects"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.task_result"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.debugger"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.vcs_changes"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.artifact"),
        priority: 2,
    },
    ContextSourceInfo {
        id: std::borrow::Cow::Borrowed("sorite.context.search"),
        priority: 3,
    },
];

impl ContextRequest {
    /// The id of the registered source that answers this request.
    pub fn source(&self) -> &'static str {
        match self {
            ContextRequest::File { .. } => "sorite.context.file",
            ContextRequest::Selection { .. } => "sorite.context.selection",
            ContextRequest::Document { .. } => "sorite.context.document",
            ContextRequest::Caret { .. } => "sorite.context.caret",
            ContextRequest::SymbolAt { .. } => "sorite.context.symbol",
            ContextRequest::Diagnostics { .. } => "sorite.context.diagnostics",
            ContextRequest::SearchResults => "sorite.context.search",
            ContextRequest::DebugSnapshot => "sorite.context.debugger",
            ContextRequest::GitChanges => "sorite.context.vcs_changes",
            ContextRequest::TaskResult { .. } => "sorite.context.task_result",
            ContextRequest::Projects => "sorite.context.projects",
            ContextRequest::Artifact { .. } => "sorite.context.artifact",
        }
    }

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
            ContextRequest::Artifact { artifact, document } => match document {
                Some(key) => format!("artifact {artifact} document {key}"),
                None => format!("artifact {artifact}"),
            },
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

    /// The registered context sources. Context collection asks only
    /// these, in priority order; a request for any other source is
    /// omitted. A host without a registry offers the standard ones.
    fn context_sources(&self) -> Vec<ContextSourceInfo> {
        STANDARD_CONTEXT_SOURCES.to_vec()
    }

    /// The tools registered for agents, from the host's capability
    /// registry. A host without one offers none.
    fn ai_tools(&self) -> Vec<crate::tools::ToolDef> {
        Vec::new()
    }
}
