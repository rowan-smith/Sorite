//! Tauri wiring: the window, the command handlers and the perf hooks.
//!
//! Every handler forwards to the session owner ([`crate::owner`]). The
//! handlers are the complete list of what the WebView may ask for; the
//! capability file grants exactly these and no plugin.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use ide_core::metrics::process_tree_memory;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{Manager, RunEvent, Runtime, State, WindowEvent};

use crate::contract::{HelloArgs, PerfMarkArgs, QuitArgs, RendererReportArgs, SelftestReportArgs};
use crate::documents::{
    Digest, OpenedDocument, Snapshot, SpansReply, SyncReply, TxnProbe, WireState,
};
use crate::owner::{Hello, OwnerHandle, OwnerOptions};
use crate::protocol::{BridgeError, Event};
use sorite_session_host::contract::{
    CancelArgs, CloseArgs, DocArgs, GenerationArgs, OpenArgs, ProbeArgs, RevisionArgs, SpansArgs,
    SyncArgs,
};

/// Command-line options.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub path: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub perf_startup: bool,
    pub perf_idle_memory: Option<u64>,
    pub perf_typing: Option<usize>,
    pub selftest: bool,
    pub compat: bool,
    pub perf_bridge: bool,
    pub perf_cycles: Option<usize>,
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

Phase 2.5 feasibility candidate (Tauri + React + CodeMirror).

Options:
  --config <DIR>            Configuration directory (default: as the egui app)
  --perf-startup            Print startup timing as JSON once the editor is painted, then exit
  --perf-idle-memory <SECS> Print process-tree memory after SECS seconds, then exit
  --perf-typing <N>         Type N characters into the opened FILE, print timings, exit (no save)
  --selftest                Run the bridge self-test in the real WebView against the real core, exit
  --compat                  Run the in-page engine compatibility checks, print them, exit
  --perf-bridge             Measure open latency, edit+undo and open/close cycles in FOLDER, exit
  --perf-cycles <N>         Open and close the largest file in FOLDER N times, announcing memory checkpoints, exit
  --renderer <R>            Linux: auto (default; software compositing without a GPU), gpu, software
  --diag <A,B,...>          Measurement switches: no-blink, no-focus, no-active-line, no-gutter, no-spans,
                            no-scrollbar, no-overflow, no-editor, blank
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
            "-h" | "--help" => return Err(USAGE.into()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => out.path = Some(s.into()),
        }
    }
    Ok(out)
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
async fn sync_document(host: State<'_, Host>, args: SyncArgs) -> Result<SyncReply, BridgeError> {
    let SyncArgs {
        generation,
        doc,
        base,
        txn,
        updates,
    } = args;
    host.owner
        .call(&generation, move |o| {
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
    log::info!("files listed");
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
    if host.args.selftest || host.args.perf_bridge {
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
        || host.args.perf_typing.is_some())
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
    /// `force`.
    Unsaved {
        paths: Vec<String>,
    },
    Quitting,
}

#[tauri::command]
async fn quit<R: Runtime>(
    app: tauri::AppHandle<R>,
    host: State<'_, Host>,
    args: QuitArgs,
) -> Result<QuitReply, BridgeError> {
    let QuitArgs { generation, force } = args;
    let reply = host
        .owner
        .call(&generation, move |o| {
            let unsaved = o.ide.unsaved_paths();
            if !unsaved.is_empty() && !force {
                return Ok(QuitReply::Unsaved {
                    paths: unsaved.iter().map(|p| p.display().to_string()).collect(),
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
    let owner = OwnerHandle::start(OwnerOptions {
        config: args.config.clone(),
        workspace: args.path.clone(),
        capacity: None,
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
    };
    host.mark("owner_ready");
    let app = builder
        .manage(host)
        .invoke_handler(tauri::generate_handler![
            hello,
            subscribe,
            list_files,
            open_document,
            cancel_request,
            close_document,
            sync_document,
            undo,
            redo,
            save_document,
            document_state,
            document_digest,
            probe_transaction,
            document_snapshot,
            syntax_spans,
            perf_mark,
            renderer_report,
            selftest_report,
            quit
        ])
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
        .expect("build Tauri application");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            let host = handle.state::<Host>();
            let generation = host.owner.generation().to_owned();
            // Stop language servers, tasks and terminals before exiting.
            let _ = host.owner.call_blocking(&generation, |o| {
                o.shutdown_now();
                Ok(())
            });
        }
    });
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
