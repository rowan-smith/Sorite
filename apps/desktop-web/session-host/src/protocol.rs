//! Wire types shared with `src/bridge/protocol.ts`. Field names are
//! camelCase; ids and revisions are decimal strings so JavaScript never
//! rounds a 64-bit value.

use serde::Serialize;

/// Structured error returned by every command.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum BridgeError {
    /// The request named a previous session generation (frontend reload or
    /// host restart): reinitialise.
    #[error("stale session generation")]
    StaleSession,
    /// The owner's queue is full; retry later.
    #[error("session busy")]
    Busy,
    /// The session thread has stopped.
    #[error("session ended")]
    SessionEnded,
    #[error("no workspace open")]
    NoWorkspace,
    #[error("not found: {0}")]
    NotFound(String),
    /// Malformed or out-of-bounds input.
    #[error("invalid request: {0}")]
    Invalid(String),
    /// The core refused the operation.
    #[error("refused: {0}")]
    Refused(String),
    /// The client cancelled the request (`cancel_request`) before it finished.
    #[error("cancelled")]
    Cancelled,
}

impl BridgeError {
    pub fn invalid(reason: impl Into<String>) -> Self {
        Self::Invalid(reason.into())
    }
}

/// Events pushed to the frontend over the subscription channel.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    /// Diagnostics, syntax or service state changed somewhere.
    Changed,
    /// A document's text moved on the backend without a sync from this
    /// frontend (reload, background work). The frontend pulls the changes.
    DocumentChanged {
        doc: String,
        revision: String,
    },
    /// An asynchronous save finished; `state.dirty` says whether edits
    /// arrived after the saved revision.
    Saved {
        doc: String,
        state: Option<crate::documents::WireState>,
    },
    SaveFailed {
        doc: String,
        message: String,
    },
    /// Save As moved a document to `path` (workspace relative).
    DocumentRenamed {
        doc: String,
        path: String,
        language: String,
    },
    /// The core closed a document (its file or folder was deleted).
    DocumentClosed {
        doc: String,
    },
    /// The explorer tree changed: re-read the folders shown.
    ExplorerChanged,
    /// Local history or the recent file operations changed: re-read what
    /// the history panel shows.
    HistoryChanged,
    /// The core's list of views, activities or status items changed:
    /// read `presentation` again.
    PresentationChanged,
    /// A declarative view's data: the answer arrived (`stale: false`, read
    /// `view_data`), or it is out of date (`stale: true`, ask again if the
    /// view is still shown).
    ViewDataChanged {
        view: String,
        stale: bool,
    },
    /// Repositories or their status changed: re-read the version control
    /// state (explorer badges follow with `explorerChanged`).
    VcsChanged,
    /// A newer toolchain snapshot (or discovery state): re-read
    /// `toolchain_list` if shown.
    ToolchainsChanged,
    /// Managed installations, their jobs or remembered consent changed:
    /// re-read `toolchain_managed` if shown.
    ManagedToolchainsChanged,
    /// Comparisons or documents' change marks were read again: pull
    /// `vcs_comparison` and `vcs_document_changes` for those shown.
    VcsDiffChanged {
        comparisons: Vec<String>,
        documents: Vec<String>,
    },
    /// Operation runs or argument values changed: re-read
    /// `vcs_operation_runs` and pending `vcs_choices`.
    VcsOperationsChanged,
    /// History views, document annotations, revision annotations or
    /// revision details (`details`) changed: re-read those shown.
    VcsHistoryChanged {
        views: Vec<String>,
        documents: Vec<String>,
        annotations: Vec<String>,
        details: bool,
    },
    /// The merge editor of these files changed (sides loaded, blocks
    /// edited, resolved or closed): re-read `vcs_merge`.
    VcsMergeChanged {
        paths: Vec<String>,
    },
    /// A document's file changed, vanished or was replaced on disk, or
    /// that was resolved.
    DiskChanged {
        doc: String,
        state: crate::disk::WireDiskState,
    },
    /// A document's language status (parsing, its server's state) changed.
    LanguageChanged {
        doc: String,
    },
    /// Project discovery, the task list, a run's state, results or output
    /// changed: re-read what the tasks panel shows.
    TasksChanged,
    /// The debugger's state, an opened variable, the prediction or the
    /// debug targets changed: re-read what the Debug panel shows.
    DebugChanged,
    /// The AI chat, preview, inline suggestion or agent changed.
    AiChanged,
    /// A terminal opened, closed or exited.
    TerminalsChanged,
    /// A terminal's screen may have changed: re-read it.
    TerminalChanged {
        id: String,
    },
    /// Find-in-files results or the quick-open file list changed.
    SearchChanged,
    /// Trust or sharing of the open folder changed.
    PermissionsChanged {
        workspace: crate::owner::WorkspaceInfo,
    },
    /// Folders were added to, removed from or reordered in the workspace:
    /// re-read the explorer's top level. Documents only a removed folder
    /// owned were closed (`documentClosed`).
    RootsChanged {
        workspace: crate::owner::WorkspaceInfo,
    },
    /// Another folder was opened: every document of the old one is closed.
    WorkspaceChanged {
        workspace: crate::owner::WorkspaceInfo,
    },
    Notice {
        level: NoticeLevel,
        text: String,
    },
    /// Window close requested: flush and call `quit`.
    CloseRequested,
    /// Diagnostics changed somewhere: pull `document_diagnostics` for open
    /// documents and `problems` for the panel.
    DiagnosticsChanged,
    /// Completion, hover or signature help changed: pull `semantic_state`
    /// for the document.
    SemanticChanged {
        doc: String,
    },
    /// Show `doc` with the caret at the zero-based line and UTF-16 column
    /// (go to definition, a chosen location). A document the frontend
    /// does not show yet is attached with `attach_document`.
    Navigate {
        doc: String,
        line: u32,
        character: u32,
    },
    /// The definition or reference list changed: pull `locations`.
    LocationsChanged,
    /// A change waits for review: pull `review_state`.
    ReviewRequested,
    /// The theme changed: pull `appearance`.
    AppearanceChanged,
    /// A document's breakpoints changed: pull `breakpoints`.
    BreakpointsChanged {
        doc: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}
