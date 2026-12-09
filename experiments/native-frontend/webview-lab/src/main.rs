//! Stage C4 of the frontend feasibility experiment.
//!
//! A native window (winit, no GTK of its own) stands in for a native
//! workbench. A Markdown preview is an on-demand WebView: created when
//! opened, destroyed when closed. Two arrangements are measured:
//!
//! * `--mode inproc`: the WebView is a child of the native window, in the
//!   same process (WebKitGTK is loaded into the workbench process).
//! * `--mode host`: the WebView lives in a separate preview host process
//!   that is ended when the preview closes. The workbench process never
//!   loads WebKit.
//!
//! Output is JSON lines. Memory is the proportional set size of the lab
//! process and every descendant.
#![cfg(target_os = "linux")]

use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'">
<style>body{font:15px/1.5 sans-serif;margin:2rem;max-width:46rem}code,pre{background:#eee;padding:.1rem .3rem}pre{padding:1rem}table{border-collapse:collapse}td,th{border:1px solid #999;padding:.2rem .6rem}</style>
</head><body>BODY
<script>requestAnimationFrame(()=>requestAnimationFrame(()=>window.ipc.postMessage('ready')))</script>
</body></html>"#;

/// A stand-in for a rendered Markdown document of a realistic size.
fn page() -> String {
    let mut body = String::from("<h1>Preview</h1>");
    for i in 0..120 {
        body.push_str(&format!(
            "<h2>Section {i}</h2><p>Paragraph with <em>emphasis</em>, <code>code</code> and a <a href=\"#s{i}\">link</a>. \
             The quick brown fox jumps over the lazy dog.</p><pre>fn section_{i}() -> usize {{ {i} }}</pre>\
             <table><tr><th>a</th><th>b</th></tr><tr><td>{i}</td><td>{}</td></tr></table>",
            i * 2
        ));
    }
    PAGE.replace("BODY", &body)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    InProc,
    Host,
    /// The isolated preview host itself: one window, one WebView.
    PreviewHost,
}

struct Args {
    mode: Mode,
    checkpoints: Vec<usize>,
    settle: Duration,
    hold: Duration,
    sandbox: bool,
}

fn args() -> Args {
    let mut a = Args { mode: Mode::InProc, checkpoints: vec![1, 20, 100], settle: Duration::from_secs(30), hold: Duration::from_millis(300), sandbox: true };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--mode" => {
                a.mode = match it.next().as_deref() {
                    Some("inproc") => Mode::InProc,
                    Some("host") => Mode::Host,
                    other => panic!("unknown mode {other:?}"),
                }
            }
            "--preview-host" => a.mode = Mode::PreviewHost,
            "--checkpoints" => a.checkpoints = it.next().unwrap().split(',').map(|n| n.parse().unwrap()).collect(),
            "--settle" => a.settle = Duration::from_secs_f64(it.next().unwrap().parse().unwrap()),
            "--hold-ms" => a.hold = Duration::from_millis(it.next().unwrap().parse().unwrap()),
            "--no-sandbox" => a.sandbox = false,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

// ---- process tree accounting -------------------------------------------

struct Proc {
    pid: u32,
    ppid: u32,
    comm: String,
}

fn procs() -> Vec<Proc> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/proc") else { return out };
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
        let comm = stat[open + 1..close].to_owned();
        let mut rest = stat[close + 1..].split_whitespace();
        let state = rest.next().unwrap_or("");
        if state == "Z" {
            continue;
        }
        let ppid = rest.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        out.push(Proc { pid, ppid, comm });
    }
    out
}

fn rollup(pid: u32, field: &str) -> u64 {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else { return 0 };
    text.lines().find_map(|l| l.strip_prefix(field)).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok()).unwrap_or(0)
}

fn pss_kib(pid: u32) -> u64 {
    rollup(pid, "Pss:")
}

struct Tree {
    own_kib: u64,
    descendants: Vec<(String, u64)>,
    /// WebKit processes anywhere on the machine that are not our
    /// descendants: left behind by something we ended.
    stray_webkit: usize,
}

fn tree() -> Tree {
    let me = std::process::id();
    let all = procs();
    let mut inside = vec![me];
    let mut grew = true;
    while grew {
        grew = false;
        for p in &all {
            if inside.contains(&p.ppid) && !inside.contains(&p.pid) {
                inside.push(p.pid);
                grew = true;
            }
        }
    }
    let descendants = all.iter().filter(|p| p.pid != me && inside.contains(&p.pid)).map(|p| (p.comm.clone(), pss_kib(p.pid))).collect();
    let stray_webkit = all.iter().filter(|p| !inside.contains(&p.pid) && p.comm.starts_with("WebKit")).count();
    Tree { own_kib: pss_kib(me), descendants, stray_webkit }
}

fn report(mode: &str, state: &str, cycles: usize, extra: serde_json::Value) {
    let t = tree();
    let total: u64 = t.own_kib + t.descendants.iter().map(|d| d.1).sum::<u64>();
    let mut v = serde_json::json!({
        "metric": "webview_lab", "mode": mode, "state": state, "cycles": cycles,
        "pss_kib": total, "own_pss_kib": t.own_kib,
        // Anonymous memory is private data; file-backed memory is mostly
        // mapped library text that the kernel can drop under pressure.
        "own_pss_anon_kib": rollup(std::process::id(), "Pss_Anon:"),
        "own_pss_file_kib": rollup(std::process::id(), "Pss_File:"),
        "own_pss_shmem_kib": rollup(std::process::id(), "Pss_Shmem:"),
        "descendants": t.descendants.iter().map(|(c, k)| serde_json::json!({"comm": c, "pss_kib": k})).collect::<Vec<_>>(),
        "stray_webkit_processes": t.stray_webkit,
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in e {
            o.insert(k.clone(), val.clone());
        }
    }
    println!("{v}");
}

fn stats(ms: &[f64]) -> serde_json::Value {
    if ms.is_empty() {
        return serde_json::json!({});
    }
    let mut s = ms.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| s[((s.len() as f64 - 1.0) * p).round() as usize];
    serde_json::json!({"n": s.len(), "first_ms": ms[0], "median_ms": q(0.5), "p95_ms": q(0.95), "max_ms": s[s.len() - 1]})
}

// ---- the preview, in whichever process holds it -------------------------

struct Preview {
    _view: wry::WebView,
    ready: Rc<Cell<bool>>,
}

fn gtk_ready() {
    thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
    DONE.with(|d| {
        if !d.get() {
            gtk::init().expect("gtk");
            d.set(true);
        }
    });
}

fn pump_gtk() {
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
}

fn open_preview(window: &Window) -> Preview {
    gtk_ready();
    let ready = Rc::new(Cell::new(false));
    let flag = ready.clone();
    let size = window.inner_size();
    let view = wry::WebViewBuilder::new()
        .with_html(page())
        .with_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(300.0, 0.0).into(),
            size: wry::dpi::PhysicalSize::new(size.width.saturating_sub(300).max(100), size.height.max(100)).into(),
        })
        .with_ipc_handler(move |request| {
            if request.body() == "ready" {
                flag.set(true);
            }
        })
        .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
        .build_as_child(window)
        .expect("webview");
    Preview { _view: view, ready }
}

// ---- the lab ------------------------------------------------------------

enum Step {
    /// Waiting before the first measurement.
    Start(Instant),
    Opening(Instant),
    Open(Instant),
    Closed(Instant),
    Settling(Instant),
    Done,
}

struct Lab {
    args: Args,
    window: Option<Window>,
    step: Step,
    cycles: usize,
    checkpoint: usize,
    open_ms: Vec<f64>,
    /// Time the workbench's own thread was blocked starting a preview.
    blocked_ms: Vec<f64>,
    // in-process
    preview: Option<Preview>,
    measured_open: bool,
    // isolated host
    child: Option<Child>,
    child_ready: Option<mpsc::Receiver<()>>,
}

impl Lab {
    fn mode(&self) -> &'static str {
        match self.args.mode {
            Mode::InProc => "inproc",
            Mode::Host => "host",
            Mode::PreviewHost => "preview-host",
        }
    }

    fn open(&mut self) {
        let began = Instant::now();
        self.start_preview();
        self.blocked_ms.push(began.elapsed().as_secs_f64() * 1000.0);
    }

    fn start_preview(&mut self) {
        match self.args.mode {
            Mode::InProc => self.preview = Some(open_preview(self.window.as_ref().unwrap())),
            Mode::Host => {
                let mut cmd = Command::new(std::env::current_exe().unwrap());
                cmd.arg("--preview-host").stdin(Stdio::piped()).stdout(Stdio::piped());
                if !self.args.sandbox {
                    cmd.arg("--no-sandbox");
                }
                let mut child = cmd.spawn().expect("preview host");
                let out = child.stdout.take().unwrap();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    if BufReader::new(out).read_line(&mut line).is_ok() && line.trim() == "ready" {
                        let _ = tx.send(());
                    }
                });
                self.child = Some(child);
                self.child_ready = Some(rx);
            }
            Mode::PreviewHost => {}
        }
    }

    fn is_ready(&mut self) -> bool {
        match self.args.mode {
            Mode::InProc => self.preview.as_ref().is_some_and(|p| p.ready.get()),
            Mode::Host => self.child_ready.as_ref().is_some_and(|rx| rx.try_recv().is_ok()),
            Mode::PreviewHost => false,
        }
    }

    fn close(&mut self) {
        self.preview = None;
        self.child_ready = None;
        if let Some(mut child) = self.child.take() {
            // Ask first (closing stdin), then end it: the point of the
            // isolated host is that it can always be ended.
            drop(child.stdin.take());
            let asked = Instant::now();
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    break;
                }
                if asked.elapsed() > Duration::from_millis(500) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn tick(&mut self, event_loop: &ActiveEventLoop) {
        if self.args.mode == Mode::InProc && (self.preview.is_some() || self.cycles > 0) {
            pump_gtk();
        }
        let now = Instant::now();
        match self.step {
            Step::Start(since) => {
                if now - since > Duration::from_secs(3) {
                    report(self.mode(), "before any preview", 0, serde_json::json!({}));
                    self.open();
                    self.step = Step::Opening(Instant::now());
                }
            }
            Step::Opening(since) => {
                if self.is_ready() {
                    self.open_ms.push((now - since).as_secs_f64() * 1000.0);
                    self.step = Step::Open(now);
                } else if now - since > Duration::from_secs(30) {
                    report(self.mode(), "open timed out", self.cycles, serde_json::json!({}));
                    self.close();
                    event_loop.exit();
                }
            }
            Step::Open(since) => {
                // The first preview stays open long enough to be measured.
                let hold = if self.measured_open { self.args.hold } else { Duration::from_secs(5) };
                if now - since > hold {
                    if !self.measured_open {
                        report(self.mode(), "first preview open", 0, serde_json::json!({}));
                        self.measured_open = true;
                    }
                    self.close();
                    self.cycles += 1;
                    self.step = Step::Closed(Instant::now());
                }
            }
            Step::Closed(since) => {
                if self.cycles >= self.args.checkpoints[self.checkpoint] {
                    report(self.mode(), "just closed", self.cycles, serde_json::json!({}));
                    self.step = Step::Settling(now);
                } else if now - since > Duration::from_millis(100) {
                    self.open();
                    self.step = Step::Opening(Instant::now());
                }
            }
            Step::Settling(since) => {
                if now - since > self.args.settle {
                    report(self.mode(), "closed and settled", self.cycles, serde_json::json!({"settle_s": self.args.settle.as_secs_f64(), "open": stats(&self.open_ms), "blocked": stats(&self.blocked_ms)}));
                    self.checkpoint += 1;
                    if self.checkpoint == self.args.checkpoints.len() {
                        self.step = Step::Done;
                        event_loop.exit();
                    } else {
                        self.open();
                        self.step = Step::Opening(Instant::now());
                    }
                }
            }
            Step::Done => {}
        }
    }
}

impl ApplicationHandler for Lab {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes().with_title("webview-lab").with_inner_size(LogicalSize::new(1200.0, 800.0));
            self.window = Some(event_loop.create_window(attrs).expect("window"));
            if self.args.mode == Mode::PreviewHost {
                self.preview = Some(open_preview(self.window.as_ref().unwrap()));
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            self.close();
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.args.mode == Mode::PreviewHost {
            pump_gtk();
            if let Some(p) = &self.preview
                && p.ready.replace(false)
            {
                println!("ready");
            }
            if STDIN_CLOSED.load(std::sync::atomic::Ordering::Relaxed) {
                self.preview = None;
                event_loop.exit();
            }
        } else {
            self.tick(event_loop);
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(2)));
    }
}

static STDIN_CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() {
    let args = args();
    if args.mode != Mode::Host {
        // The product's settings: sandboxed web processes; software
        // rendering because this machine has no GPU.
        let _ = wry::set_engine_options(wry::EngineOptions { sandbox: args.sandbox, disable_hardware_acceleration: true });
    }
    if args.mode == Mode::PreviewHost {
        std::thread::spawn(|| {
            let mut sink = String::new();
            let _ = std::io::stdin().read_line(&mut sink);
            STDIN_CLOSED.store(true, std::sync::atomic::Ordering::Relaxed);
        });
    }
    let event_loop = EventLoop::new().expect("event loop");
    let mut lab = Lab {
        args,
        window: None,
        step: Step::Start(Instant::now()),
        cycles: 0,
        checkpoint: 0,
        open_ms: Vec::new(),
        blocked_ms: Vec::new(),
        preview: None,
        measured_open: false,
        child: None,
        child_ready: None,
    };
    event_loop.run_app(&mut lab).expect("run");
}
