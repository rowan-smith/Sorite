//! The app's command contract: every command the WebView may send, its one
//! argument object and its reply.
//!
//! [`COMMANDS`] lists them; tests check that the invoke handler and
//! `build.rs` register exactly these (plus `subscribe`, the event channel),
//! and render the list, plus every wire type, as TypeScript into
//! `src/bridge/generated/contract.ts`. The test fails when the committed
//! file differs, so the frontend's types cannot drift from the host's.
//! Regenerate with `UPDATE_CONTRACT=1 cargo test contract`.
//! Document command arguments live in the shared session host
//! (`sorite_session_host::contract`), since every transport uses them.

use serde::Deserialize;

/// The generated TypeScript contract this binary was built with.
const GENERATED_TS: &str = include_str!("../../src/bridge/generated/contract.ts");
/// The line that ends the generated file and carries its digest.
const DIGEST_MARKER: &str = "export const CONTRACT_DIGEST = ";

/// FNV-1a over the generated contract (without its digest line): a page
/// bundled from another contract sees a different value in `hello` and
/// refuses to run, instead of calling commands whose shapes differ.
pub fn contract_digest() -> String {
    digest_of(GENERATED_TS)
}

fn digest_of(file: &str) -> String {
    let body = file.rfind(DIGEST_MARKER).map_or(file, |end| &file[..end]);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in body.replace("\r\n", "\n").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// `hello` takes no arguments; unknown fields are refused like everywhere.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HelloArgs {}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerfMarkArgs {
    pub name: String,
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RendererReportArgs {
    /// WebGL's unmasked renderer string.
    pub renderer: String,
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelftestReportArgs {
    #[cfg_attr(all(test, contract_types), ts(type = "unknown"))]
    pub report: serde_json::Value,
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuitArgs {
    pub generation: String,
    /// Quit even with unsaved changes (the user confirmed).
    pub force: bool,
    /// Save every unsaved document first; quit only if all saves succeed.
    pub save_all: bool,
}

/// Open another folder (chosen natively by the host).
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SwitchWorkspaceArgs {
    pub generation: String,
    /// Discard unsaved changes (the user confirmed).
    pub force: bool,
}

/// Grant or revoke a permission of the open folder. A grant is confirmed
/// by the user in a native dialog first.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionArgs {
    pub generation: String,
    pub permission: crate::owner::WorkspacePermission,
    pub granted: bool,
}

/// A folder of the workspace, by its id.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RootArgs {
    pub generation: String,
    pub root: String,
}

/// Move a folder of the workspace to `index` (clamped).
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveRootArgs {
    pub generation: String,
    pub root: String,
    pub index: u32,
}

/// Grant or revoke a permission of one folder of the workspace. A grant
/// is confirmed by the user in a native dialog first.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RootPermissionArgs {
    pub generation: String,
    pub root: String,
    pub permission: crate::owner::WorkspacePermission,
    pub granted: bool,
}

/// Declares the command table once: names for the handler check, and (in
/// tests) the TypeScript `Commands` map.
macro_rules! commands {
    ($($name:ident: $args:ty => $reply:ty;)*) => {
        /// Every command the WebView may send, in registration order.
        pub const COMMANDS: &[&str] = &[$(stringify!($name)),*];

        #[cfg(all(test, contract_types))]
        pub(crate) fn typescript_commands(cfg: &ts_rs::Config) -> String {
            use ts_rs::TS;
            let mut out = String::from(
                "/** Every command the frontend may send, with its arguments and reply. */\nexport interface Commands {\n",
            );
            $(
                out.push_str(&format!(
                    "  {}: {{ args: {}; reply: {} }};\n",
                    stringify!($name),
                    <$args as TS>::name(cfg),
                    <$reply as TS>::name(cfg),
                ));
            )*
            out.push_str("}\n");
            out
        }
    };
}

// Reply and argument types named in the table; only the TypeScript
// rendering (tests) reads them.
#[cfg(all(test, contract_types))]
use crate::app::{CancelReply, HelloReply, QuitReply, RendererReply};
#[cfg(all(test, contract_types))]
use crate::documents::{
    Digest, OpenedDocument, Snapshot, SpansReply, SyncReply, TxnProbe, WireState,
};
#[cfg(all(test, contract_types))]
use sorite_session_host::contract::{
    AiAgentActionArgs, AiAgentStartArgs, AiAskArgs, AiAttachArgs, AiCommandArgs, AiEditArgs,
    AiEnabledArgs, AiIndexArgs, AiPreviewArgs, BreakpointArgs, CancelArgs, CloseArgs, CreateArgs,
    DebugActionArgs, DebugExpressionArgs, DebugFrameArgs, DebugReferenceArgs, DebugStartArgs,
    DebugTargetsArgs, DebugWatchArgs, DeleteArgs, DocArgs, ExecuteArgs, ExtensionToggleArgs,
    FileOperationArgs, FileOperationIdArgs, FindArgs, GenerationArgs, HistoryEnabledArgs,
    HistoryFolderArgs, HistoryIdArgs, HistoryPathArgs, HistoryRestoreArgs, InspectionArgs,
    LayoutArgs, LinesArgs, LocationActionArgs, MarkdownLinkArgs, OpenArgs, OpenSymbolArgs,
    PathArgs, PredictionArgs, ProbeArgs, ProjectArgs, QuickOpenArgs, RecentArgs, RecoveryArgs,
    ReloadArgs, RenameArgs, ReplaceArgs, ReviewAnswerArgs, RevisionArgs, RunArgs, SaveAsArgs,
    SaveTaskArgs, SearchArgs, SelectToolchainArgs, SemanticActionArgs, SemanticArgs, SpansArgs,
    SymbolQueryArgs, SyncArgs, TaskActionArgs, TaskArgs, TaskOutputArgs, TaskResultArgs,
    TerminalArgs, TerminalInputArgs, TerminalOpenArgs, TerminalResizeArgs, TerminalScrollArgs,
    ThemeArgs, ToolchainEnvironmentArgs, ToolchainInstallArgs, ToolchainManageArgs,
    ToolchainOverrideArgs, ToolchainPlanArgs, ToolchainRemoveArgs, ToolchainSelectArgs,
    VcsAnnotateArgs, VcsAnnotateRevisionArgs, VcsApplyArgs, VcsCancelRunArgs, VcsChoicesArgs,
    VcsChoicesStartArgs, VcsCompareArgs, VcsComparisonArgs, VcsHistoryArgs, VcsHistoryFilterArgs,
    VcsHistoryIdArgs, VcsMergeTakeArgs, VcsOpenFolderArgs, VcsOpenHistoryArgs, VcsPlanArgs,
    VcsRepoArgs, VcsRevisionArgs, VcsRevisionChangeArgs, VcsRunArgs, ViewArgs, ViewDataArgs,
};

commands! {
    hello: HelloArgs => HelloReply;
    list_files: GenerationArgs => Vec<String>;
    open_document: OpenArgs => OpenedDocument;
    cancel_request: CancelArgs => CancelReply;
    close_document: CloseArgs => ();
    save_document_as: SaveAsArgs => SyncReply;
    reload_document: ReloadArgs => ();
    switch_workspace: SwitchWorkspaceArgs => crate::owner::WorkspaceSwitch;
    list_recoverable: GenerationArgs => Vec<crate::documents::RecoverableBuffer>;
    recover_document: RecoveryArgs => OpenedDocument;
    discard_recovery: RecoveryArgs => ();
    set_workspace_permission: PermissionArgs => crate::app::PermissionReply;
    add_workspace_folder: GenerationArgs => crate::roots::RootsReply;
    remove_workspace_folder: RootArgs => crate::roots::RootsReply;
    move_workspace_folder: MoveRootArgs => crate::roots::RootsReply;
    open_workspace_file: SwitchWorkspaceArgs => crate::roots::RootsReply;
    save_workspace_file: GenerationArgs => crate::roots::RootsReply;
    set_root_permission: RootPermissionArgs => crate::app::PermissionReply;
    list_commands: GenerationArgs => Vec<sorite_session_host::commands::CommandInfo>;
    execute_command: ExecuteArgs => sorite_session_host::commands::CommandRun;
    workbench_state: GenerationArgs => sorite_session_host::workbench::WorkbenchInfo;
    save_layout: LayoutArgs => sorite_session_host::workbench::WireLayout;
    open_recent: RecentArgs => crate::owner::WorkspaceSwitch;
    sync_document: SyncArgs => SyncReply;
    undo: RevisionArgs => SyncReply;
    redo: RevisionArgs => SyncReply;
    save_document: RevisionArgs => SyncReply;
    document_state: DocArgs => WireState;
    document_digest: DocArgs => Digest;
    document_diagnostics: DocArgs => sorite_session_host::diagnostics::DiagnosticsReply;
    problems: GenerationArgs => sorite_session_host::diagnostics::ProblemsReply;
    find_in_document: FindArgs => sorite_session_host::editing::FindReply;
    replace_in_document: ReplaceArgs => sorite_session_host::editing::ReplaceReply;
    compare_with_disk: DocArgs => sorite_session_host::editing::CompareReply;
    appearance: GenerationArgs => sorite_session_host::appearance::Appearance;
    set_theme: ThemeArgs => sorite_session_host::appearance::Appearance;
    document_decorations: LinesArgs => sorite_session_host::appearance::DecorationsReply;
    breakpoints: DocArgs => Vec<u32>;
    toggle_breakpoint: BreakpointArgs => bool;
    semantic_request: SemanticArgs => sorite_session_host::semantics::SemanticReply;
    semantic_action: SemanticActionArgs => ();
    semantic_state: DocArgs => sorite_session_host::semantics::SemanticState;
    semantic_outline: DocArgs => Option<sorite_session_host::semantics::WireOutline>;
    semantic_templates: DocArgs => Vec<sorite_session_host::semantics::WireTemplate>;
    inspection: InspectionArgs => ();
    semantic_tokens: LinesArgs => Option<sorite_session_host::semantics::WireTokens>;
    locations: GenerationArgs => Option<sorite_session_host::navigation::LocationsReply>;
    location_action: LocationActionArgs => ();
    attach_document: DocArgs => OpenedDocument;
    review_state: GenerationArgs => Option<sorite_session_host::navigation::WireReview>;
    review_answer: ReviewAnswerArgs => sorite_session_host::navigation::ReviewOutcome;
    extensions_state: GenerationArgs => sorite_session_host::extensions::ExtensionsReply;
    set_extension_enabled: ExtensionToggleArgs => ();
    ai_state: GenerationArgs => sorite_session_host::ai::AiStateReply;
    ai_set_enabled: AiEnabledArgs => ();
    ai_ask: AiAskArgs => sorite_session_host::ai::AiStart;
    ai_command: AiCommandArgs => sorite_session_host::ai::AiStart;
    ai_edit_selection: AiEditArgs => sorite_session_host::ai::AiStart;
    ai_send: AiPreviewArgs => bool;
    ai_dismiss: AiPreviewArgs => ();
    ai_cancel: GenerationArgs => ();
    ai_retry: GenerationArgs => sorite_session_host::ai::AiStart;
    ai_clear: GenerationArgs => ();
    ai_attach: AiAttachArgs => ();
    ai_attach_file: PathArgs => ();
    ai_remove_attachment: AiIndexArgs => ();
    ai_inline_request: DocArgs => sorite_session_host::ai::InlineReply;
    ai_allow_inline: GenerationArgs => bool;
    ai_stop_inline: GenerationArgs => ();
    ai_ghost: DocArgs => Option<sorite_session_host::ai::WireGhost>;
    ai_accept_ghost: DocArgs => bool;
    ai_dismiss_ghost: GenerationArgs => ();
    ai_allow_debugger: GenerationArgs => bool;
    ai_stop_debugger: GenerationArgs => ();
    ai_agent_start: AiAgentStartArgs => ();
    ai_agent_approve: GenerationArgs => bool;
    ai_agent_action: AiAgentActionArgs => ();
    debug_targets: DebugTargetsArgs => Vec<sorite_session_host::debug::WireTargetOption>;
    debug_start: DebugStartArgs => String;
    debug_action: DebugActionArgs => ();
    debug_state: GenerationArgs => sorite_session_host::debug::DebugStateReply;
    debug_select_frame: DebugFrameArgs => ();
    debug_expand: DebugReferenceArgs => ();
    debug_collapse: DebugReferenceArgs => ();
    debug_children: DebugReferenceArgs => sorite_session_host::debug::ChildrenReply;
    debug_add_watch: DebugExpressionArgs => String;
    debug_evaluate_watch: DebugWatchArgs => ();
    debug_remove_watch: DebugWatchArgs => ();
    set_prediction: PredictionArgs => ();
    open_terminal: TerminalOpenArgs => sorite_session_host::terminal::WireTerminal;
    terminal_list: GenerationArgs => Vec<sorite_session_host::terminal::WireTerminal>;
    terminal_screen: TerminalArgs => sorite_session_host::terminal::WireScreen;
    terminal_input: TerminalInputArgs => ();
    terminal_resize: TerminalResizeArgs => ();
    terminal_scroll: TerminalScrollArgs => ();
    close_terminal: TerminalArgs => ();
    task_draft: TaskArgs => sorite_session_host::tasks::WireTaskDraft;
    save_task: SaveTaskArgs => String;
    remove_task: TaskArgs => ();
    task_list: GenerationArgs => sorite_session_host::tasks::TaskListReply;
    run_task: TaskArgs => String;
    run_task_action: TaskActionArgs => String;
    cancel_task: RunArgs => ();
    run_results: RunArgs => sorite_session_host::tasks::RunResultsReply;
    task_output: TaskOutputArgs => sorite_session_host::tasks::OutputChunkReply;
    open_task_result: TaskResultArgs => ();
    task_toolchain: ProjectArgs => sorite_session_host::tasks::ToolchainReply;
    select_toolchain: SelectToolchainArgs => ();
    language_status: DocArgs => sorite_session_host::languages::WireLanguageStatus;
    schema_download: DocArgs => String;
    markdown_preview: DocArgs => Option<sorite_session_host::languages::WireMarkdownPreview>;
    markdown_follow_link: MarkdownLinkArgs => ();
    check_external_changes: GenerationArgs => ();
    disk_state: DocArgs => sorite_session_host::disk::WireDiskState;
    keep_buffer: DocArgs => ();
    quick_open: QuickOpenArgs => sorite_session_host::search::QuickOpenReply;
    search_workspace: SearchArgs => ();
    cancel_search: GenerationArgs => ();
    search_results: GenerationArgs => sorite_session_host::search::WireSearch;
    symbol_search: SymbolQueryArgs => u32;
    cancel_symbol_search: GenerationArgs => ();
    symbol_results: GenerationArgs => Option<sorite_session_host::search::WireSymbols>;
    open_symbol: OpenSymbolArgs => ();
    history_state: HistoryPathArgs => sorite_session_host::history::WireHistory;
    presentation: GenerationArgs => sorite_session_host::presentation::WirePresentation;
    view_data_request: ViewDataArgs => sorite_session_host::presentation::WireViewData;
    view_data: ViewArgs => sorite_session_host::presentation::WireViewData;
    view_data_release: ViewArgs => ();
    vcs_state: GenerationArgs => sorite_session_host::vcs::WireVcsState;
    vcs_refresh: GenerationArgs => ();
    toolchain_list: GenerationArgs => sorite_session_host::toolchains::WireToolchains;
    toolchain_rediscover: GenerationArgs => ();
    toolchain_requirements: GenerationArgs => sorite_session_host::toolchains::WireRequirements;
    toolchain_select: ToolchainSelectArgs => ();
    toolchain_override: ToolchainOverrideArgs => ();
    toolchain_environment: ToolchainEnvironmentArgs => sorite_session_host::toolchains::WireTaskEnvironment;
    toolchain_managed: GenerationArgs => sorite_session_host::managed::WireManaged;
    toolchain_plan: ToolchainPlanArgs => sorite_session_host::managed::WireInstallPlan;
    toolchain_install: ToolchainInstallArgs => u64;
    toolchain_remove: ToolchainRemoveArgs => u64;
    toolchain_manage: ToolchainManageArgs => ();
    vcs_changes: VcsRepoArgs => Vec<sorite_session_host::vcs::WireVcsChange>;
    vcs_explain_ignore: PathArgs => Option<sorite_session_host::vcs::WireIgnoreExplanation>;
    vcs_ignore: PathArgs => ();
    vcs_file_offer: PathArgs => Option<sorite_session_host::vcs_diff::WireFileOffer>;
    vcs_compare: VcsCompareArgs => String;
    vcs_comparison: VcsComparisonArgs => sorite_session_host::vcs_diff::WireComparison;
    vcs_close_comparison: VcsComparisonArgs => ();
    vcs_apply_change: VcsApplyArgs => ();
    vcs_document_changes: DocArgs => Option<sorite_session_host::vcs_diff::WireDocumentChanges>;
    vcs_operations: PathArgs => Vec<sorite_session_host::vcs_ops::WireOperationsOffer>;
    vcs_operation_choices: VcsChoicesStartArgs => String;
    vcs_choices: VcsChoicesArgs => sorite_session_host::vcs_ops::WireChoices;
    vcs_plan_operation: VcsPlanArgs => sorite_session_host::vcs_ops::WirePlan;
    vcs_run_operation: VcsRunArgs => String;
    vcs_cancel_operation: VcsCancelRunArgs => bool;
    vcs_operation_runs: GenerationArgs => Vec<sorite_session_host::vcs_ops::WireOperationRun>;
    vcs_open_history: VcsOpenHistoryArgs => String;
    vcs_history: VcsHistoryArgs => sorite_session_host::vcs_history::WireVcsHistory;
    vcs_history_more: VcsHistoryIdArgs => ();
    vcs_history_filter: VcsHistoryFilterArgs => ();
    vcs_close_history: VcsHistoryIdArgs => ();
    vcs_revision: VcsRevisionArgs => sorite_session_host::vcs_history::WireRevisionDetail;
    vcs_compare_revision_change: VcsRevisionChangeArgs => String;
    vcs_annotate: VcsAnnotateArgs => ();
    vcs_annotation: DocArgs => sorite_session_host::vcs_history::WireAnnotation;
    vcs_annotate_revision: VcsAnnotateRevisionArgs => String;
    vcs_revision_annotation: VcsHistoryIdArgs => sorite_session_host::vcs_history::WireRevisionAnnotation;
    vcs_close_revision_annotation: VcsHistoryIdArgs => ();
    vcs_open_merge: PathArgs => ();
    vcs_merge: PathArgs => sorite_session_host::vcs_merge::WireMerge;
    vcs_merge_take: VcsMergeTakeArgs => ();
    vcs_merge_reset: PathArgs => ();
    vcs_merge_resolve: PathArgs => ();
    vcs_close_merge: PathArgs => ();
    vcs_open_folder: VcsOpenFolderArgs => ();
    set_history_enabled: HistoryEnabledArgs => ();
    history_text: HistoryIdArgs => sorite_session_host::history::WireHistoryText;
    history_restore: HistoryRestoreArgs => ();
    history_deleted: GenerationArgs => sorite_session_host::history::WireDeletedFiles;
    clear_history: HistoryFolderArgs => ();
    file_operation: FileOperationArgs => sorite_session_host::files::FileOpReply;
    file_operations: GenerationArgs => Vec<sorite_session_host::history::WireFileOperation>;
    undo_file_operation: FileOperationIdArgs => ();
    list_folder: PathArgs => sorite_session_host::files::FolderReply;
    create_entry: CreateArgs => sorite_session_host::files::FileOpReply;
    rename_entry: RenameArgs => sorite_session_host::files::FileOpReply;
    delete_entry: DeleteArgs => sorite_session_host::files::FileOpReply;
    probe_transaction: ProbeArgs => TxnProbe;
    document_snapshot: DocArgs => Snapshot;
    syntax_spans: SpansArgs => SpansReply;
    perf_mark: PerfMarkArgs => ();
    renderer_report: RendererReportArgs => RendererReply;
    selftest_report: SelftestReportArgs => ();
    quit: QuitArgs => QuitReply;
}

#[cfg(all(test, contract_types))]
mod tests {
    use super::*;
    use crate::protocol::{BridgeError, Event};
    use ts_rs::TS;

    const GENERATED: &str = "../src/bridge/generated/contract.ts";

    fn render() -> String {
        let cfg = ts_rs::Config::default();
        let mut out = String::from(
            "// Generated by src-tauri/src/contract.rs (UPDATE_CONTRACT=1 cargo test contract).\n\
             // Do not edit: the contract test fails when this file and the Rust types differ.\n\n",
        );
        macro_rules! decl {
            ($($t:ty),* $(,)?) => {$(
                out.push_str("export ");
                out.push_str(&<$t as TS>::decl(&cfg));
                out.push_str("\n\n");
            )*};
        }
        decl!(
            // Replies and events.
            BridgeError,
            Event,
            crate::protocol::NoticeLevel,
            crate::owner::Hello,
            crate::owner::WorkspaceInfo,
            crate::owner::WorkspaceSwitch,
            crate::owner::WorkspacePermission,
            crate::roots::RootInfo,
            crate::roots::RootsReply,
            crate::app::PermissionReply,
            sorite_session_host::commands::CommandInfo,
            sorite_session_host::commands::WireChord,
            sorite_session_host::commands::WireCommandContext,
            sorite_session_host::commands::WireMenu,
            sorite_session_host::commands::WireInvocation,
            crate::owner::WireContract,
            sorite_session_host::commands::CommandRun,
            sorite_session_host::workbench::WireLayout,
            sorite_session_host::workbench::RecentFolder,
            sorite_session_host::workbench::WorkbenchInfo,
            sorite_session_host::workbench::WireEditorSettings,
            sorite_session_host::editing::WireQuery,
            sorite_session_host::editing::WireSearchScope,
            sorite_session_host::diagnostics::WireSeverity,
            sorite_session_host::diagnostics::WireDiagnostic,
            sorite_session_host::diagnostics::DiagnosticsReply,
            sorite_session_host::diagnostics::WireProblem,
            sorite_session_host::diagnostics::WireProblemFile,
            sorite_session_host::diagnostics::ProblemsReply,
            sorite_session_host::editing::FindReply,
            sorite_session_host::editing::ReplaceReply,
            sorite_session_host::editing::CompareReply,
            sorite_session_host::appearance::WireThemeInfo,
            sorite_session_host::appearance::WireAppColors,
            sorite_session_host::appearance::WireEditorColors,
            sorite_session_host::appearance::Appearance,
            sorite_session_host::appearance::WireDecorationStyle,
            sorite_session_host::appearance::WireDecoration,
            sorite_session_host::appearance::WireForeground,
            sorite_session_host::appearance::DecorationsReply,
            sorite_session_host::extensions::ExtensionsReply,
            sorite_session_host::extensions::WireExtension,
            sorite_session_host::extensions::WireCapability,
            sorite_session_host::extensions::WireExtensionState,
            sorite_session_host::ai::AiStateReply,
            sorite_session_host::ai::WireSetup,
            sorite_session_host::ai::WireRole,
            sorite_session_host::ai::WireTurn,
            sorite_session_host::ai::WireChat,
            sorite_session_host::ai::WirePreview,
            sorite_session_host::ai::WireActivity,
            sorite_session_host::ai::WireAgentStep,
            sorite_session_host::ai::WireAgent,
            sorite_session_host::ai::WireAiCommand,
            sorite_session_host::ai::WirePurpose,
            sorite_session_host::ai::WireAttachKind,
            sorite_session_host::ai::AiStart,
            sorite_session_host::ai::InlineReply,
            sorite_session_host::ai::WireGhost,
            sorite_session_host::ai::WireAgentAction,
            sorite_session_host::debug::WireDebugTarget,
            sorite_session_host::debug::WireTargetOption,
            sorite_session_host::debug::DebugStateReply,
            sorite_session_host::debug::WireSession,
            sorite_session_host::debug::WireSessionState,
            sorite_session_host::debug::WireFrame,
            sorite_session_host::debug::WireScope,
            sorite_session_host::debug::WireWatch,
            sorite_session_host::debug::WireWatchResult,
            sorite_session_host::debug::WireConsoleLine,
            sorite_session_host::debug::WirePosition,
            sorite_session_host::debug::WirePrediction,
            sorite_session_host::debug::WireNote,
            sorite_session_host::debug::WireNoteKind,
            sorite_session_host::debug::WirePredictionSettings,
            sorite_session_host::debug::WireLanguageSetting,
            sorite_session_host::debug::ChildrenReply,
            sorite_session_host::debug::WireVariable,
            sorite_session_host::debug::WireDebugAction,
            sorite_session_host::terminal::WireTerminal,
            sorite_session_host::terminal::WireTerminalExit,
            sorite_session_host::terminal::WireScreen,
            sorite_session_host::terminal::WireTermInput,
            sorite_session_host::terminal::WireTermKey,
            sorite_session_host::tasks::WireTaskDraft,
            sorite_session_host::tasks::WireEnv,
            sorite_session_host::tasks::TaskListReply,
            sorite_session_host::tasks::WireTask,
            sorite_session_host::tasks::WireRun,
            sorite_session_host::tasks::WireRunState,
            sorite_session_host::tasks::WireDiscovery,
            sorite_session_host::tasks::WireTaskAction,
            sorite_session_host::tasks::RunResultsReply,
            sorite_session_host::tasks::WireTaskProblem,
            sorite_session_host::tasks::WireTaskSeverity,
            sorite_session_host::tasks::WireTestResult,
            sorite_session_host::tasks::WireTestOutcome,
            sorite_session_host::tasks::OutputChunkReply,
            sorite_session_host::tasks::WireStream,
            sorite_session_host::tasks::ToolchainReply,
            sorite_session_host::tasks::WireToolchainCandidate,
            sorite_session_host::tasks::WireResultKind,
            sorite_session_host::languages::WireLanguageStatus,
            sorite_session_host::languages::WireSchemaStatus,
            sorite_session_host::languages::WireMarkdownPreview,
            sorite_session_host::languages::WireGenerated,
            sorite_session_host::languages::WireEditing,
            sorite_session_host::languages::WireService,
            sorite_session_host::disk::WireDiskState,
            sorite_session_host::search::QuickOpenReply,
            sorite_session_host::search::WireHit,
            sorite_session_host::search::WireSearch,
            sorite_session_host::search::WireSymbol,
            sorite_session_host::search::WireSymbols,
            sorite_session_host::vcs::WireLabel,
            sorite_session_host::vcs::WireVcsProvider,
            sorite_session_host::vcs::WireRepoStatus,
            sorite_session_host::vcs::WireRepository,
            sorite_session_host::vcs::WireVcsState,
            sorite_session_host::toolchains::WireInstallation,
            sorite_session_host::toolchains::WireToolDiagnostic,
            sorite_session_host::toolchains::WireShellImport,
            sorite_session_host::toolchains::WireToolchains,
            sorite_session_host::toolchains::WireCandidate,
            sorite_session_host::toolchains::WireRequirement,
            sorite_session_host::toolchains::WireFileProblem,
            sorite_session_host::toolchains::WireProjectToolchains,
            sorite_session_host::toolchains::WireRequirements,
            sorite_session_host::vcs::WireVcsBadge,
            sorite_session_host::vcs::WireVcsChange,
            sorite_session_host::vcs::WireIgnoreExplanation,
            sorite_session_host::vcs_diff::WireDiffSide,
            sorite_session_host::vcs_diff::WireComparisonPreset,
            sorite_session_host::vcs_diff::WireChangeAction,
            sorite_session_host::vcs_diff::WireFileOffer,
            sorite_session_host::vcs_diff::WireHunk,
            sorite_session_host::vcs_diff::WireSideView,
            sorite_session_host::vcs_diff::WireReadyComparison,
            sorite_session_host::vcs_diff::WireComparison,
            sorite_session_host::vcs_diff::WireDocumentChanges,
            sorite_session_host::vcs_diff::WireSelection,
            sorite_session_host::vcs_ops::WireOperationTarget,
            sorite_session_host::vcs_ops::WireImpact,
            sorite_session_host::vcs_ops::WireParamKind,
            sorite_session_host::vcs_ops::WireParam,
            sorite_session_host::vcs_ops::WireOperationSpec,
            sorite_session_host::vcs_ops::WireOperationsOffer,
            sorite_session_host::vcs_ops::WireChoice,
            sorite_session_host::vcs_ops::WireChoices,
            sorite_session_host::vcs_ops::WirePlan,
            sorite_session_host::vcs_ops::WireOperationRunState,
            sorite_session_host::vcs_ops::WireOperationRun,
            sorite_session_host::vcs_history::WireRevisionRef,
            sorite_session_host::vcs_history::WireRevision,
            sorite_session_host::vcs_history::WireGraphRow,
            sorite_session_host::vcs_history::WireVcsHistoryFilter,
            sorite_session_host::vcs_history::WireVcsHistory,
            sorite_session_host::vcs_history::WireRevisionChange,
            sorite_session_host::vcs_history::WireRevisionDetail,
            sorite_session_host::vcs_history::WireReadyRevision,
            sorite_session_host::vcs_history::WireAnnotatedRevision,
            sorite_session_host::vcs_history::WireAnnotation,
            sorite_session_host::vcs_history::WireRevisionAnnotation,
            sorite_session_host::vcs_merge::WireMergeSide,
            sorite_session_host::vcs_merge::WireSideRanges,
            sorite_session_host::vcs_merge::WireMergeBlock,
            sorite_session_host::vcs_merge::WireReadyMerge,
            sorite_session_host::vcs_merge::WireMerge,
            sorite_session_host::history::WireHistoryEntry,
            sorite_session_host::history::WireHistory,
            sorite_session_host::presentation::WireDock,
            sorite_session_host::presentation::WireViewKind,
            sorite_session_host::presentation::WireView,
            sorite_session_host::presentation::WireViewGroup,
            sorite_session_host::presentation::WireStatusItem,
            sorite_session_host::presentation::WirePresentation,
            sorite_session_host::presentation::WireCell,
            sorite_session_host::presentation::WireRowAction,
            sorite_session_host::presentation::WireTreeRow,
            sorite_session_host::presentation::WireTreePage,
            sorite_session_host::presentation::WireViewData,
            sorite_session_host::history::WireHistoryText,
            sorite_session_host::history::WireDeletedFile,
            sorite_session_host::history::WireDeletedFiles,
            sorite_session_host::history::WireFileOperation,
            sorite_session_host::files::WireEntry,
            sorite_session_host::files::FolderReply,
            sorite_session_host::files::FileOpReply,
            sorite_session_host::semantics::WireSemanticRequest,
            sorite_session_host::semantics::WireHierarchy,
            sorite_session_host::semantics::WireActionScope,
            sorite_session_host::semantics::SemanticReply,
            sorite_session_host::semantics::WireSemanticAction,
            sorite_session_host::semantics::WireCompletionEntry,
            sorite_session_host::semantics::WireCompletion,
            sorite_session_host::semantics::WireHover,
            sorite_session_host::semantics::WireSignature,
            sorite_session_host::semantics::SemanticState,
            sorite_session_host::semantics::WireOccurrence,
            sorite_session_host::semantics::WireFold,
            sorite_session_host::semantics::WireLens,
            sorite_session_host::semantics::WireTemplate,
            sorite_session_host::semantics::WireInlayHint,
            sorite_session_host::semantics::WireOutlineEntry,
            sorite_session_host::semantics::WireOutline,
            sorite_session_host::semantics::WireTokens,
            sorite_session_host::semantics::WireCodeAction,
            sorite_session_host::navigation::WireLocation,
            sorite_session_host::navigation::LocationsReply,
            sorite_session_host::navigation::WireLocationAction,
            sorite_session_host::navigation::WireReviewEdit,
            sorite_session_host::navigation::WireReviewFile,
            sorite_session_host::navigation::WireReview,
            sorite_session_host::navigation::ReviewOutcome,
            HelloReply,
            crate::app::EngineReport,
            crate::sandbox::SandboxState,
            crate::renderer::Decision,
            RendererReply,
            QuitReply,
            CancelReply,
            WireState,
            OpenedDocument,
            crate::documents::RecoverableBuffer,
            crate::documents::WireChange,
            crate::documents::WireHint,
            crate::documents::WireUpdate,
            crate::documents::WireFeedEntry,
            SyncReply,
            Snapshot,
            SpansReply,
            TxnProbe,
            Digest,
            // Arguments.
            HelloArgs,
            GenerationArgs,
            OpenArgs,
            CancelArgs,
            DocArgs,
            CloseArgs,
            SaveAsArgs,
            ReloadArgs,
            SwitchWorkspaceArgs,
            RecoveryArgs,
            PermissionArgs,
            RootArgs,
            MoveRootArgs,
            RootPermissionArgs,
            ExecuteArgs,
            LayoutArgs,
            RecentArgs,
            SyncArgs,
            RevisionArgs,
            ProbeArgs,
            SpansArgs,
            FindArgs,
            ReplaceArgs,
            SemanticArgs,
            SemanticActionArgs,
            LocationActionArgs,
            ReviewAnswerArgs,
            ThemeArgs,
            LinesArgs,
            InspectionArgs,
            MarkdownLinkArgs,
            sorite_session_host::diagnostics::WireInspectionAction,
            sorite_session_host::diagnostics::WireInspectionLevel,
            BreakpointArgs,
            PathArgs,
            CreateArgs,
            RenameArgs,
            DeleteArgs,
            QuickOpenArgs,
            SearchArgs,
            SymbolQueryArgs,
            OpenSymbolArgs,
            HistoryPathArgs,
            ViewDataArgs,
            ViewArgs,
            VcsRepoArgs,
            VcsCompareArgs,
            VcsComparisonArgs,
            VcsApplyArgs,
            VcsChoicesStartArgs,
            VcsChoicesArgs,
            VcsPlanArgs,
            VcsRunArgs,
            VcsCancelRunArgs,
            VcsAnnotateArgs,
            VcsAnnotateRevisionArgs,
            VcsHistoryArgs,
            VcsHistoryFilterArgs,
            VcsHistoryIdArgs,
            VcsOpenHistoryArgs,
            VcsRevisionArgs,
            VcsRevisionChangeArgs,
            VcsMergeTakeArgs,
            VcsOpenFolderArgs,
            HistoryEnabledArgs,
            HistoryIdArgs,
            HistoryRestoreArgs,
            HistoryFolderArgs,
            FileOperationArgs,
            FileOperationIdArgs,
            sorite_session_host::history::WireResourceOp,
            TaskArgs,
            TaskActionArgs,
            RunArgs,
            TaskOutputArgs,
            TaskResultArgs,
            ProjectArgs,
            SelectToolchainArgs,
            ToolchainSelectArgs,
            ToolchainOverrideArgs,
            ToolchainEnvironmentArgs,
            sorite_session_host::toolchains::WireTaskEnvironment,
            sorite_session_host::toolchains::WireToolDir,
            sorite_session_host::toolchains::WireOverride,
            ToolchainPlanArgs,
            ToolchainInstallArgs,
            ToolchainRemoveArgs,
            ToolchainManageArgs,
            sorite_session_host::contract::WireManagedAction,
            sorite_session_host::managed::WireManaged,
            sorite_session_host::managed::WireManagedInstall,
            sorite_session_host::managed::WireManagedJob,
            sorite_session_host::managed::WireCatalogueTool,
            sorite_session_host::managed::WireInstallPlan,
            SaveTaskArgs,
            TerminalOpenArgs,
            TerminalArgs,
            TerminalInputArgs,
            TerminalResizeArgs,
            TerminalScrollArgs,
            DebugTargetsArgs,
            DebugStartArgs,
            DebugActionArgs,
            DebugFrameArgs,
            DebugReferenceArgs,
            DebugExpressionArgs,
            DebugWatchArgs,
            PredictionArgs,
            AiEnabledArgs,
            AiAskArgs,
            AiCommandArgs,
            AiEditArgs,
            AiPreviewArgs,
            AiAttachArgs,
            AiIndexArgs,
            AiAgentStartArgs,
            AiAgentActionArgs,
            ExtensionToggleArgs,
            PerfMarkArgs,
            RendererReportArgs,
            SelftestReportArgs,
            QuitArgs,
        );
        out.push_str(&typescript_commands(&cfg));
        out.push('\n');
        let digest = super::digest_of(&out);
        out.push_str(&format!("{}\"{digest}\";\n", super::DIGEST_MARKER));
        out
    }

    #[test]
    fn the_built_in_digest_is_the_generated_files() {
        let fresh = render();
        let line = fresh.lines().last().unwrap();
        assert_eq!(line, format!("{DIGEST_MARKER}\"{}\";", contract_digest()));
    }

    #[test]
    fn contract_typescript_matches_the_rust_types() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(GENERATED);
        let fresh = render();
        if std::env::var_os("UPDATE_CONTRACT").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &fresh).unwrap();
        }
        // A Windows checkout may have CRLF line endings.
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == fresh,
            "{GENERATED} is out of date with the Rust wire types. \
             Run `UPDATE_CONTRACT=1 cargo test contract` in src-tauri and commit the result."
        );
    }

    /// The quoted or bare identifiers between `start` and the next `]`.
    fn listed(source: &str, start: &str) -> Vec<String> {
        let from = source.find(start).expect(start) + start.len();
        let body = &source[from..from + source[from..].find(']').unwrap()];
        let mut names: Vec<String> = body
            .split(',')
            .map(|s| s.trim().trim_matches('"').to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn contract_lists_exactly_the_registered_commands() {
        let mut expected: Vec<String> = COMMANDS.iter().map(|s| (*s).to_owned()).collect();
        expected.push("subscribe".into());
        expected.sort();
        // build.rs generates the permissions; the handler is what Tauri
        // dispatches to. Both must be exactly the contract.
        assert_eq!(
            listed(include_str!("../build.rs"), "&["),
            expected,
            "build.rs"
        );
        assert_eq!(
            listed(include_str!("app.rs"), "generate_handler!["),
            expected,
            "invoke handler in app.rs"
        );
    }
}
