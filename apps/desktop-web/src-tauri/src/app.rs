//! Tauri wiring: the window, the command handlers and the perf hooks.
//!
//! Every handler forwards to the session owner ([`crate::owner`]). The
//! handlers are the complete list of what the WebView may ask for; the
//! capability file grants exactly these and no plugin.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use ide_core::metrics::process_tree_memory;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{Manager, RunEvent, Runtime, State, WindowEvent};

use crate::contract::{
    HelloArgs, MoveRootArgs, PerfMarkArgs, PermissionArgs, QuitArgs, RendererReportArgs, RootArgs,
    RootPermissionArgs, SelftestReportArgs, SwitchWorkspaceArgs,
};
use crate::documents::{
    Digest, OpenedDocument, RecoverableBuffer, Snapshot, SpansReply, SyncReply, TxnProbe, WireState,
};
use crate::owner::{
    Hello, MAX_QUEUED_PAYLOAD_BYTES, OwnerHandle, OwnerOptions, WorkspaceInfo, WorkspacePermission,
    WorkspaceSwitch,
};
use crate::protocol::{BridgeError, Event};
use crate::roots::RootsReply;
use ide_core::trust::Permission;
use sorite_session_host::commands::{CommandInfo, CommandRun};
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
    ThemeArgs, VcsAnnotateArgs, VcsAnnotateRevisionArgs, VcsApplyArgs, VcsCancelRunArgs,
    VcsChoicesArgs, VcsChoicesStartArgs, VcsCompareArgs, VcsComparisonArgs, VcsHistoryArgs,
    VcsHistoryFilterArgs, VcsHistoryIdArgs, VcsMergeTakeArgs, VcsOpenFolderArgs,
    VcsOpenHistoryArgs, VcsPlanArgs, VcsRepoArgs, VcsRevisionArgs, VcsRevisionChangeArgs,
    VcsRunArgs, ViewArgs, ViewDataArgs,
};
use sorite_session_host::workbench::{WireLayout, WorkbenchInfo};

/// Command-line options.
#[derive(Debug, Default, Clone)]
pub struct Args {
    /// `--version`: print the build identity and exit (038).
    pub version: bool,
    pub path: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub perf_startup: bool,
    pub perf_idle_memory: Option<u64>,
    pub perf_typing: Option<usize>,
    pub selftest: bool,
    pub compat: bool,
    pub perf_bridge: bool,
    pub perf_cycles: Option<usize>,
    /// Task 013: run one named workload (see `src/perf/workloads.ts`) and
    /// print its report. Not unattended: a driver answers native dialogs.
    pub perf_workload: Option<String>,
    /// Diagnostic switches for measurements (`--diag a,b`), passed to the
    /// frontend unchanged. Never needed in normal use.
    pub diag: Vec<String>,
    /// WebKitGTK renderer choice (Tauri 2 host on Linux; see `renderer`).
    pub renderer: crate::renderer::Renderer,
    /// What the host decided about the engine before the WebView existed
    /// (sandbox state, renderer); filled in by the host's `main`.
    pub engine: EngineReport,
}

impl Args {
    /// Self-test, compatibility and benchmark runs: nobody is at the screen,
    /// so errors go to stderr and the exit status, never to a modal dialog.
    pub fn unattended(&self) -> bool {
        self.selftest
            || self.compat
            || self.perf_bridge
            || self.perf_startup
            || self.perf_cycles.is_some()
            || self.perf_typing.is_some()
            || self.perf_idle_memory.is_some()
    }
}

/// Engine decisions reported to the frontend in `hello`.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineReport {
    pub sandbox: crate::sandbox::SandboxState,
    pub renderer: crate::renderer::Decision,
    /// The render node the decision was made for (probe cache key).
    #[serde(skip)]
    pub node: Option<crate::renderer::RenderNode>,
}

impl Default for EngineReport {
    fn default() -> Self {
        Self {
            sandbox: crate::sandbox::SandboxState::NotApplicable,
            renderer: crate::renderer::Decision::default(),
            node: None,
        }
    }
}

pub const USAGE: &str = "\
Usage: sorite-web [OPTIONS] [FOLDER]

Sorite WebView workbench (Tauri 2 + Wry).

Options:
  --config <DIR>            Configuration directory (default: SORITE_CONFIG_DIR, else the
                            platform's config folder + sorite, shared with the native app)
  -V, --version             Print the version, channel and commit, then exit
  --perf-startup            Print startup timing as JSON once the editor is painted, then exit
  --perf-idle-memory <SECS> Print process-tree memory after SECS seconds, then exit
  --perf-typing <N>         Type N characters into the opened FILE, print timings, exit (no save)
  --selftest                Run the bridge self-test in the real WebView against the real core, exit
  --compat                  Run the in-page engine compatibility checks, print them, exit
  --perf-bridge             Measure open latency, edit+undo and open/close cycles in FOLDER, exit
  --perf-cycles <N>         Open and close the largest file in FOLDER N times, announcing memory checkpoints, exit
  --perf-workload <NAME>    Run one benchmark workload in FOLDER (scripts/workloads.py), print its report, exit
  --renderer <R>            Linux: auto (default; software compositing without a GPU), gpu, software
  --diag <A,B,...>          Measurement switches: no-blink, no-focus, no-active-line, no-gutter, no-spans,
                            no-scrollbar, no-overflow, no-editor, blank,
                            views-all | views-N (live editor views kept, default 4)
  -h, --help                Show this help
";

pub fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut iter = args.skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--config" => out.config = Some(iter.next().ok_or("--config needs a value")?.into()),
            "--perf-startup" => out.perf_startup = true,
            "--perf-idle-memory" => {
                let v = iter.next().ok_or("--perf-idle-memory needs a value")?;
                out.perf_idle_memory = Some(v.parse().map_err(|_| "whole seconds expected")?);
            }
            "--perf-typing" => {
                let v = iter.next().ok_or("--perf-typing needs a value")?;
                out.perf_typing = Some(v.parse().map_err(|_| "a positive number expected")?);
            }
            "--selftest" => out.selftest = true,
            "--compat" => out.compat = true,
            "--perf-bridge" => out.perf_bridge = true,
            "--perf-cycles" => {
                let v = iter.next().ok_or("--perf-cycles needs a value")?;
                out.perf_cycles = Some(v.parse().map_err(|_| "a positive number expected")?);
                out.perf_bridge = true;
            }
            "--perf-workload" => {
                let v = iter.next().ok_or("--perf-workload needs a value")?;
                if v.is_empty()
                    || v.len() > 32
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                {
                    return Err("--perf-workload expects a workload name".into());
                }
                out.perf_workload = Some(v);
            }
            "--renderer" => {
                out.renderer = iter.next().ok_or("--renderer needs a value")?.parse()?;
            }
            "--diag" => {
                let v = iter.next().ok_or("--diag needs a value")?;
                out.diag = v
                    .split(',')
                    .filter(|d| !d.is_empty())
                    .map(str::to_owned)
                    .collect();
                if out.diag.iter().any(|d| d.len() > 32) {
                    return Err("--diag switch too long".into());
                }
            }
            "-V" | "--version" => out.version = true,
            "-h" | "--help" => return Err(USAGE.into()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => out.path = Some(s.into()),
        }
    }
    Ok(out)
}

/// What `--version` prints: `Sorite 0.1.0 · Development build · <commit>
/// (WebView workbench, <os> <arch>, unsigned)`.
pub fn version_line() -> String {
    let info = ide_core::startup::build_info();
    format!(
        "{} {} (WebView workbench, {} {}, {})",
        info.product,
        info.summary(),
        info.os,
        info.arch,
        if info.signed { "signed" } else { "unsigned" }
    )
}

/// Managed state shared by the handlers.
pub struct Host {
    pub owner: OwnerHandle,
    pub args: Args,
    pub process_start: Instant,
    marks: Mutex<Vec<(String, f64)>>,
    /// Set once the frontend has called `hello` (the web process works).
    pub connected: AtomicBool,
    /// The host's way to switch the running view to software compositing
    /// (set by the Tauri 2 host's setup hook).
    pub switch_to_software: OnceLock<Box<dyn Fn() + Send + Sync>>,
    probe_reported: AtomicBool,
    /// The host's native dialogs (set by the Tauri 2 host's setup hook on
    /// Linux). Unset: every question is answered `Unavailable`.
    pub dialogs: OnceLock<DialogFn>,
    dialog_open: AtomicBool,
}

/// A question the host asks the user in a native dialog, never through the
/// WebView: choosing what the core may read (a folder) and confirming
/// security-relevant changes must not be possible for page content alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogRequest {
    PickFolder {
        title: String,
        /// Folder the chooser starts in.
        start: Option<PathBuf>,
    },
    Confirm {
        title: String,
        message: String,
        /// Label of the accepting button; the default button cancels.
        accept: String,
    },
    /// Choose an existing file with this extension (no dot; empty: any
    /// file).
    PickFile {
        title: String,
        start: Option<PathBuf>,
        extension: String,
    },
    /// Choose where to save a new file (the dialog asks before
    /// overwriting).
    SaveFile {
        title: String,
        start: Option<PathBuf>,
        name: String,
        extension: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogAnswer {
    Folder(Option<PathBuf>),
    File(Option<PathBuf>),
    Confirmed(bool),
    /// No dialog could be shown (unattended run, no implementation on this
    /// platform yet, another dialog open). The request is refused.
    Unavailable(String),
}

/// Shows a dialog and calls the callback once with the answer (from any
/// thread).
pub type DialogFn = Box<dyn Fn(DialogRequest, Box<dyn FnOnce(DialogAnswer) + Send>) + Send + Sync>;

impl Host {
    /// Ask the user natively. One dialog at a time; unattended runs never
    /// show one.
    pub async fn ask(&self, request: DialogRequest) -> DialogAnswer {
        if self.args.unattended() {
            return DialogAnswer::Unavailable("no dialogs in unattended runs".into());
        }
        let Some(show) = self.dialogs.get() else {
            return DialogAnswer::Unavailable(
                "native dialogs are not implemented on this platform yet".into(),
            );
        };
        if self.dialog_open.swap(true, Ordering::AcqRel) {
            return DialogAnswer::Unavailable("another dialog is open".into());
        }
        log::info!("dialog shown: {request:?}");
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        show(
            request,
            Box::new(move |answer| {
                let _ = tx.try_send(answer);
            }),
        );
        let answer = rx
            .recv()
            .await
            .unwrap_or_else(|| DialogAnswer::Unavailable("the dialog went away".into()));
        self.dialog_open.store(false, Ordering::Release);
        log::info!("dialog answered: {answer:?}");
        answer
    }
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("args", &self.args)
            .finish_non_exhaustive()
    }
}

impl Host {
    /// Record a startup mark from the host side.
    pub fn mark(&self, name: &str) {
        let ms = self.process_start.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut marks) = self.marks.lock() {
            marks.push((name.to_owned(), ms));
        }
    }
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloReply {
    #[serde(flatten)]
    pub hello: Hello,
    pub perf_startup: bool,
    pub perf_typing: Option<usize>,
    pub selftest: bool,
    pub compat: bool,
    pub perf_bridge: bool,
    pub perf_cycles: Option<usize>,
    pub perf_workload: Option<String>,
    pub diag: Vec<String>,
    pub engine: EngineReport,
}

#[tauri::command]
async fn hello(host: State<'_, Host>, args: HelloArgs) -> Result<HelloReply, BridgeError> {
    let HelloArgs {} = args;
    let generation = host.owner.generation().to_owned();
    let mut hello = host.owner.call(&generation, |o| Ok(o.hello())).await?;
    host.connected.store(true, Ordering::Relaxed);
    // Scripts that drive the window wait for these lines (RUST_LOG=sorite_web=info).
    log::info!("frontend connected");
    if host.args.engine.sandbox == crate::sandbox::SandboxState::OffByUser {
        hello.notices.push(format!(
            "WebKit's sandbox is off ({}=1). Web content runs with your full user permissions.",
            crate::sandbox::DISABLE_ENV
        ));
    }
    Ok(HelloReply {
        hello,
        perf_startup: host.args.perf_startup,
        perf_typing: host.args.perf_typing,
        selftest: host.args.selftest,
        compat: host.args.compat,
        perf_bridge: host.args.perf_bridge,
        perf_cycles: host.args.perf_cycles,
        perf_workload: host.args.perf_workload.clone(),
        diag: host.args.diag.clone(),
        engine: host.args.engine.clone(),
    })
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererReply {
    pub software: bool,
}

/// The frontend's one-time WebGL probe (only when `hello` asked for it).
/// A software rasteriser is cached for the next start and the running view
/// is switched to software compositing.
#[tauri::command]
async fn renderer_report(
    host: State<'_, Host>,
    args: RendererReportArgs,
) -> Result<RendererReply, BridgeError> {
    let RendererReportArgs { renderer } = args;
    if !host.args.engine.renderer.probe {
        return Err(BridgeError::invalid("no renderer probe was requested"));
    }
    if renderer.len() > 256 {
        return Err(BridgeError::invalid("renderer string too long"));
    }
    if host.probe_reported.swap(true, Ordering::Relaxed) {
        return Err(BridgeError::invalid("renderer already reported"));
    }
    // WebKit masks WebGL's renderer string, so it decides only when it
    // names a software rasteriser; otherwise the web process's open
    // descriptors decide (see `renderer`).
    let gpu = crate::renderer::web_process_uses_render_node(
        std::path::Path::new("/proc"),
        std::process::id(),
    );
    let software = crate::renderer::is_software_renderer(&renderer) || gpu == Some(false);
    log::info!("renderer probe: webgl {renderer:?}, render node open {gpu:?}, software {software}");
    if let Some(node) = &host.args.engine.node {
        let dir = host
            .args
            .config
            .clone()
            .unwrap_or_else(|| ide_core::config::ConfigPaths::discover().dir);
        let cache = crate::renderer::ProbeCache {
            node: node.name.clone(),
            driver: node.driver.clone(),
            renderer,
            software,
        };
        if let Err(e) = cache.save(&dir) {
            log::warn!("cannot save the renderer probe: {e}");
        }
    }
    if software && let Some(switch) = host.switch_to_software.get() {
        switch();
    }
    Ok(RendererReply { software })
}

#[tauri::command]
async fn subscribe(
    host: State<'_, Host>,
    generation: String,
    channel: Channel<Event>,
) -> Result<(), BridgeError> {
    host.owner
        .call(&generation, move |o| {
            o.set_sink(Box::new(move |event| {
                if matches!(event, Event::Saved { .. }) {
                    log::info!("document saved");
                }
                // A closed WebView drops events; nothing to retry.
                let _ = channel.send(event);
            }));
            Ok(())
        })
        .await
}

#[tauri::command]
async fn open_document(
    host: State<'_, Host>,
    args: OpenArgs,
) -> Result<OpenedDocument, BridgeError> {
    let OpenArgs {
        generation,
        path,
        request,
    } = args;
    let opened = host
        .owner
        .call_deferred(&generation, move |o, reply| {
            o.open_document(&path, request, reply)
        })
        .await?;
    log::info!("document opened");
    Ok(opened)
}

/// Cancel a running request by its client id (see `OpenArgs::request`).
#[tauri::command]
async fn cancel_request(
    host: State<'_, Host>,
    args: CancelArgs,
) -> Result<CancelReply, BridgeError> {
    let CancelArgs {
        generation,
        request,
    } = args;
    host.owner
        .call(&generation, move |o| {
            Ok(CancelReply {
                cancelled: o.cancel_request(&request),
            })
        })
        .await
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelReply {
    /// Whether a running request had that id (it then fails with `cancelled`).
    pub cancelled: bool,
}

#[tauri::command]
async fn close_document(host: State<'_, Host>, args: CloseArgs) -> Result<(), BridgeError> {
    let CloseArgs {
        generation,
        doc,
        force,
    } = args;
    host.owner
        .call(&generation, move |o| o.close_document(&doc, force))
        .await
}

#[tauri::command]
async fn save_document_as(
    host: State<'_, Host>,
    args: SaveAsArgs,
) -> Result<SyncReply, BridgeError> {
    let SaveAsArgs {
        generation,
        doc,
        base,
        txn,
        path,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.save_document_as(&doc, &base, txn.as_deref(), &path)
        })
        .await
}

#[tauri::command]
async fn reload_document(host: State<'_, Host>, args: ReloadArgs) -> Result<(), BridgeError> {
    let ReloadArgs {
        generation,
        doc,
        force,
    } = args;
    host.owner
        .call(&generation, move |o| o.reload_document(&doc, force))
        .await
}

/// Open another folder, chosen in the native folder chooser. Unsaved
/// documents are reported before the chooser appears; `force` discards
/// them (the user confirmed in the workbench).
#[tauri::command]
async fn switch_workspace(
    host: State<'_, Host>,
    args: SwitchWorkspaceArgs,
) -> Result<WorkspaceSwitch, BridgeError> {
    let SwitchWorkspaceArgs { generation, force } = args;
    if !force {
        let paths = host
            .owner
            .call(&generation, |o| {
                Ok(o.ide
                    .unsaved_paths()
                    .iter()
                    .map(|p| o.relative_of(p))
                    .collect::<Vec<_>>())
            })
            .await?;
        if !paths.is_empty() {
            return Ok(WorkspaceSwitch::Unsaved { paths });
        }
    }
    // Start next to the current folder, where related projects usually are.
    let start = host
        .owner
        .call(&generation, |o| {
            Ok(o.ide
                .workspace()
                .and_then(|w| w.root().parent().map(PathBuf::from)))
        })
        .await?;
    let folder = match host
        .ask(DialogRequest::PickFolder {
            title: "Open Folder".into(),
            start,
        })
        .await
    {
        DialogAnswer::Folder(Some(folder)) => folder,
        DialogAnswer::Folder(None) | DialogAnswer::File(_) | DialogAnswer::Confirmed(_) => {
            return Ok(WorkspaceSwitch::Cancelled);
        }
        DialogAnswer::Unavailable(reason) => return Err(BridgeError::Refused(reason)),
    };
    let reply = host
        .owner
        .call(&generation, move |o| o.switch_workspace(&folder, force))
        .await?;
    if let WorkspaceSwitch::Opened { workspace } = &reply {
        log::info!("workspace switched to {}", workspace.name);
    }
    Ok(reply)
}

#[tauri::command]
async fn list_recoverable(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<RecoverableBuffer>, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.list_recoverable()))
        .await
}

#[tauri::command]
async fn recover_document(
    host: State<'_, Host>,
    args: RecoveryArgs,
) -> Result<OpenedDocument, BridgeError> {
    let RecoveryArgs { generation, key } = args;
    host.owner
        .call(&generation, move |o| o.recover_document(&key))
        .await
}

#[tauri::command]
async fn discard_recovery(host: State<'_, Host>, args: RecoveryArgs) -> Result<(), BridgeError> {
    let RecoveryArgs { generation, key } = args;
    host.owner
        .call(&generation, move |o| o.discard_recovery(&key))
        .await
}

/// Answer to a permission change.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PermissionReply {
    Changed {
        workspace: WorkspaceInfo,
    },
    /// The user declined in the confirmation dialog.
    Cancelled,
}

/// Grant or revoke trust or sharing for the open folder. The page names
/// only which permission; the host words the confirmation itself, with
/// the folder's real path, so page content cannot make a grant look like
/// something else. Revoking restricts and needs no confirmation.
#[tauri::command]
async fn set_workspace_permission(
    host: State<'_, Host>,
    args: PermissionArgs,
) -> Result<PermissionReply, BridgeError> {
    let PermissionArgs {
        generation,
        permission,
        granted,
    } = args;
    let root = host
        .owner
        .call(&generation, |o| {
            o.workspace_root().ok_or(BridgeError::NoWorkspace)
        })
        .await?;
    if granted && !confirm_grant(&host, permission, &root).await? {
        return Ok(PermissionReply::Cancelled);
    }
    let workspace = host
        .owner
        .call(&generation, move |o| {
            o.set_workspace_permission(permission, granted, &root)
        })
        .await?;
    log::info!(
        "permission changed: {permission:?} {}",
        if granted { "granted" } else { "revoked" }
    );
    Ok(PermissionReply::Changed { workspace })
}

/// Ask natively before granting `permission` for `root`, worded by the
/// host with the folder's real path.
async fn confirm_grant(
    host: &Host,
    permission: WorkspacePermission,
    root: &Path,
) -> Result<bool, BridgeError> {
    {
        let folder = root.display();
        let (title, message, accept) = match permission {
            WorkspacePermission::Trust => (
                "Trust this folder?",
                format!(
                    "Trusting {folder} lets Sorite start its language servers, build tools, \
                     tasks and debuggers. They run code from this folder with your permissions.\n\n\
                     Only trust folders whose contents you trust."
                ),
                "Trust Folder",
            ),
            WorkspacePermission::Sharing => (
                "Allow sharing with external services?",
                format!(
                    "AI features may then send content from {folder} to the AI providers you \
                     configured. Each request is still shown to you first, and files excluded \
                     in the [ai] settings are never sent."
                ),
                "Allow Sharing",
            ),
        };
        confirm(host, title, message, accept).await
    }
}

/// Add folders to the workspace, chosen in the native folder chooser.
/// They are resolved in the background; `rootsChanged` follows.
#[tauri::command]
async fn add_workspace_folder(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<RootsReply, BridgeError> {
    let generation = args.generation;
    let start = host
        .owner
        .call(&generation, |o| {
            Ok(o.ide
                .workspace()
                .and_then(|w| w.root().parent().map(PathBuf::from)))
        })
        .await?;
    let Some(folder) = pick_path(
        &host,
        DialogRequest::PickFolder {
            title: "Add Folder to Workspace".into(),
            start,
        },
    )
    .await?
    else {
        return Ok(RootsReply::Cancelled);
    };
    host.owner
        .call(&generation, move |o| o.add_roots(vec![folder]))
        .await
}

/// Remove a folder from the workspace (its files stay on disk).
#[tauri::command]
async fn remove_workspace_folder(
    host: State<'_, Host>,
    args: RootArgs,
) -> Result<RootsReply, BridgeError> {
    let RootArgs { generation, root } = args;
    host.owner
        .call(&generation, move |o| o.remove_root(&root))
        .await
}

#[tauri::command]
async fn move_workspace_folder(
    host: State<'_, Host>,
    args: MoveRootArgs,
) -> Result<RootsReply, BridgeError> {
    let MoveRootArgs {
        generation,
        root,
        index,
    } = args;
    host.owner
        .call(&generation, move |o| o.move_root(&root, index as usize))
        .await
}

/// Open a saved workspace file, chosen natively. Unsaved documents are
/// reported before the chooser appears; `force` discards them.
#[tauri::command]
async fn open_workspace_file(
    host: State<'_, Host>,
    args: SwitchWorkspaceArgs,
) -> Result<RootsReply, BridgeError> {
    let SwitchWorkspaceArgs { generation, force } = args;
    if !force {
        let paths = host
            .owner
            .call(&generation, |o| {
                Ok(o.ide
                    .unsaved_paths()
                    .iter()
                    .map(|p| o.relative_of(p))
                    .collect::<Vec<_>>())
            })
            .await?;
        if !paths.is_empty() {
            return Ok(RootsReply::Unsaved { paths });
        }
    }
    let start = host
        .owner
        .call(&generation, |o| {
            Ok(o.ide
                .workspace()
                .and_then(|w| w.root().parent().map(PathBuf::from)))
        })
        .await?;
    let Some(file) = pick_path(
        &host,
        DialogRequest::PickFile {
            title: "Open Workspace".into(),
            start,
            extension: WORKSPACE_EXTENSION.into(),
        },
    )
    .await?
    else {
        return Ok(RootsReply::Cancelled);
    };
    host.owner
        .call(&generation, move |o| o.open_workspace_file(&file, force))
        .await
}

/// Save the workspace's folders to a file, chosen natively.
#[tauri::command]
async fn save_workspace_file(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<RootsReply, BridgeError> {
    let generation = args.generation;
    let (start, name) = host
        .owner
        .call(&generation, |o| {
            let primary = o.ide.workspace().ok_or(BridgeError::NoWorkspace)?;
            let name = o
                .ide
                .workspace_definition()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("{}.{WORKSPACE_EXTENSION}", primary.name()));
            Ok((primary.root().parent().map(PathBuf::from), name))
        })
        .await?;
    let Some(mut file) = pick_path(
        &host,
        DialogRequest::SaveFile {
            title: "Save Workspace As".into(),
            start,
            name,
            extension: WORKSPACE_EXTENSION.into(),
        },
    )
    .await?
    else {
        return Ok(RootsReply::Cancelled);
    };
    if file.extension().is_none_or(|e| e != WORKSPACE_EXTENSION) {
        let mut name = file.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{WORKSPACE_EXTENSION}"));
        file.set_file_name(name);
    }
    host.owner
        .call(&generation, move |o| o.save_workspace_file(&file))
        .await
}

/// Grant or revoke trust or sharing for one folder of the workspace, by
/// its id. As for [`set_workspace_permission`], the host words the
/// confirmation with that folder's real path.
#[tauri::command]
async fn set_root_permission(
    host: State<'_, Host>,
    args: RootPermissionArgs,
) -> Result<PermissionReply, BridgeError> {
    let RootPermissionArgs {
        generation,
        root,
        permission,
        granted,
    } = args;
    let id = root.clone();
    let folder = host
        .owner
        .call(&generation, move |o| o.root_folder(&id))
        .await?;
    if granted && !confirm_grant(&host, permission, &folder).await? {
        return Ok(PermissionReply::Cancelled);
    }
    let core = match permission {
        WorkspacePermission::Trust => Permission::WorkspaceExecution,
        WorkspacePermission::Sharing => Permission::ExternalSharing,
    };
    let workspace = host
        .owner
        .call(&generation, move |o| {
            o.set_root_permission(&root, core, granted, &folder)
        })
        .await?;
    log::info!(
        "folder permission changed: {permission:?} {}",
        if granted { "granted" } else { "revoked" }
    );
    Ok(PermissionReply::Changed { workspace })
}

/// File extension of saved workspaces.
const WORKSPACE_EXTENSION: &str = "sorite-workspace";

/// A folder or file chosen natively; `None` when the user cancelled.
async fn pick_path(host: &Host, request: DialogRequest) -> Result<Option<PathBuf>, BridgeError> {
    match host.ask(request).await {
        DialogAnswer::Folder(path) | DialogAnswer::File(path) => Ok(path),
        DialogAnswer::Confirmed(_) => Ok(None),
        DialogAnswer::Unavailable(reason) => Err(BridgeError::Refused(reason)),
    }
}

#[tauri::command]
async fn list_commands(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<CommandInfo>, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.list_commands()))
        .await
}

#[tauri::command]
async fn execute_command(
    host: State<'_, Host>,
    args: ExecuteArgs,
) -> Result<CommandRun, BridgeError> {
    let ExecuteArgs {
        generation,
        id,
        doc,
        invocation,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.execute_command_in(&id, doc.as_deref(), invocation.unwrap_or_default())
        })
        .await
}

#[tauri::command]
async fn workbench_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<WorkbenchInfo, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.workbench_info()))
        .await
}

#[tauri::command]
async fn save_layout(host: State<'_, Host>, args: LayoutArgs) -> Result<WireLayout, BridgeError> {
    let LayoutArgs { generation, layout } = args;
    host.owner
        .call(&generation, move |o| o.save_layout(layout))
        .await
}

/// Reopen a folder from the recent list (the user picked it in the
/// launcher). Unsaved documents are reported as for Open Folder.
#[tauri::command]
async fn open_recent(
    host: State<'_, Host>,
    args: RecentArgs,
) -> Result<WorkspaceSwitch, BridgeError> {
    let RecentArgs {
        generation,
        index,
        force,
    } = args;
    let reply = host
        .owner
        .call(&generation, move |o| o.open_recent(index, force))
        .await?;
    if let WorkspaceSwitch::Opened { workspace } = &reply {
        log::info!("workspace switched to {}", workspace.name);
    }
    Ok(reply)
}

/// Largest request (argument object) a command accepts, in bytes of its
/// content, unless [`request_limit`] names a larger one. Arguments are held
/// in memory while a request waits for the session owner, so every request
/// is bounded before its command runs; queued document edits are bounded
/// in total as well ([`MAX_QUEUED_PAYLOAD_BYTES`]).
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// Largest request accepted by `command`.
pub fn request_limit(command: &str) -> usize {
    match command {
        // Document edits (pastes, replace-all) are the only large requests.
        "sync_document" => MAX_QUEUED_PAYLOAD_BYTES,
        // A large paste into a terminal.
        "terminal_input" => 4 * 1024 * 1024,
        // Self-test reports (self-test mode only).
        "selftest_report" => 8 * 1024 * 1024,
        _ => MAX_REQUEST_BYTES,
    }
}

/// Content bytes of a request body, counting up to `limit + 1` (the walk
/// stops once the limit is exceeded). Strings and keys count their UTF-8
/// length, every other value a few bytes, so the estimate tracks memory
/// held rather than the JSON text.
pub fn request_bytes(body: &tauri::ipc::InvokeBody, limit: usize) -> usize {
    use serde_json::Value;
    match body {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.len(),
        tauri::ipc::InvokeBody::Json(value) => {
            let mut total = 0usize;
            let mut stack = vec![value];
            while let Some(v) = stack.pop() {
                total = total.saturating_add(8);
                match v {
                    Value::String(s) => total = total.saturating_add(s.len()),
                    Value::Array(items) => stack.extend(items.iter()),
                    Value::Object(map) => {
                        for (key, item) in map {
                            total = total.saturating_add(key.len());
                            stack.push(item);
                        }
                    }
                    Value::Null | Value::Bool(_) | Value::Number(_) => {}
                }
                if total > limit {
                    break;
                }
            }
            total
        }
    }
}

/// Refuse oversized requests before their command runs (and before their
/// arguments wait in the owner's queue).
fn limit_request_size<R: Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let limit = request_limit(invoke.message.command());
        if request_bytes(invoke.message.payload(), limit) > limit {
            invoke
                .resolver
                .reject(BridgeError::invalid("request too large"));
            return true;
        }
        handler(invoke)
    }
}

#[tauri::command]
async fn sync_document(host: State<'_, Host>, args: SyncArgs) -> Result<SyncReply, BridgeError> {
    let SyncArgs {
        generation,
        doc,
        base,
        txn,
        updates,
    } = args;
    // Held until the job has run (or is dropped unrun): bounds the edits
    // waiting in the owner's queue across all requests.
    let permit = host
        .owner
        .reserve_payload(sorite_session_host::documents::sync_payload_bytes(&updates))?;
    host.owner
        .call(&generation, move |o| {
            let _permit = permit;
            o.sync_document(&doc, &base, txn.as_deref(), updates)
        })
        .await
}

#[tauri::command]
async fn undo(host: State<'_, Host>, args: RevisionArgs) -> Result<SyncReply, BridgeError> {
    let RevisionArgs {
        generation,
        doc,
        base,
        txn,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.history(&doc, &base, txn.as_deref(), false)
        })
        .await
}

#[tauri::command]
async fn redo(host: State<'_, Host>, args: RevisionArgs) -> Result<SyncReply, BridgeError> {
    let RevisionArgs {
        generation,
        doc,
        base,
        txn,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.history(&doc, &base, txn.as_deref(), true)
        })
        .await
}

#[tauri::command]
async fn save_document(
    host: State<'_, Host>,
    args: RevisionArgs,
) -> Result<SyncReply, BridgeError> {
    let RevisionArgs {
        generation,
        doc,
        base,
        txn,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.save_document(&doc, &base, txn.as_deref())
        })
        .await
}

#[tauri::command]
async fn probe_transaction(
    host: State<'_, Host>,
    args: ProbeArgs,
) -> Result<TxnProbe, BridgeError> {
    let ProbeArgs {
        generation,
        doc,
        txn,
    } = args;
    host.owner
        .call(&generation, move |o| o.probe_transaction(&doc, &txn))
        .await
}

#[tauri::command]
async fn document_digest(host: State<'_, Host>, args: DocArgs) -> Result<Digest, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.document_digest(&doc))
        .await
}

#[tauri::command]
async fn document_diagnostics(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::diagnostics::DiagnosticsReply, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.document_diagnostics(&doc))
        .await
}

#[tauri::command]
async fn problems(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::diagnostics::ProblemsReply, BridgeError> {
    host.owner.call(&args.generation, |o| o.problems()).await
}

#[tauri::command]
async fn find_in_document(
    host: State<'_, Host>,
    args: FindArgs,
) -> Result<sorite_session_host::editing::FindReply, BridgeError> {
    let FindArgs {
        generation,
        doc,
        query,
    } = args;
    host.owner
        .call(&generation, move |o| o.find_in_document(&doc, &query))
        .await
}

#[tauri::command]
async fn semantic_request(
    host: State<'_, Host>,
    args: SemanticArgs,
) -> Result<sorite_session_host::semantics::SemanticReply, BridgeError> {
    let SemanticArgs {
        generation,
        doc,
        revision,
        request,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.semantic_request(&doc, &revision, &request)
        })
        .await
}

#[tauri::command]
async fn semantic_action(
    host: State<'_, Host>,
    args: SemanticActionArgs,
) -> Result<(), BridgeError> {
    let SemanticActionArgs {
        generation,
        doc,
        action,
    } = args;
    host.owner
        .call(&generation, move |o| o.semantic_action(&doc, &action))
        .await
}

#[tauri::command]
async fn semantic_state(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::semantics::SemanticState, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.semantic_state(&doc))
        .await
}

#[tauri::command]
async fn semantic_outline(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<Option<sorite_session_host::semantics::WireOutline>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.semantic_outline(&doc))
        .await
}

#[tauri::command]
async fn inspection(host: State<'_, Host>, args: InspectionArgs) -> Result<(), BridgeError> {
    let InspectionArgs { generation, action } = args;
    host.owner
        .call(&generation, move |o| o.inspection(&action))
        .await
}

#[tauri::command]
async fn semantic_templates(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<Vec<sorite_session_host::semantics::WireTemplate>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.semantic_templates(&doc))
        .await
}

#[tauri::command]
async fn semantic_tokens(
    host: State<'_, Host>,
    args: LinesArgs,
) -> Result<Option<sorite_session_host::semantics::WireTokens>, BridgeError> {
    let LinesArgs {
        generation,
        doc,
        from_line,
        to_line,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.semantic_tokens(&doc, from_line, to_line)
        })
        .await
}

#[tauri::command]
async fn locations(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Option<sorite_session_host::navigation::LocationsReply>, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.locations()))
        .await
}

#[tauri::command]
async fn location_action(
    host: State<'_, Host>,
    args: LocationActionArgs,
) -> Result<(), BridgeError> {
    let LocationActionArgs { generation, action } = args;
    host.owner
        .call(&generation, move |o| o.location_action(&action))
        .await
}

#[tauri::command]
async fn attach_document(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<OpenedDocument, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.attach_document(&doc))
        .await
}

#[tauri::command]
async fn review_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Option<sorite_session_host::navigation::WireReview>, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.review_state()))
        .await
}

#[tauri::command]
async fn review_answer(
    host: State<'_, Host>,
    args: ReviewAnswerArgs,
) -> Result<sorite_session_host::navigation::ReviewOutcome, BridgeError> {
    let ReviewAnswerArgs {
        generation,
        apply,
        rejected,
    } = args;
    host.owner
        .call(&generation, move |o| o.review_answer(apply, &rejected))
        .await
}

#[tauri::command]
async fn appearance(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::appearance::Appearance, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.appearance()))
        .await
}

#[tauri::command]
async fn set_theme(
    host: State<'_, Host>,
    args: ThemeArgs,
) -> Result<sorite_session_host::appearance::Appearance, BridgeError> {
    let ThemeArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.set_theme(&id))
        .await
}

#[tauri::command]
async fn document_decorations(
    host: State<'_, Host>,
    args: LinesArgs,
) -> Result<sorite_session_host::appearance::DecorationsReply, BridgeError> {
    let LinesArgs {
        generation,
        doc,
        from_line,
        to_line,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.document_decorations(&doc, from_line, to_line)
        })
        .await
}

#[tauri::command]
async fn breakpoints(host: State<'_, Host>, args: DocArgs) -> Result<Vec<u32>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.breakpoints(&doc))
        .await
}

#[tauri::command]
async fn list_folder(
    host: State<'_, Host>,
    args: PathArgs,
) -> Result<sorite_session_host::files::FolderReply, BridgeError> {
    let PathArgs { generation, path } = args;
    let root = path.is_empty();
    let reply = host
        .owner
        .call(&generation, move |o| o.list_folder(&path))
        .await?;
    if root && let sorite_session_host::files::FolderReply::Listed { entries, .. } = &reply {
        // The window checks wait for this line before clicking a file.
        log::info!("files listed: {}", entries.len());
    }
    Ok(reply)
}

#[tauri::command]
async fn create_entry(
    host: State<'_, Host>,
    args: CreateArgs,
) -> Result<sorite_session_host::files::FileOpReply, BridgeError> {
    let CreateArgs {
        generation,
        dir,
        name,
        folder,
    } = args;
    host.owner
        .call(&generation, move |o| o.create_entry(&dir, &name, folder))
        .await
}

#[tauri::command]
async fn rename_entry(
    host: State<'_, Host>,
    args: RenameArgs,
) -> Result<sorite_session_host::files::FileOpReply, BridgeError> {
    let RenameArgs {
        generation,
        path,
        name,
    } = args;
    host.owner
        .call(&generation, move |o| o.rename_entry(&path, &name))
        .await
}

#[tauri::command]
async fn delete_entry(
    host: State<'_, Host>,
    args: DeleteArgs,
) -> Result<sorite_session_host::files::FileOpReply, BridgeError> {
    let DeleteArgs {
        generation,
        path,
        discard,
    } = args;
    host.owner
        .call(&generation, move |o| o.delete_entry(&path, discard))
        .await
}

#[tauri::command]
async fn quick_open(
    host: State<'_, Host>,
    args: QuickOpenArgs,
) -> Result<sorite_session_host::search::QuickOpenReply, BridgeError> {
    let QuickOpenArgs {
        generation,
        query,
        limit,
    } = args;
    host.owner
        .call(&generation, move |o| o.quick_open(&query, limit))
        .await
}

#[tauri::command]
async fn search_workspace(host: State<'_, Host>, args: SearchArgs) -> Result<(), BridgeError> {
    let SearchArgs { generation, query } = args;
    host.owner
        .call(&generation, move |o| o.search_workspace(&query))
        .await
}

#[tauri::command]
async fn cancel_search(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.cancel_search();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn presentation(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::presentation::WirePresentation, BridgeError> {
    host.owner
        .call(&args.generation, |o| Ok(o.presentation()))
        .await
}

#[tauri::command]
async fn view_data_request(
    host: State<'_, Host>,
    args: ViewDataArgs,
) -> Result<sorite_session_host::presentation::WireViewData, BridgeError> {
    let ViewDataArgs {
        generation,
        view,
        page,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.view_data_request(&view, page.as_deref())
        })
        .await
}

#[tauri::command]
async fn view_data(
    host: State<'_, Host>,
    args: ViewArgs,
) -> Result<sorite_session_host::presentation::WireViewData, BridgeError> {
    let ViewArgs { generation, view } = args;
    host.owner
        .call(&generation, move |o| Ok(o.view_data(&view)))
        .await
}

#[tauri::command]
async fn view_data_release(host: State<'_, Host>, args: ViewArgs) -> Result<(), BridgeError> {
    let ViewArgs { generation, view } = args;
    host.owner
        .call(&generation, move |o| {
            o.view_data_release(&view);
            Ok(())
        })
        .await
}

#[tauri::command]
async fn history_state(
    host: State<'_, Host>,
    args: HistoryPathArgs,
) -> Result<sorite_session_host::history::WireHistory, BridgeError> {
    let HistoryPathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.history_state(&path))
        .await
}

#[tauri::command]
async fn set_history_enabled(
    host: State<'_, Host>,
    args: HistoryEnabledArgs,
) -> Result<(), BridgeError> {
    let HistoryEnabledArgs {
        generation,
        folder,
        enabled,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.set_history_enabled(&folder, enabled)
        })
        .await
}

#[tauri::command]
async fn history_text(
    host: State<'_, Host>,
    args: HistoryIdArgs,
) -> Result<sorite_session_host::history::WireHistoryText, BridgeError> {
    let HistoryIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.history_text(&id))
        .await
}

#[tauri::command]
async fn history_restore(
    host: State<'_, Host>,
    args: HistoryRestoreArgs,
) -> Result<(), BridgeError> {
    let HistoryRestoreArgs {
        generation,
        path,
        id,
    } = args;
    host.owner
        .call(&generation, move |o| o.history_restore(&path, &id))
        .await
}

#[tauri::command]
async fn vcs_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::vcs::WireVcsState, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner.call(&generation, move |o| o.vcs_state()).await
}

#[tauri::command]
async fn toolchain_list(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::toolchains::WireToolchains, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| o.toolchain_list())
        .await
}

#[tauri::command]
async fn toolchain_rediscover(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| o.toolchain_rediscover())
        .await
}

#[tauri::command]
async fn toolchain_requirements(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::toolchains::WireRequirements, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| o.toolchain_requirements())
        .await
}

#[tauri::command]
async fn toolchain_select(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainSelectArgs,
) -> Result<(), BridgeError> {
    let sorite_session_host::contract::ToolchainSelectArgs {
        generation,
        project,
        tool,
        index,
        executable,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.toolchain_select(&project, &tool, index, executable.as_deref())
        })
        .await
}

/// Set the user's override for a tool: the path comes from the native
/// file picker, never from the page. `clear` removes the one set here.
#[tauri::command]
async fn toolchain_override(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainOverrideArgs,
) -> Result<(), BridgeError> {
    let sorite_session_host::contract::ToolchainOverrideArgs {
        generation,
        tool,
        clear,
    } = args;
    // A stale session is refused before any picker opens.
    host.owner.call(&generation, |_| Ok(())).await?;
    if tool.is_empty() || tool.len() > 64 {
        return Err(BridgeError::invalid("tool"));
    }
    let path = if clear {
        None
    } else {
        let Some(file) = pick_path(
            &host,
            DialogRequest::PickFile {
                title: format!("Choose {tool}"),
                start: None,
                extension: String::new(),
            },
        )
        .await?
        else {
            return Ok(());
        };
        Some(file)
    };
    host.owner
        .call(&generation, move |o| {
            o.toolchain_set_override(&tool, path.as_deref())
        })
        .await
}

#[tauri::command]
async fn toolchain_environment(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainEnvironmentArgs,
) -> Result<sorite_session_host::toolchains::WireTaskEnvironment, BridgeError> {
    let sorite_session_host::contract::ToolchainEnvironmentArgs {
        generation,
        project,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.toolchain_environment(project.as_deref())
        })
        .await
}

#[tauri::command]
async fn toolchain_managed(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::managed::WireManaged, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| o.toolchain_managed())
        .await
}

#[tauri::command]
async fn toolchain_plan(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainPlanArgs,
) -> Result<sorite_session_host::managed::WireInstallPlan, BridgeError> {
    let sorite_session_host::contract::ToolchainPlanArgs {
        generation,
        tool,
        version,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.toolchain_plan(&tool, version.as_deref())
        })
        .await
}

/// Install or repair a catalogued tool. The plan is shown in a native
/// confirmation naming the download host, unless consent for its source
/// was remembered; the page cannot confirm for the user.
#[tauri::command]
async fn toolchain_install(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainInstallArgs,
) -> Result<u64, BridgeError> {
    let sorite_session_host::contract::ToolchainInstallArgs {
        generation,
        tool,
        version,
        repair,
        remember,
    } = args;
    let (t, v) = (tool.clone(), version.clone());
    let plan = host
        .owner
        .call(&generation, move |o| o.toolchain_plan(&t, v.as_deref()))
        .await?;
    let confirmed = if plan.remembered {
        false
    } else {
        let title = if repair {
            "Repair Tool"
        } else {
            "Install Tool"
        };
        let message = sorite_session_host::managed::confirmation_text(&plan, repair);
        let button = if repair { "Repair" } else { "Install" };
        if !confirm(&host, title, message, button).await? {
            return Err(BridgeError::Refused(format!("{title}: cancelled")));
        }
        true
    };
    host.owner
        .call(&generation, move |o| {
            o.toolchain_install(&tool, version.as_deref(), repair, remember, confirmed)
        })
        .await
}

/// Remove a managed installation after a native confirmation.
#[tauri::command]
async fn toolchain_remove(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainRemoveArgs,
) -> Result<u64, BridgeError> {
    let sorite_session_host::contract::ToolchainRemoveArgs { generation, folder } = args;
    let f = folder.clone();
    host.owner
        .call(&generation, move |o| {
            o.toolchain_installed_key(&f).map(|_| ())
        })
        .await?;
    let message = format!("Sorite will delete the tool installed in {folder}.");
    if !confirm(&host, "Remove Tool", message, "Remove").await? {
        return Err(BridgeError::Refused("Remove Tool: cancelled".into()));
    }
    host.owner
        .call(&generation, move |o| o.toolchain_remove(&folder, true))
        .await
}

#[tauri::command]
async fn toolchain_manage(
    host: State<'_, Host>,
    args: sorite_session_host::contract::ToolchainManageArgs,
) -> Result<(), BridgeError> {
    let sorite_session_host::contract::ToolchainManageArgs { generation, action } = args;
    host.owner
        .call(&generation, move |o| o.toolchain_manage(action))
        .await
}

#[tauri::command]
async fn vcs_refresh(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner.call(&generation, move |o| o.vcs_refresh()).await
}

#[tauri::command]
async fn vcs_file_offer(
    host: State<'_, Host>,
    args: PathArgs,
) -> Result<Option<sorite_session_host::vcs_diff::WireFileOffer>, BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_file_offer(&path))
        .await
}

#[tauri::command]
async fn vcs_compare(host: State<'_, Host>, args: VcsCompareArgs) -> Result<String, BridgeError> {
    let VcsCompareArgs {
        generation,
        path,
        left,
        right,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_compare(&path, &left, &right))
        .await
}

#[tauri::command]
async fn vcs_comparison(
    host: State<'_, Host>,
    args: VcsComparisonArgs,
) -> Result<sorite_session_host::vcs_diff::WireComparison, BridgeError> {
    let VcsComparisonArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_comparison(&id))
        .await
}

#[tauri::command]
async fn vcs_close_comparison(
    host: State<'_, Host>,
    args: VcsComparisonArgs,
) -> Result<(), BridgeError> {
    let VcsComparisonArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_close_comparison(&id))
        .await
}

#[tauri::command]
async fn vcs_apply_change(host: State<'_, Host>, args: VcsApplyArgs) -> Result<(), BridgeError> {
    let VcsApplyArgs {
        generation,
        path,
        action,
        comparison,
        selection,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_apply_change(&path, &action, comparison.as_deref(), selection.as_ref())
        })
        .await
}

#[tauri::command]
async fn vcs_document_changes(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<Option<sorite_session_host::vcs_diff::WireDocumentChanges>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.vcs_document_changes(&doc))
        .await
}

#[tauri::command]
async fn vcs_operations(
    host: State<'_, Host>,
    args: PathArgs,
) -> Result<Vec<sorite_session_host::vcs_ops::WireOperationsOffer>, BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_operations(&path))
        .await
}

#[tauri::command]
async fn vcs_operation_choices(
    host: State<'_, Host>,
    args: VcsChoicesStartArgs,
) -> Result<String, BridgeError> {
    let VcsChoicesStartArgs {
        generation,
        target,
        source,
        args,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_operation_choices(&target, &source, &args)
        })
        .await
}

#[tauri::command]
async fn vcs_choices(
    host: State<'_, Host>,
    args: VcsChoicesArgs,
) -> Result<sorite_session_host::vcs_ops::WireChoices, BridgeError> {
    let VcsChoicesArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_choices(&id))
        .await
}

#[tauri::command]
async fn vcs_plan_operation(
    host: State<'_, Host>,
    args: VcsPlanArgs,
) -> Result<sorite_session_host::vcs_ops::WirePlan, BridgeError> {
    let VcsPlanArgs {
        generation,
        target,
        operation,
        args,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_plan_operation(&target, &operation, &args)
        })
        .await
}

/// Run a reviewed plan. A plan that contacts a remote, deletes or
/// rewrites history is confirmed natively here first; the page cannot
/// mark it confirmed.
#[tauri::command]
async fn vcs_run_operation(host: State<'_, Host>, args: VcsRunArgs) -> Result<String, BridgeError> {
    let VcsRunArgs { generation, plan } = args;
    let id = plan.clone();
    let approval = host
        .owner
        .call(&generation, move |o| o.vcs_operation_approval(&id))
        .await?;
    let confirmed = match approval {
        Some((title, message)) => {
            if !confirm(&host, &title, message, &title).await? {
                return Err(BridgeError::Refused(format!("{title}: cancelled")));
            }
            true
        }
        None => false,
    };
    host.owner
        .call(&generation, move |o| o.vcs_run_operation(&plan, confirmed))
        .await
}

#[tauri::command]
async fn vcs_cancel_operation(
    host: State<'_, Host>,
    args: VcsCancelRunArgs,
) -> Result<bool, BridgeError> {
    let VcsCancelRunArgs { generation, run } = args;
    host.owner
        .call(&generation, move |o| o.vcs_cancel_operation(&run))
        .await
}

#[tauri::command]
async fn vcs_open_history(
    host: State<'_, Host>,
    args: VcsOpenHistoryArgs,
) -> Result<String, BridgeError> {
    let VcsOpenHistoryArgs {
        generation,
        repository,
        path,
        is_dir,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_open_history(repository.as_deref(), path.as_deref(), is_dir)
        })
        .await
}

#[tauri::command]
async fn vcs_history(
    host: State<'_, Host>,
    args: VcsHistoryArgs,
) -> Result<sorite_session_host::vcs_history::WireVcsHistory, BridgeError> {
    let VcsHistoryArgs {
        generation,
        id,
        from,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_history(&id, from))
        .await
}

#[tauri::command]
async fn vcs_history_more(
    host: State<'_, Host>,
    args: VcsHistoryIdArgs,
) -> Result<(), BridgeError> {
    let VcsHistoryIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_history_more(&id))
        .await
}

#[tauri::command]
async fn vcs_history_filter(
    host: State<'_, Host>,
    args: VcsHistoryFilterArgs,
) -> Result<(), BridgeError> {
    let VcsHistoryFilterArgs {
        generation,
        id,
        filter,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_history_filter(&id, &filter))
        .await
}

#[tauri::command]
async fn vcs_close_history(
    host: State<'_, Host>,
    args: VcsHistoryIdArgs,
) -> Result<(), BridgeError> {
    let VcsHistoryIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_close_history(&id))
        .await
}

#[tauri::command]
async fn vcs_revision(
    host: State<'_, Host>,
    args: VcsRevisionArgs,
) -> Result<sorite_session_host::vcs_history::WireRevisionDetail, BridgeError> {
    let VcsRevisionArgs {
        generation,
        repository,
        revision,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_revision(&repository, &revision))
        .await
}

#[tauri::command]
async fn vcs_compare_revision_change(
    host: State<'_, Host>,
    args: VcsRevisionChangeArgs,
) -> Result<String, BridgeError> {
    let VcsRevisionChangeArgs {
        generation,
        repository,
        revision,
        index,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_compare_revision_change(&repository, &revision, index)
        })
        .await
}

#[tauri::command]
async fn vcs_annotate(host: State<'_, Host>, args: VcsAnnotateArgs) -> Result<(), BridgeError> {
    let VcsAnnotateArgs {
        generation,
        doc,
        on,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_annotate(&doc, on))
        .await
}

#[tauri::command]
async fn vcs_annotation(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::vcs_history::WireAnnotation, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.vcs_annotation(&doc))
        .await
}

#[tauri::command]
async fn vcs_annotate_revision(
    host: State<'_, Host>,
    args: VcsAnnotateRevisionArgs,
) -> Result<String, BridgeError> {
    let VcsAnnotateRevisionArgs {
        generation,
        path,
        revision,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_annotate_revision(&path, &revision)
        })
        .await
}

#[tauri::command]
async fn vcs_revision_annotation(
    host: State<'_, Host>,
    args: VcsHistoryIdArgs,
) -> Result<sorite_session_host::vcs_history::WireRevisionAnnotation, BridgeError> {
    let VcsHistoryIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_revision_annotation(&id))
        .await
}

#[tauri::command]
async fn vcs_open_merge(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_open_merge(&path))
        .await
}

#[tauri::command]
async fn vcs_merge(
    host: State<'_, Host>,
    args: PathArgs,
) -> Result<sorite_session_host::vcs_merge::WireMerge, BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_merge(&path))
        .await
}

#[tauri::command]
async fn vcs_merge_reset(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_merge_reset(&path))
        .await
}

#[tauri::command]
async fn vcs_merge_resolve(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_merge_resolve(&path))
        .await
}

#[tauri::command]
async fn vcs_close_merge(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_close_merge(&path))
        .await
}

#[tauri::command]
async fn vcs_merge_take(host: State<'_, Host>, args: VcsMergeTakeArgs) -> Result<(), BridgeError> {
    let VcsMergeTakeArgs {
        generation,
        path,
        block,
        take,
        revision,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.vcs_merge_take(&path, block, &take, &revision)
        })
        .await
}

#[tauri::command]
async fn vcs_open_folder(
    host: State<'_, Host>,
    args: VcsOpenFolderArgs,
) -> Result<(), BridgeError> {
    let VcsOpenFolderArgs {
        generation,
        path,
        folder,
    } = args;
    host.owner
        .call(&generation, move |o| o.vcs_open_folder(&path, &folder))
        .await
}

#[tauri::command]
async fn vcs_close_revision_annotation(
    host: State<'_, Host>,
    args: VcsHistoryIdArgs,
) -> Result<(), BridgeError> {
    let VcsHistoryIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_close_revision_annotation(&id))
        .await
}

#[tauri::command]
async fn vcs_operation_runs(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<sorite_session_host::vcs_ops::WireOperationRun>, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.vcs_operation_runs()))
        .await
}

#[tauri::command]
async fn vcs_changes(
    host: State<'_, Host>,
    args: VcsRepoArgs,
) -> Result<Vec<sorite_session_host::vcs::WireVcsChange>, BridgeError> {
    let VcsRepoArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.vcs_changes(&id))
        .await
}

#[tauri::command]
async fn vcs_explain_ignore(
    host: State<'_, Host>,
    args: PathArgs,
) -> Result<Option<sorite_session_host::vcs::WireIgnoreExplanation>, BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_explain_ignore(&path))
        .await
}

#[tauri::command]
async fn vcs_ignore(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.vcs_ignore(&path))
        .await
}

#[tauri::command]
async fn history_deleted(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::history::WireDeletedFiles, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| o.history_deleted())
        .await
}

#[tauri::command]
async fn clear_history(host: State<'_, Host>, args: HistoryFolderArgs) -> Result<(), BridgeError> {
    let HistoryFolderArgs { generation, folder } = args;
    host.owner
        .call(&generation, move |o| o.clear_history(&folder))
        .await
}

#[tauri::command]
async fn file_operation(
    host: State<'_, Host>,
    args: FileOperationArgs,
) -> Result<sorite_session_host::files::FileOpReply, BridgeError> {
    let FileOperationArgs {
        generation,
        title,
        ops,
    } = args;
    host.owner
        .call(&generation, move |o| o.file_operation(&title, &ops))
        .await
}

#[tauri::command]
async fn file_operations(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<sorite_session_host::history::WireFileOperation>, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.file_operations()))
        .await
}

#[tauri::command]
async fn undo_file_operation(
    host: State<'_, Host>,
    args: FileOperationIdArgs,
) -> Result<(), BridgeError> {
    let FileOperationIdArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.undo_file_operation(&id))
        .await
}

#[tauri::command]
async fn symbol_search(host: State<'_, Host>, args: SymbolQueryArgs) -> Result<u32, BridgeError> {
    let SymbolQueryArgs { generation, query } = args;
    host.owner
        .call(&generation, move |o| o.symbol_search(&query))
        .await
}

#[tauri::command]
async fn cancel_symbol_search(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.cancel_symbol_search();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn symbol_results(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Option<sorite_session_host::search::WireSymbols>, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.symbol_results()))
        .await
}

#[tauri::command]
async fn open_symbol(host: State<'_, Host>, args: OpenSymbolArgs) -> Result<(), BridgeError> {
    let OpenSymbolArgs {
        generation,
        query_generation,
        index,
    } = args;
    host.owner
        .call(&generation, move |o| o.open_symbol(query_generation, index))
        .await
}

#[tauri::command]
async fn search_results(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::search::WireSearch, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.search_results()))
        .await
}

#[tauri::command]
async fn check_external_changes(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.check_external_changes();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn disk_state(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::disk::WireDiskState, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.disk_state(&doc))
        .await
}

#[tauri::command]
async fn keep_buffer(host: State<'_, Host>, args: DocArgs) -> Result<(), BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.keep_buffer(&doc))
        .await
}

#[tauri::command]
async fn schema_download(host: State<'_, Host>, args: DocArgs) -> Result<String, BridgeError> {
    let DocArgs { generation, doc } = args;
    let id = doc.clone();
    let url = host
        .owner
        .call(&generation, move |o| o.schema_download_url(&id))
        .await?
        .ok_or_else(|| BridgeError::Refused("this file has no schema to download".into()))?;
    let message = format!(
        "Sorite will download the schema at {url} and the schemas it references, and keep them in its \
         cache. Nothing from your files is sent."
    );
    if !confirm(&host, "Download Schema", message, "Download").await? {
        return Err(BridgeError::Refused("Download Schema: cancelled".into()));
    }
    host.owner
        .call(&generation, move |o| o.schema_download(&doc, true))
        .await
}

#[tauri::command]
async fn markdown_preview(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<Option<sorite_session_host::languages::WireMarkdownPreview>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.markdown_preview(&doc))
        .await
}

#[tauri::command]
async fn markdown_follow_link(
    host: State<'_, Host>,
    args: MarkdownLinkArgs,
) -> Result<(), BridgeError> {
    let MarkdownLinkArgs {
        generation,
        doc,
        dest,
    } = args;
    host.owner
        .call(&generation, move |o| o.markdown_follow_link(&doc, &dest))
        .await
}

#[tauri::command]
async fn language_status(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::languages::WireLanguageStatus, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.language_status(&doc))
        .await
}

#[tauri::command]
async fn task_list(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::tasks::TaskListReply, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner.call(&generation, move |o| o.task_list()).await
}

#[tauri::command]
async fn run_task(host: State<'_, Host>, args: TaskArgs) -> Result<String, BridgeError> {
    let TaskArgs { generation, task } = args;
    host.owner
        .call(&generation, move |o| o.run_task(&task))
        .await
}

#[tauri::command]
async fn run_task_action(
    host: State<'_, Host>,
    args: TaskActionArgs,
) -> Result<String, BridgeError> {
    let TaskActionArgs {
        generation,
        action,
        doc,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.run_task_action(action, doc.as_deref())
        })
        .await
}

#[tauri::command]
async fn cancel_task(host: State<'_, Host>, args: RunArgs) -> Result<(), BridgeError> {
    let RunArgs { generation, run } = args;
    host.owner
        .call(&generation, move |o| o.cancel_task(&run))
        .await
}

#[tauri::command]
async fn run_results(
    host: State<'_, Host>,
    args: RunArgs,
) -> Result<sorite_session_host::tasks::RunResultsReply, BridgeError> {
    let RunArgs { generation, run } = args;
    host.owner
        .call(&generation, move |o| o.run_results(&run))
        .await
}

#[tauri::command]
async fn task_output(
    host: State<'_, Host>,
    args: TaskOutputArgs,
) -> Result<sorite_session_host::tasks::OutputChunkReply, BridgeError> {
    let TaskOutputArgs {
        generation,
        run,
        stream,
        offset,
    } = args;
    host.owner
        .call(&generation, move |o| o.task_output(&run, stream, &offset))
        .await
}

#[tauri::command]
async fn open_task_result(host: State<'_, Host>, args: TaskResultArgs) -> Result<(), BridgeError> {
    let TaskResultArgs {
        generation,
        run,
        kind,
        index,
    } = args;
    host.owner
        .call(&generation, move |o| o.open_task_result(&run, kind, index))
        .await
}

#[tauri::command]
async fn task_toolchain(
    host: State<'_, Host>,
    args: ProjectArgs,
) -> Result<sorite_session_host::tasks::ToolchainReply, BridgeError> {
    let ProjectArgs {
        generation,
        project,
    } = args;
    host.owner
        .call(&generation, move |o| o.task_toolchain(&project))
        .await
}

#[tauri::command]
async fn select_toolchain(
    host: State<'_, Host>,
    args: SelectToolchainArgs,
) -> Result<(), BridgeError> {
    let SelectToolchainArgs {
        generation,
        project,
        index,
    } = args;
    host.owner
        .call(&generation, move |o| o.select_toolchain(&project, index))
        .await
}

#[tauri::command]
async fn task_draft(
    host: State<'_, Host>,
    args: TaskArgs,
) -> Result<sorite_session_host::tasks::WireTaskDraft, BridgeError> {
    let TaskArgs { generation, task } = args;
    host.owner
        .call(&generation, move |o| o.task_draft(&task))
        .await
}

#[tauri::command]
async fn save_task(host: State<'_, Host>, args: SaveTaskArgs) -> Result<String, BridgeError> {
    let SaveTaskArgs { generation, draft } = args;
    host.owner
        .call(&generation, move |o| o.save_task(draft))
        .await
}

#[tauri::command]
async fn remove_task(host: State<'_, Host>, args: TaskArgs) -> Result<(), BridgeError> {
    let TaskArgs { generation, task } = args;
    host.owner
        .call(&generation, move |o| o.remove_task(&task))
        .await
}

#[tauri::command]
async fn open_terminal(
    host: State<'_, Host>,
    args: TerminalOpenArgs,
) -> Result<sorite_session_host::terminal::WireTerminal, BridgeError> {
    let TerminalOpenArgs {
        generation,
        rows,
        cols,
    } = args;
    host.owner
        .call(&generation, move |o| o.open_terminal(rows, cols))
        .await
}

#[tauri::command]
async fn terminal_list(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<sorite_session_host::terminal::WireTerminal>, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.terminal_list()))
        .await
}

#[tauri::command]
async fn terminal_screen(
    host: State<'_, Host>,
    args: TerminalArgs,
) -> Result<sorite_session_host::terminal::WireScreen, BridgeError> {
    let TerminalArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.terminal_screen(&id))
        .await
}

#[tauri::command]
async fn terminal_input(host: State<'_, Host>, args: TerminalInputArgs) -> Result<(), BridgeError> {
    let TerminalInputArgs {
        generation,
        id,
        input,
    } = args;
    host.owner
        .call(&generation, move |o| o.terminal_input(&id, &input))
        .await
}

#[tauri::command]
async fn terminal_resize(
    host: State<'_, Host>,
    args: TerminalResizeArgs,
) -> Result<(), BridgeError> {
    let TerminalResizeArgs {
        generation,
        id,
        rows,
        cols,
    } = args;
    host.owner
        .call(&generation, move |o| o.terminal_resize(&id, rows, cols))
        .await
}

#[tauri::command]
async fn terminal_scroll(
    host: State<'_, Host>,
    args: TerminalScrollArgs,
) -> Result<(), BridgeError> {
    let TerminalScrollArgs {
        generation,
        id,
        lines,
    } = args;
    host.owner
        .call(&generation, move |o| o.terminal_scroll(&id, lines))
        .await
}

#[tauri::command]
async fn close_terminal(host: State<'_, Host>, args: TerminalArgs) -> Result<(), BridgeError> {
    let TerminalArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.close_terminal(&id))
        .await
}

#[tauri::command]
async fn debug_targets(
    host: State<'_, Host>,
    args: DebugTargetsArgs,
) -> Result<Vec<sorite_session_host::debug::WireTargetOption>, BridgeError> {
    let DebugTargetsArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.debug_targets(doc.as_deref()))
        .await
}

#[tauri::command]
async fn debug_start(host: State<'_, Host>, args: DebugStartArgs) -> Result<String, BridgeError> {
    let DebugStartArgs { generation, target } = args;
    host.owner
        .call(&generation, move |o| o.debug_start(&target))
        .await
}

#[tauri::command]
async fn debug_action(host: State<'_, Host>, args: DebugActionArgs) -> Result<(), BridgeError> {
    let DebugActionArgs { generation, action } = args;
    host.owner
        .call(&generation, move |o| o.debug_action(action))
        .await
}

#[tauri::command]
async fn debug_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::debug::DebugStateReply, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.debug_state()))
        .await
}

#[tauri::command]
async fn debug_select_frame(
    host: State<'_, Host>,
    args: DebugFrameArgs,
) -> Result<(), BridgeError> {
    let DebugFrameArgs { generation, frame } = args;
    host.owner
        .call(&generation, move |o| o.debug_select_frame(&frame))
        .await
}

#[tauri::command]
async fn debug_expand(host: State<'_, Host>, args: DebugReferenceArgs) -> Result<(), BridgeError> {
    let DebugReferenceArgs {
        generation,
        reference,
    } = args;
    host.owner
        .call(&generation, move |o| o.debug_expand(&reference))
        .await
}

#[tauri::command]
async fn debug_collapse(
    host: State<'_, Host>,
    args: DebugReferenceArgs,
) -> Result<(), BridgeError> {
    let DebugReferenceArgs {
        generation,
        reference,
    } = args;
    host.owner
        .call(&generation, move |o| o.debug_collapse(&reference))
        .await
}

#[tauri::command]
async fn debug_children(
    host: State<'_, Host>,
    args: DebugReferenceArgs,
) -> Result<sorite_session_host::debug::ChildrenReply, BridgeError> {
    let DebugReferenceArgs {
        generation,
        reference,
    } = args;
    host.owner
        .call(&generation, move |o| o.debug_children(&reference))
        .await
}

#[tauri::command]
async fn debug_add_watch(
    host: State<'_, Host>,
    args: DebugExpressionArgs,
) -> Result<String, BridgeError> {
    let DebugExpressionArgs {
        generation,
        expression,
    } = args;
    host.owner
        .call(&generation, move |o| o.debug_add_watch(&expression))
        .await
}

#[tauri::command]
async fn debug_evaluate_watch(
    host: State<'_, Host>,
    args: DebugWatchArgs,
) -> Result<(), BridgeError> {
    let DebugWatchArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.debug_evaluate_watch(&id))
        .await
}

#[tauri::command]
async fn debug_remove_watch(
    host: State<'_, Host>,
    args: DebugWatchArgs,
) -> Result<(), BridgeError> {
    let DebugWatchArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.debug_remove_watch(&id))
        .await
}

#[tauri::command]
async fn set_prediction(host: State<'_, Host>, args: PredictionArgs) -> Result<(), BridgeError> {
    let PredictionArgs {
        generation,
        enabled,
        language,
        language_value,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.set_prediction(enabled, language.map(|l| (l, language_value)))
        })
        .await
}

#[tauri::command]
async fn ai_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::ai::AiStateReply, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.ai_state()))
        .await
}

#[tauri::command]
async fn ai_set_enabled(host: State<'_, Host>, args: AiEnabledArgs) -> Result<(), BridgeError> {
    let AiEnabledArgs {
        generation,
        enabled,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_set_enabled(enabled);
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_ask(
    host: State<'_, Host>,
    args: AiAskArgs,
) -> Result<sorite_session_host::ai::AiStart, BridgeError> {
    let AiAskArgs {
        generation,
        purpose,
        text,
        doc,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_ask(purpose, &text, doc.as_deref())
        })
        .await
}

#[tauri::command]
async fn ai_command(
    host: State<'_, Host>,
    args: AiCommandArgs,
) -> Result<sorite_session_host::ai::AiStart, BridgeError> {
    let AiCommandArgs {
        generation,
        command,
        doc,
    } = args;
    host.owner
        .call(&generation, move |o| o.ai_command(command, doc.as_deref()))
        .await
}

#[tauri::command]
async fn ai_edit_selection(
    host: State<'_, Host>,
    args: AiEditArgs,
) -> Result<sorite_session_host::ai::AiStart, BridgeError> {
    let AiEditArgs {
        generation,
        instruction,
        doc,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_edit_selection(&instruction, doc.as_deref())
        })
        .await
}

#[tauri::command]
async fn ai_send(host: State<'_, Host>, args: AiPreviewArgs) -> Result<bool, BridgeError> {
    let AiPreviewArgs { generation, id } = args;
    let preview = id.clone();
    let message = host
        .owner
        .call(&generation, move |o| o.ai_send_summary(&preview))
        .await?;
    if !confirm(&host, "Send this request?", message, "Send").await? {
        return Ok(false);
    }
    host.owner
        .call(&generation, move |o| o.ai_send_approved(&id))
        .await?;
    Ok(true)
}

#[tauri::command]
async fn ai_dismiss(host: State<'_, Host>, args: AiPreviewArgs) -> Result<(), BridgeError> {
    let AiPreviewArgs { generation, id } = args;
    host.owner
        .call(&generation, move |o| o.ai_dismiss(&id))
        .await
}

#[tauri::command]
async fn ai_cancel(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_cancel();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_retry(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::ai::AiStart, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.ai_retry()))
        .await
}

#[tauri::command]
async fn ai_clear(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner.call(&generation, move |o| o.ai_clear()).await
}

#[tauri::command]
async fn ai_attach(host: State<'_, Host>, args: AiAttachArgs) -> Result<(), BridgeError> {
    let AiAttachArgs {
        generation,
        kind,
        doc,
    } = args;
    host.owner
        .call(&generation, move |o| o.ai_attach(kind, doc.as_deref()))
        .await
}

#[tauri::command]
async fn ai_attach_file(host: State<'_, Host>, args: PathArgs) -> Result<(), BridgeError> {
    let PathArgs { generation, path } = args;
    host.owner
        .call(&generation, move |o| o.ai_attach_file(&path))
        .await
}

#[tauri::command]
async fn ai_remove_attachment(host: State<'_, Host>, args: AiIndexArgs) -> Result<(), BridgeError> {
    let AiIndexArgs { generation, index } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_remove_attachment(index as usize);
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_inline_request(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::ai::InlineReply, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.ai_inline_request(&doc))
        .await
}

#[tauri::command]
async fn ai_allow_inline(host: State<'_, Host>, args: GenerationArgs) -> Result<bool, BridgeError> {
    let GenerationArgs { generation } = args;
    let (destination, remote) = host
        .owner
        .call(&generation, |o| o.ai_inline_offer())
        .await?;
    let mut message = format!(
        "Each suggestion sends about 50 lines around the caret of the file you are editing to \
         {destination}. Ignored and secret files are never sent, and nothing is saved."
    );
    if remote {
        message.push_str(
            "\n\nThis provider is not on this computer. Automatic suggestions also need \
             `auto_remote = true` under [ai.inline].",
        );
    }
    message.push_str(
        "\n\nEnds when you close Sorite, switch folders, change permissions or choose \
         AI: Stop Inline Suggestions.",
    );
    if !confirm(
        &host,
        "Allow inline suggestions in this folder?",
        message,
        "Allow",
    )
    .await?
    {
        return Ok(false);
    }
    host.owner
        .call(&generation, |o| o.ai_allow_inline_approved())
        .await?;
    Ok(true)
}

#[tauri::command]
async fn ai_stop_inline(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_stop_inline();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_ghost(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<Option<sorite_session_host::ai::WireGhost>, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.ai_ghost(&doc))
        .await
}

#[tauri::command]
async fn ai_accept_ghost(host: State<'_, Host>, args: DocArgs) -> Result<bool, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.ai_accept_ghost(&doc))
        .await
}

#[tauri::command]
async fn ai_dismiss_ghost(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_dismiss_ghost();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_allow_debugger(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<bool, BridgeError> {
    let GenerationArgs { generation } = args;
    let destinations = host
        .owner
        .call(&generation, |o| o.ai_debugger_destinations())
        .await?;
    let message = format!(
        "When you ask a debugger question, the paused program's stack, the values of the \
         selected frame that were read without running program code, and Sorite's prediction \
         may be sent to:\n{}\n\nEach request is still previewed before it is sent. The AI \
         cannot evaluate expressions, step, pause, resume, change variables or set \
         breakpoints.\n\nEnds when you close Sorite, switch folders, change permissions or \
         choose AI: Stop Sharing Debugger State.",
        destinations
            .iter()
            .map(|d| format!("• {d}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    if !confirm(
        &host,
        "Allow sharing debugger state with AI?",
        message,
        "Allow",
    )
    .await?
    {
        return Ok(false);
    }
    host.owner
        .call(&generation, |o| o.ai_allow_debugger_approved())
        .await?;
    Ok(true)
}

#[tauri::command]
async fn ai_stop_debugger(host: State<'_, Host>, args: GenerationArgs) -> Result<(), BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_stop_debugger();
            Ok(())
        })
        .await
}

#[tauri::command]
async fn ai_agent_start(host: State<'_, Host>, args: AiAgentStartArgs) -> Result<(), BridgeError> {
    let AiAgentStartArgs {
        generation,
        objective,
        accept_unknown_cost,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.ai_agent_start(&objective, accept_unknown_cost)
        })
        .await
}

#[tauri::command]
async fn ai_agent_approve(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<bool, BridgeError> {
    let GenerationArgs { generation } = args;
    let (title, message) = host
        .owner
        .call(&generation, |o| o.ai_agent_approval())
        .await?;
    if !confirm(&host, &title, message, "Approve").await? {
        return Ok(false);
    }
    host.owner
        .call(&generation, |o| o.ai_agent_approve_approved())
        .await?;
    Ok(true)
}

/// Ask natively; `Ok(false)` when the user cancelled. No answer (an
/// unattended run, another dialog open) refuses the request.
async fn confirm(
    host: &Host,
    title: &str,
    message: String,
    accept: &str,
) -> Result<bool, BridgeError> {
    match host
        .ask(DialogRequest::Confirm {
            title: title.into(),
            message,
            accept: accept.into(),
        })
        .await
    {
        DialogAnswer::Confirmed(answer) => Ok(answer),
        DialogAnswer::Folder(_) | DialogAnswer::File(_) => Ok(false),
        DialogAnswer::Unavailable(reason) => Err(BridgeError::Refused(reason)),
    }
}

#[tauri::command]
async fn ai_agent_action(
    host: State<'_, Host>,
    args: AiAgentActionArgs,
) -> Result<(), BridgeError> {
    let AiAgentActionArgs { generation, action } = args;
    host.owner
        .call(&generation, move |o| o.ai_agent_action(action))
        .await
}

#[tauri::command]
async fn extensions_state(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<sorite_session_host::extensions::ExtensionsReply, BridgeError> {
    let GenerationArgs { generation } = args;
    host.owner
        .call(&generation, move |o| Ok(o.extensions_state()))
        .await
}

#[tauri::command]
async fn set_extension_enabled(
    host: State<'_, Host>,
    args: ExtensionToggleArgs,
) -> Result<(), BridgeError> {
    let ExtensionToggleArgs {
        generation,
        id,
        enabled,
    } = args;
    let wanted = id.clone();
    host.owner
        .call(&generation, move |o| {
            o.set_extension_enabled(&wanted, enabled)
        })
        .await?;
    if !enabled {
        return Ok(());
    }
    // Permissions it asks for are approved here, natively, never by the page.
    let asked = id.clone();
    let prompt = host
        .owner
        .call(&generation, move |o| Ok(o.extension_consent_prompt(&asked)))
        .await?;
    if let Some(prompt) = prompt {
        let title = prompt.title.clone();
        if !confirm(&host, &title, prompt.message, "Allow").await? {
            return Err(BridgeError::Refused(format!("{title}: not allowed")));
        }
        let shown = prompt.key;
        host.owner
            .call(&generation, move |o| o.grant_extension(&id, &shown))
            .await?;
    }
    Ok(())
}

#[tauri::command]
async fn toggle_breakpoint(
    host: State<'_, Host>,
    args: BreakpointArgs,
) -> Result<bool, BridgeError> {
    let BreakpointArgs {
        generation,
        doc,
        line,
    } = args;
    host.owner
        .call(&generation, move |o| o.toggle_breakpoint(&doc, line))
        .await
}

#[tauri::command]
async fn compare_with_disk(
    host: State<'_, Host>,
    args: DocArgs,
) -> Result<sorite_session_host::editing::CompareReply, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.compare_with_disk(&doc))
        .await
}

#[tauri::command]
async fn replace_in_document(
    host: State<'_, Host>,
    args: ReplaceArgs,
) -> Result<sorite_session_host::editing::ReplaceReply, BridgeError> {
    let ReplaceArgs {
        generation,
        doc,
        query,
        replacement,
        revision,
        at,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.replace_in_document(&doc, &query, &replacement, &revision, at)
        })
        .await
}

#[tauri::command]
async fn document_snapshot(host: State<'_, Host>, args: DocArgs) -> Result<Snapshot, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.document_snapshot(&doc))
        .await
}

#[tauri::command]
async fn document_state(host: State<'_, Host>, args: DocArgs) -> Result<WireState, BridgeError> {
    let DocArgs { generation, doc } = args;
    host.owner
        .call(&generation, move |o| o.document_state(&doc))
        .await
}

#[tauri::command]
async fn syntax_spans(host: State<'_, Host>, args: SpansArgs) -> Result<SpansReply, BridgeError> {
    let SpansArgs {
        generation,
        doc,
        from_line,
        to_line,
    } = args;
    host.owner
        .call(&generation, move |o| {
            o.syntax_spans(&doc, from_line, to_line)
        })
        .await
}

#[tauri::command]
async fn list_files(
    host: State<'_, Host>,
    args: GenerationArgs,
) -> Result<Vec<String>, BridgeError> {
    let files = host
        .owner
        .call(&args.generation, |o| o.list_files())
        .await?;
    log::info!("files listed: {}", files.len());
    Ok(files)
}

/// Record a named point in time (milliseconds since process start). With
/// `--perf-startup`, the `ready` mark prints the startup report and exits.
#[tauri::command]
async fn perf_mark<R: Runtime>(
    app: tauri::AppHandle<R>,
    host: State<'_, Host>,
    args: PerfMarkArgs,
) -> Result<(), BridgeError> {
    let PerfMarkArgs { name } = args;
    if name.len() > 64 {
        return Err(BridgeError::invalid("mark name too long"));
    }
    let ms = host.process_start.elapsed().as_secs_f64() * 1000.0;
    if host.args.selftest || host.args.perf_bridge || host.args.perf_workload.is_some() {
        // Progress of the self-test (so a hang shows where it stopped) and
        // perf-bridge checkpoints (an external driver samples memory).
        println!(
            "{{\"progress\":{},\"ms\":{ms:.0}}}",
            serde_json::Value::String(name.clone())
        );
    }
    if host.args.perf_bridge && name == "cycles done" {
        // Process-tree memory right after the open/close cycles.
        if let Some(memory) = process_tree_memory(std::process::id()) {
            println!(
                "{{\"metric\":\"memory_after_cycles\",\"frontend\":\"web\",\"processes\":{},\"rss_kib\":{},\"pss_kib\":{}}}",
                memory.processes.len(),
                memory.total_rss_kib(),
                memory
                    .total_pss_kib()
                    .map_or_else(|| "null".into(), |v| v.to_string()),
            );
        }
    }
    let mut marks = host.marks.lock().map_err(|_| BridgeError::SessionEnded)?;
    marks.push((name.clone(), ms));
    if host.args.perf_startup && name == "ready" {
        let memory = process_tree_memory(std::process::id());
        let fields: Vec<String> = marks
            .iter()
            .map(|(n, ms)| format!("\"{n}_ms\":{ms:.1}"))
            .collect();
        println!(
            "{{\"metric\":\"startup\",\"frontend\":\"web\",{},\"processes\":{},\"rss_kib\":{},\"pss_kib\":{}}}",
            fields.join(","),
            memory.as_ref().map_or(0, |m| m.processes.len()),
            memory.as_ref().map_or(0, |m| m.total_rss_kib()),
            memory
                .as_ref()
                .and_then(|m| m.total_pss_kib())
                .map_or_else(|| "null".into(), |v| v.to_string()),
        );
        app.exit(0);
    }
    Ok(())
}

/// A JSON report from the frontend's perf or self-test mode: printed as
/// one line on stdout, then the app exits (status 1 if it says `"ok":false`).
#[tauri::command]
async fn selftest_report<R: Runtime>(
    app: tauri::AppHandle<R>,
    host: State<'_, Host>,
    args: SelftestReportArgs,
) -> Result<(), BridgeError> {
    let SelftestReportArgs { report } = args;
    if !(host.args.selftest
        || host.args.compat
        || host.args.perf_bridge
        || host.args.perf_typing.is_some()
        || host.args.perf_workload.is_some())
    {
        return Err(BridgeError::Refused("not in a test mode".into()));
    }
    let line = report.to_string();
    if line.len() > 1024 * 1024 {
        return Err(BridgeError::invalid("report too large"));
    }
    println!("{line}");
    let failed = report.get("ok") == Some(&serde_json::Value::Bool(false));
    app.exit(i32::from(failed));
    Ok(())
}

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum QuitReply {
    /// Unsaved documents: the frontend asks the user, then calls again with
    /// `force` or `saveAll`.
    Unsaved {
        paths: Vec<String>,
    },
    /// `saveAll` could not save these; nothing was quit.
    SaveFailed {
        messages: Vec<String>,
    },
    Quitting,
}

#[tauri::command]
async fn quit<R: Runtime>(
    app: tauri::AppHandle<R>,
    host: State<'_, Host>,
    args: QuitArgs,
) -> Result<QuitReply, BridgeError> {
    let QuitArgs {
        generation,
        force,
        save_all,
    } = args;
    let reply = host
        .owner
        .call(&generation, move |o| {
            if save_all {
                let errors = o.ide.save_all();
                if !errors.is_empty() {
                    return Ok(QuitReply::SaveFailed {
                        messages: errors.iter().map(ToString::to_string).collect(),
                    });
                }
            }
            let unsaved = o.ide.unsaved_paths();
            if !unsaved.is_empty() && !force {
                return Ok(QuitReply::Unsaved {
                    paths: unsaved.iter().map(|p| o.relative_of(p)).collect(),
                });
            }
            o.request_quit();
            Ok(QuitReply::Quitting)
        })
        .await?;
    if matches!(reply, QuitReply::Quitting) {
        app.exit(0);
    }
    Ok(reply)
}

/// Run the app on `builder`, whose runtime (Wry, Servo, ...) the caller
/// chose. The shell is the same for every runtime.
pub fn run<R: Runtime>(builder: tauri::Builder<R>, args: Args, process_start: Instant) {
    run_with(builder, args, process_start, |_| Ok(()));
}

/// A host-specific step during setup, after the main window exists: the
/// Tauri 2 host applies its renderer choice there (see `renderer`).
pub type SetupHook<R> = fn(&mut tauri::App<R>) -> Result<(), Box<dyn std::error::Error>>;

/// [`run`], with a host-specific step during setup.
pub fn run_with<R: Runtime>(
    builder: tauri::Builder<R>,
    args: Args,
    process_start: Instant,
    host_setup: SetupHook<R>,
) {
    let app = build(builder, args, process_start, host_setup);
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            end_session(handle);
        }
    });
}

/// Stop language servers, tasks and terminals, and let starts in progress
/// finish. The last thing before the program exits.
pub fn end_session<R: Runtime>(handle: &tauri::AppHandle<R>) {
    let host = handle.state::<Host>();
    let generation = host.owner.generation().to_owned();
    let _ = host.owner.call_blocking(&generation, |o| {
        o.shutdown_now();
        Ok(())
    });
}

/// The app with its host state, commands and capabilities, not yet
/// running. Tests build it on Tauri's mock runtime to send the WebView's
/// IPC requests through the real handlers and permission checks.
pub fn build<R: Runtime>(
    builder: tauri::Builder<R>,
    args: Args,
    process_start: Instant,
    host_setup: SetupHook<R>,
) -> tauri::App<R> {
    let owner = OwnerHandle::start(OwnerOptions {
        config: args.config.clone(),
        workspace: args.path.clone(),
        capacity: None,
        contract_digest: Some(crate::contract::contract_digest()),
        ..Default::default()
    });
    let idle_memory = args.perf_idle_memory;
    let host = Host {
        owner,
        args,
        process_start,
        marks: Mutex::new(Vec::new()),
        connected: AtomicBool::new(false),
        switch_to_software: OnceLock::new(),
        probe_reported: AtomicBool::new(false),
        dialogs: OnceLock::new(),
        dialog_open: AtomicBool::new(false),
    };
    host.mark("owner_ready");
    builder
        .manage(host)
        .invoke_handler(limit_request_size(tauri::generate_handler![
            hello,
            subscribe,
            list_files,
            open_document,
            cancel_request,
            close_document,
            save_document_as,
            reload_document,
            switch_workspace,
            list_recoverable,
            recover_document,
            discard_recovery,
            set_workspace_permission,
            add_workspace_folder,
            remove_workspace_folder,
            move_workspace_folder,
            open_workspace_file,
            save_workspace_file,
            set_root_permission,
            list_commands,
            execute_command,
            workbench_state,
            save_layout,
            open_recent,
            sync_document,
            undo,
            redo,
            save_document,
            document_state,
            document_digest,
            document_diagnostics,
            problems,
            find_in_document,
            replace_in_document,
            compare_with_disk,
            appearance,
            set_theme,
            document_decorations,
            breakpoints,
            toggle_breakpoint,
            extensions_state,
            set_extension_enabled,
            ai_state,
            ai_set_enabled,
            ai_ask,
            ai_command,
            ai_edit_selection,
            ai_send,
            ai_dismiss,
            ai_cancel,
            ai_retry,
            ai_clear,
            ai_attach,
            ai_attach_file,
            ai_remove_attachment,
            ai_inline_request,
            ai_allow_inline,
            ai_stop_inline,
            ai_ghost,
            ai_accept_ghost,
            ai_dismiss_ghost,
            ai_allow_debugger,
            ai_stop_debugger,
            ai_agent_start,
            ai_agent_approve,
            ai_agent_action,
            debug_targets,
            debug_start,
            debug_action,
            debug_state,
            debug_select_frame,
            debug_expand,
            debug_collapse,
            debug_children,
            debug_add_watch,
            debug_evaluate_watch,
            debug_remove_watch,
            set_prediction,
            open_terminal,
            terminal_list,
            terminal_screen,
            terminal_input,
            terminal_resize,
            terminal_scroll,
            close_terminal,
            task_draft,
            save_task,
            remove_task,
            task_list,
            run_task,
            run_task_action,
            cancel_task,
            run_results,
            task_output,
            open_task_result,
            task_toolchain,
            select_toolchain,
            language_status,
            schema_download,
            markdown_preview,
            markdown_follow_link,
            check_external_changes,
            disk_state,
            keep_buffer,
            quick_open,
            search_workspace,
            cancel_search,
            search_results,
            symbol_search,
            cancel_symbol_search,
            symbol_results,
            open_symbol,
            history_state,
            presentation,
            view_data_request,
            view_data,
            view_data_release,
            vcs_state,
            vcs_refresh,
            toolchain_list,
            toolchain_rediscover,
            toolchain_requirements,
            toolchain_select,
            toolchain_override,
            toolchain_environment,
            toolchain_managed,
            toolchain_plan,
            toolchain_install,
            toolchain_remove,
            toolchain_manage,
            vcs_changes,
            vcs_explain_ignore,
            vcs_file_offer,
            vcs_compare,
            vcs_comparison,
            vcs_close_comparison,
            vcs_apply_change,
            vcs_document_changes,
            vcs_operations,
            vcs_operation_choices,
            vcs_choices,
            vcs_plan_operation,
            vcs_run_operation,
            vcs_cancel_operation,
            vcs_operation_runs,
            vcs_open_history,
            vcs_history,
            vcs_history_more,
            vcs_history_filter,
            vcs_close_history,
            vcs_revision,
            vcs_compare_revision_change,
            vcs_annotate,
            vcs_annotation,
            vcs_annotate_revision,
            vcs_revision_annotation,
            vcs_close_revision_annotation,
            vcs_open_merge,
            vcs_merge,
            vcs_merge_take,
            vcs_merge_reset,
            vcs_merge_resolve,
            vcs_close_merge,
            vcs_open_folder,
            vcs_ignore,
            set_history_enabled,
            history_text,
            history_restore,
            history_deleted,
            clear_history,
            file_operation,
            file_operations,
            undo_file_operation,
            list_folder,
            create_entry,
            rename_entry,
            delete_entry,
            semantic_request,
            semantic_action,
            semantic_state,
            semantic_outline,
            semantic_templates,
            inspection,
            semantic_tokens,
            locations,
            location_action,
            attach_document,
            review_state,
            review_answer,
            probe_transaction,
            document_snapshot,
            syntax_spans,
            perf_mark,
            renderer_report,
            selftest_report,
            quit
        ]))
        .setup(move |app| {
            app.state::<Host>().mark("host_setup");
            host_setup(app)?;
            if let Some(seconds) = idle_memory {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(seconds));
                    report_idle_memory(seconds);
                    handle.exit(0);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(true) = event {
                // As in the egui app: files changed by other programs are
                // checked when the window regains focus (in the background;
                // results arrive as events).
                let owner = window.state::<Host>().owner.clone();
                tauri::async_runtime::spawn(async move {
                    let generation = owner.generation().to_owned();
                    let _ = owner
                        .call(&generation, |o| {
                            o.check_external_changes();
                            Ok(())
                        })
                        .await;
                });
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                // The frontend flushes pending edits, asks about unsaved
                // documents and then calls `quit`.
                // Without a subscribed frontend nothing can flush: close.
                let host = window.state::<Host>();
                let generation = host.owner.generation().to_owned();
                let delivered = host
                    .owner
                    .call_blocking(&generation, |o| Ok(o.emit(Event::CloseRequested)))
                    .unwrap_or(false);
                if delivered {
                    api.prevent_close();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("build Tauri application")
}

fn report_idle_memory(seconds: u64) {
    if let Some(tree) = process_tree_memory(std::process::id()) {
        for p in &tree.processes {
            println!(
                "{{\"metric\":\"idle_memory_process\",\"pid\":{},\"name\":\"{}\",\"rss_kib\":{},\"pss_kib\":{}}}",
                p.pid,
                p.name,
                p.rss_kib,
                p.pss_kib.map_or_else(|| "null".into(), |v| v.to_string())
            );
        }
        println!(
            "{{\"metric\":\"idle_memory\",\"frontend\":\"web\",\"after_s\":{seconds},\"processes\":{},\"rss_kib\":{},\"pss_kib\":{}}}",
            tree.processes.len(),
            tree.total_rss_kib(),
            tree.total_pss_kib()
                .map_or_else(|| "null".into(), |v| v.to_string())
        );
    }
}

#[cfg(test)]
mod args_tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(
            std::iter::once("sorite-web")
                .chain(args.iter().copied())
                .map(String::from),
        )
    }

    #[test]
    fn version_is_printed_without_starting_anything() {
        assert!(parse(&["--version"]).unwrap().version);
        assert!(parse(&["-V"]).unwrap().version);
        let line = version_line();
        assert!(line.starts_with("Sorite "), "{line}");
        assert!(
            line.contains(ide_core::startup::build_info().version),
            "{line}"
        );
        assert!(line.ends_with("unsigned)"), "{line}");
    }

    #[test]
    fn a_workload_run_is_named_and_still_shows_dialogs() {
        let args = parse(&["--perf-workload", "open50", "ws"]).unwrap();
        assert_eq!(args.perf_workload.as_deref(), Some("open50"));
        // A driver answers the AI confirmation as a person would.
        assert!(!args.unattended());
        for bad in ["", "Open", "a/b", "x".repeat(33).as_str()] {
            assert!(parse(&["--perf-workload", bad]).is_err(), "{bad:?}");
        }
    }
}
