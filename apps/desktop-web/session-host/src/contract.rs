//! Command arguments of the document bridge, shared by every transport.
//!
//! Each command takes one argument object. With the `ts` feature the types
//! derive TypeScript declarations; the host's contract test writes them to
//! `src/bridge/generated/contract.ts` and fails when the committed file
//! differs (see `docs/docs/architecture/desktop-web.md`, "Typed contract").

use serde::Deserialize;

use crate::documents::WireUpdate;
use crate::editing::WireQuery;
use crate::navigation::WireLocationAction;
use crate::semantics::{WireSemanticAction, WireSemanticRequest};

/// Commands that only need the session generation.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenerationArgs {
    pub generation: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenArgs {
    pub generation: String,
    /// Workspace-relative path.
    pub path: String,
    /// Client request id (1 to 64 bytes), to cancel a slow open.
    #[serde(default)]
    pub request: Option<String>,
}

/// Cancel a running request by its client request id.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelArgs {
    pub generation: String,
    pub request: String,
}

/// Commands on one open document.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocArgs {
    pub generation: String,
    pub doc: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkdownLinkArgs {
    pub generation: String,
    pub doc: String,
    /// The link destination as written (`file.md#anchor`, `#anchor`).
    pub dest: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseArgs {
    pub generation: String,
    pub doc: String,
    /// Close even with unsaved changes (the user confirmed).
    pub force: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncArgs {
    pub generation: String,
    pub doc: String,
    /// Revision the updates were made against (decimal string).
    pub base: String,
    /// Transaction id; a repeat answers `duplicate`.
    pub txn: Option<String>,
    pub updates: Vec<WireUpdate>,
}

/// Undo, redo and save: an operation at a base revision.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RevisionArgs {
    pub generation: String,
    pub doc: String,
    pub base: String,
    pub txn: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeArgs {
    pub generation: String,
    pub doc: String,
    pub txn: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpansArgs {
    pub generation: String,
    pub doc: String,
    pub from_line: usize,
    pub to_line: usize,
}

/// Save As: the text at `base` goes to a new workspace-relative `path`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveAsArgs {
    pub generation: String,
    pub doc: String,
    pub base: String,
    pub txn: Option<String>,
    pub path: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReloadArgs {
    pub generation: String,
    pub doc: String,
    /// Discard unsaved changes (the user confirmed).
    pub force: bool,
}

/// Recover or discard a snapshot from an earlier session.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryArgs {
    pub generation: String,
    pub key: String,
}

/// Run a command the core carries out (see `commands::CORE_EXECUTABLE`).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecuteArgs {
    pub generation: String,
    pub id: String,
    /// The active view's document, for commands that act on one.
    pub doc: Option<String>,
    /// Where it was invoked (selection, Explorer); absent means neither.
    #[serde(default)]
    pub invocation: Option<crate::commands::WireInvocation>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutArgs {
    pub generation: String,
    pub layout: crate::workbench::WireLayout,
}

/// Reopen a folder from the host's recent list, by its place in the list.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecentArgs {
    pub generation: String,
    pub index: usize,
    /// Discard unsaved changes (the user confirmed).
    pub force: bool,
}

/// Find in one document through the core's search.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FindArgs {
    pub generation: String,
    pub doc: String,
    pub query: WireQuery,
}

/// Replace one match (`at`, UTF-16) or every match, against the revision
/// the matches came from.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceArgs {
    pub generation: String,
    pub doc: String,
    pub query: WireQuery,
    pub replacement: String,
    pub revision: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "[number, number] | null"))]
    pub at: Option<(usize, usize)>,
}

/// Ask for completion, hover or signature help at a confirmed revision.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SemanticArgs {
    pub generation: String,
    pub doc: String,
    pub revision: String,
    pub request: WireSemanticRequest,
}

/// Act on the core's completion, hover or signature popup.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SemanticActionArgs {
    pub generation: String,
    pub doc: String,
    pub action: WireSemanticAction,
}

/// Go to an entry of the location list, or close it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocationActionArgs {
    pub generation: String,
    pub action: WireLocationAction,
}

/// Answer the pending review: apply all edits but `rejected` (`[file,
/// edit]` indices into the review), or cancel.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewAnswerArgs {
    pub generation: String,
    pub apply: bool,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "[number, number][]"))]
    pub rejected: Vec<(usize, usize)>,
}

/// Switch theme by id.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeArgs {
    pub generation: String,
    pub id: String,
}

/// Change how an inspection rule is shown (saved to settings.toml).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InspectionArgs {
    pub generation: String,
    pub action: crate::diagnostics::WireInspectionAction,
}

/// Decorations for zero-based lines `[fromLine, toLine)` (at most 1000).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinesArgs {
    pub generation: String,
    pub doc: String,
    pub from_line: usize,
    pub to_line: usize,
}

/// Toggle the breakpoint on a 1-based line.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BreakpointArgs {
    pub generation: String,
    pub doc: String,
    pub line: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsRepoArgs {
    pub generation: String,
    /// A repository id from `vcs_state`.
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsCompareArgs {
    pub generation: String,
    /// Workspace-relative file.
    pub path: String,
    pub left: crate::vcs_diff::WireDiffSide,
    pub right: crate::vcs_diff::WireDiffSide,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsComparisonArgs {
    pub generation: String,
    /// From `vcs_compare`.
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsApplyArgs {
    pub generation: String,
    /// Workspace-relative file.
    pub path: String,
    /// A provider action id from `vcs_file_offer` (`git.stage`).
    pub action: String,
    /// With `selection`: the comparison the lines were chosen in.
    pub comparison: Option<String>,
    pub selection: Option<crate::vcs_diff::WireSelection>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PathArgs {
    pub generation: String,
    /// Workspace-relative, `/`-separated ("" is the folder itself).
    pub path: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateArgs {
    pub generation: String,
    /// The folder to create in ("" is the open folder).
    pub dir: String,
    pub name: String,
    pub folder: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameArgs {
    pub generation: String,
    pub path: String,
    pub name: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteArgs {
    pub generation: String,
    pub path: String,
    /// The user chose to discard unsaved edits of documents inside.
    pub discard: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuickOpenArgs {
    pub generation: String,
    pub query: String,
    pub limit: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SymbolQueryArgs {
    pub generation: String,
    pub query: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenSymbolArgs {
    pub generation: String,
    pub query_generation: u32,
    pub index: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchArgs {
    pub generation: String,
    pub query: crate::editing::WireQuery,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskArgs {
    pub generation: String,
    pub task: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskActionArgs {
    pub generation: String,
    pub action: crate::tasks::WireTaskAction,
    pub doc: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunArgs {
    pub generation: String,
    pub run: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutputArgs {
    pub generation: String,
    pub run: String,
    pub stream: crate::tasks::WireStream,
    pub offset: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskResultArgs {
    pub generation: String,
    pub run: String,
    pub kind: crate::tasks::WireResultKind,
    pub index: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectArgs {
    pub generation: String,
    pub project: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectToolchainArgs {
    pub generation: String,
    pub project: String,
    pub index: Option<usize>,
}

/// Choose the installation of a tool for a project: `index` into the
/// requirement's `candidates`, with the `executable` the page saw there
/// (a stale list is refused); no index forgets the choice.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainSelectArgs {
    pub generation: String,
    pub project: String,
    pub tool: String,
    pub index: Option<usize>,
    pub executable: Option<String>,
}

/// Set the user's override for `tool` (the host asks for the path with
/// its own file picker) or, with `clear`, remove the one set from the
/// Development Environment view.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainOverrideArgs {
    pub generation: String,
    pub tool: String,
    pub clear: bool,
}

/// The environment a task of `project` (none: a custom task) would get.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainEnvironmentArgs {
    pub generation: String,
    pub project: Option<String>,
}

/// A catalogued tool, at `version` (newest when absent).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainPlanArgs {
    pub generation: String,
    pub tool: String,
    pub version: Option<String>,
}

/// Install or repair a catalogued tool; the host confirms natively
/// (naming the download host) unless consent for its source was
/// remembered. `remember`: do not ask again for this source.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainInstallArgs {
    pub generation: String,
    pub tool: String,
    pub version: Option<String>,
    pub repair: bool,
    pub remember: bool,
}

/// Remove a managed installation; the host confirms natively.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainRemoveArgs {
    pub generation: String,
    /// The installation's folder as listed.
    pub folder: String,
}

/// Small changes to managed installations.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WireManagedAction {
    /// Stop a running job (downloads resume next time).
    Cancel { job: u64 },
    /// Forget remembered consent for a source.
    ForgetSource { source: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolchainManageArgs {
    pub generation: String,
    pub action: WireManagedAction,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveTaskArgs {
    pub generation: String,
    pub draft: crate::tasks::WireTaskDraft,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalOpenArgs {
    pub generation: String,
    pub rows: u16,
    pub cols: u16,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalInputArgs {
    pub generation: String,
    pub id: String,
    pub input: crate::terminal::WireTermInput,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalResizeArgs {
    pub generation: String,
    pub id: String,
    pub rows: u16,
    pub cols: u16,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalScrollArgs {
    pub generation: String,
    pub id: String,
    pub lines: i32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugTargetsArgs {
    pub generation: String,
    pub doc: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugStartArgs {
    pub generation: String,
    pub target: crate::debug::WireDebugTarget,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugActionArgs {
    pub generation: String,
    pub action: crate::debug::WireDebugAction,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugFrameArgs {
    pub generation: String,
    pub frame: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugReferenceArgs {
    pub generation: String,
    pub reference: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugExpressionArgs {
    pub generation: String,
    pub expression: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugWatchArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PredictionArgs {
    pub generation: String,
    pub enabled: bool,
    pub language: Option<String>,
    /// For `language`: on, off, or `None` to follow the global setting.
    pub language_value: Option<bool>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiEnabledArgs {
    pub generation: String,
    pub enabled: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAskArgs {
    pub generation: String,
    pub purpose: crate::ai::WirePurpose,
    pub text: String,
    pub doc: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiCommandArgs {
    pub generation: String,
    pub command: crate::ai::WireAiCommand,
    pub doc: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiEditArgs {
    pub generation: String,
    pub instruction: String,
    pub doc: Option<String>,
}

/// A preview the core prepared, by id.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiPreviewArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAttachArgs {
    pub generation: String,
    pub kind: crate::ai::WireAttachKind,
    pub doc: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiIndexArgs {
    pub generation: String,
    pub index: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAgentStartArgs {
    pub generation: String,
    pub objective: String,
    pub accept_unknown_cost: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAgentActionArgs {
    pub generation: String,
    pub action: crate::ai::WireAgentAction,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionToggleArgs {
    pub generation: String,
    pub id: String,
    pub enabled: bool,
}

/// A declarative view's data (`view_data_request`).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewDataArgs {
    pub generation: String,
    pub view: String,
    /// The cursor of a later page.
    pub page: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewArgs {
    pub generation: String,
    pub view: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryPathArgs {
    pub generation: String,
    /// Workspace-relative file.
    pub path: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryEnabledArgs {
    pub generation: String,
    /// A workspace folder: "" for a single folder, else its label.
    pub folder: String,
    pub enabled: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryIdArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryRestoreArgs {
    pub generation: String,
    pub path: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryFolderArgs {
    pub generation: String,
    pub folder: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileOperationArgs {
    pub generation: String,
    /// Shown in the list of recent operations ("Move 3 items", ...).
    pub title: String,
    pub ops: Vec<crate::history::WireResourceOp>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileOperationIdArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsChoicesStartArgs {
    pub generation: String,
    pub target: crate::vcs_ops::WireOperationTarget,
    /// A parameter's source (`git.branches`).
    pub source: String,
    /// Arguments entered so far (a plan's items depend on them).
    pub args: std::collections::BTreeMap<String, String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsChoicesArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsPlanArgs {
    pub generation: String,
    pub target: crate::vcs_ops::WireOperationTarget,
    /// An operation id from `vcs_operations` (`git.commit`).
    pub operation: String,
    pub args: std::collections::BTreeMap<String, String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsRunArgs {
    pub generation: String,
    /// A plan id from `vcs_plan_operation`.
    pub plan: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsCancelRunArgs {
    pub generation: String,
    pub run: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsOpenHistoryArgs {
    pub generation: String,
    /// A repository id from `vcs_state` (its whole history), or
    pub repository: Option<String>,
    /// a workspace-relative file or folder.
    pub path: Option<String>,
    pub is_dir: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsHistoryArgs {
    pub generation: String,
    /// From `vcs_open_history`.
    pub id: String,
    /// The first revision wanted (the page keeps what it has).
    pub from: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsHistoryIdArgs {
    pub generation: String,
    pub id: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsHistoryFilterArgs {
    pub generation: String,
    pub id: String,
    pub filter: crate::vcs_history::WireVcsHistoryFilter,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsRevisionArgs {
    pub generation: String,
    /// A repository id from `vcs_state`.
    pub repository: String,
    pub revision: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsRevisionChangeArgs {
    pub generation: String,
    pub repository: String,
    pub revision: String,
    /// Index into the details' `changes`.
    pub index: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsAnnotateArgs {
    pub generation: String,
    pub doc: String,
    pub on: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsAnnotateRevisionArgs {
    pub generation: String,
    /// Workspace-relative file.
    pub path: String,
    pub revision: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsMergeTakeArgs {
    pub generation: String,
    /// Workspace-relative file.
    pub path: String,
    /// Index of the block in the latest `vcs_merge` reply.
    pub block: u32,
    /// `ours`, `theirs`, `both` or `base`.
    pub take: String,
    /// The `revision` of that reply.
    pub revision: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VcsOpenFolderArgs {
    pub generation: String,
    /// Workspace-relative path the operations were for.
    pub path: String,
    /// The `external` folder of an inspection item.
    pub folder: String,
}
