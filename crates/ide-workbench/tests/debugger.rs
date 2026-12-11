//! NF-017: one debugger state. The editor's marks, the toolbar's run
//! controls, F5 and the Debugger in the dock are read from the core after
//! every transition of a real (fake-adapter) session and must agree; the
//! dock's tree, watches, console and breakpoints work without a window;
//! and a slow or disconnected root never blocks the view.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{BreakpointOptions, SessionState};
use ide_core::languages::provider::{AdapterTransport, DebugRequest, Invocation, LaunchPlan};
use ide_core::testing::TestTarget;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::debug::{
    self, BreakpointKind, Debugger, F5, Intent, Tab, TreeKey, VarKind,
};
use ide_workbench::model::run::{RunControls, Running};

struct Rig {
    ide: Ide,
    root: PathBuf,
    program: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    let program = root.join("notes.md");
    fs::write(&program, "a = 1\nb = 2\nc = 3\nd = 4\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Rig {
        ide,
        root,
        program,
        _dir: dir,
    }
}

/// The fake adapter of ide-debug, built when missing (outside any test
/// build lock: `cargo build` of a bin only).
fn fake_adapter() -> PathBuf {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into());
    let dir = workspace.join(target).join("debug");
    let path = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn start(r: &mut Rig) {
    let plan = LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: Vec::new(),
            cwd: r.root.clone(),
            env: Default::default(),
        },
        adapter_id: "fake".into(),
        request: DebugRequest::Launch {
            program: r.program.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": r.program }),
        cwd: r.root.clone(),
        locals_without_side_effects: false,
        transport: AdapterTransport::Stdio,
    };
    r.ide.start_debugging(plan, "notes").unwrap();
}

fn wait(r: &mut Rig, what: &str, done: impl Fn(&Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(&r.ide) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        r.ide.wait_for_background(Duration::from_millis(20));
        r.ide.poll(Instant::now());
    }
}

/// The gutter, the toolbar, F5 and the dock say the same thing.
fn agree(r: &Rig, dock: &mut Debugger, step: &str) {
    let ide = &r.ide;
    let view = dock.view(ide, Vec::new());
    let marks = debug::marks(ide, &r.program);
    let controls = RunControls::default().controls(&[], &ide.task_runs(), ide.debug_session());
    let live = debug::live(ide);
    assert_eq!(view.controls.live, live, "{step}: dock vs core");
    assert_eq!(
        controls.running == Some(Running::Debug),
        live,
        "{step}: toolbar Stop vs dock"
    );
    assert_eq!(
        marks.paused.is_some(),
        view.controls.paused,
        "{step}: gutter vs dock"
    );
    assert_eq!(
        debug::stop_key(ide).map(|k| k.3),
        marks.paused,
        "{step}: revealed stop vs gutter"
    );
    let f5 = debug::start_or_continue(ide);
    match (view.controls.paused, live) {
        (true, _) => assert_eq!(f5, F5::Continue, "{step}"),
        (false, true) => assert_eq!(f5, F5::Nothing, "{step}"),
        (false, false) => assert_eq!(f5, F5::Start, "{step}"),
    }
    // Breakpoints: the gutter and the dock list the same lines and looks.
    let listed: Vec<(u32, BreakpointKind, bool)> = view
        .breakpoints
        .iter()
        .filter_map(|b| {
            let (path, line) = b.place.as_ref()?;
            (path == &r.program).then_some((*line, b.kind, b.enabled))
        })
        .collect();
    let drawn: Vec<(u32, BreakpointKind, bool)> = marks
        .breakpoints
        .iter()
        .map(|(l, m)| (*l, m.kind, m.enabled))
        .collect();
    assert_eq!(listed, drawn, "{step}: gutter vs breakpoint list");
    // The status line follows the session.
    if let Some(session) = ide.debug_session() {
        assert!(
            view.status
                .as_deref()
                .is_some_and(|s| s.ends_with(&debug::session_words(session))
                    || s.contains(&debug::session_words(session))),
            "{step}: {:?}",
            view.status
        );
    }
}

#[test]
fn gutter_toolbar_and_dock_agree_after_every_transition() {
    let mut r = rig();
    let mut dock = Debugger::default();
    agree(&r, &mut dock, "nothing yet");
    r.ide.toggle_breakpoint(&r.program.clone(), 2).unwrap();
    agree(&r, &mut dock, "a breakpoint");

    start(&mut r);
    agree(&r, &mut dock, "starting");
    wait(&mut r, "the stop", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 2)
    });
    agree(&r, &mut dock, "paused at the breakpoint");
    let view = dock.view(&r.ide, Vec::new());
    assert!(
        view.status
            .as_deref()
            .unwrap()
            .contains("notes: Paused (breakpoint)")
    );

    // A conditional and a log breakpoint while paused, then one off.
    let p = r.program.clone();
    let cond = BreakpointOptions {
        condition: Some("false".into()),
        ..BreakpointOptions::default()
    };
    r.ide.set_breakpoint(&p, 3, cond, true).unwrap();
    let log = BreakpointOptions {
        log_message: Some("at {line}".into()),
        ..BreakpointOptions::default()
    };
    r.ide.set_breakpoint(&p, 4, log, true).unwrap();
    agree(&r, &mut dock, "three kinds");
    dock.apply(&mut r.ide, Intent::SetEnabled(p.clone(), 3, false))
        .unwrap();
    agree(&r, &mut dock, "one off");
    let marks = debug::marks(&r.ide, &p);
    assert_eq!(marks.breakpoints[&3].kind, BreakpointKind::Conditional);
    assert!(!marks.breakpoints[&3].enabled);
    assert_eq!(marks.breakpoints[&4].kind, BreakpointKind::Log);

    // Step: the paused line moves everywhere at once.
    dock.apply(&mut r.ide, Intent::StepOver).unwrap();
    agree(&r, &mut dock, "stepping");
    wait(&mut r, "the step", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 3)
    });
    agree(&r, &mut dock, "after the step");

    // Continue to the end: the log breakpoint writes, nothing stops.
    dock.apply(&mut r.ide, Intent::Continue).unwrap();
    agree(&r, &mut dock, "continuing");
    wait(&mut r, "the end", |ide| {
        ide.debug_session()
            .is_some_and(|s| *s.state() == SessionState::Ended)
    });
    agree(&r, &mut dock, "ended");
    let view = dock.view(&r.ide, Vec::new());
    assert!(view.status.unwrap().contains("Ended (exit code 0)"));
    dock.tab = Tab::Console;
    dock.sync_console(&r.ide);
    let lines: Vec<&str> = (0..dock.console.lines())
        .map(|i| dock.console.line(i))
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("at d = 4")),
        "the logpoint's message: {lines:?}"
    );
    dock.apply(&mut r.ide, Intent::RemoveAllBreakpoints)
        .unwrap();
    agree(&r, &mut dock, "no breakpoints");
}

#[test]
fn variables_open_on_demand_and_watches_evaluate_only_when_asked() {
    let mut r = rig();
    let p = r.program.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let mut dock = Debugger::default();
    start(&mut r);
    wait(&mut r, "the stop", |ide| {
        ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.frames[0].text, "main  notes.md:2");
    assert!(view.frames[0].selected);
    assert_eq!(view.threads.len(), 1);
    let texts: Vec<&str> = view.variables.iter().map(|v| v.text.as_str()).collect();
    assert_eq!(texts, ["Locals", "Globals (may be slow)"]);
    // Open Locals from the keyboard.
    let intent = dock.variables_key(&view.variables, TreeKey::Right).unwrap();
    assert_eq!(intent, Intent::Expand(100));
    dock.apply(&mut r.ide, intent).unwrap();
    wait(&mut r, "locals", |ide| {
        ide.debug_session().is_some_and(|s| {
            matches!(
                s.children(100),
                Some(ide_core::debug::Children::Loaded { .. })
            )
        })
    });
    let view = dock.view(&r.ide, Vec::new());
    assert!(
        view.variables
            .iter()
            .any(|v| v.text == "line = 2: int" && v.level == 1),
        "{:?}",
        view.variables
    );
    assert!(
        view.variables
            .iter()
            .any(|v| v.text.contains("(opening runs code)")
                && matches!(v.kind, VarKind::Node { lazy: true, .. }))
    );

    // A watch is not evaluated until asked.
    dock.apply(&mut r.ide, Intent::AddWatch("  line ".into()))
        .unwrap();
    assert!(
        dock.apply(&mut r.ide, Intent::AddWatch(" ".into()))
            .is_err()
    );
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.watches[0].expression, "line");
    assert_eq!(view.watches[0].value, "not evaluated");
    let id = view.watches[0].id;
    dock.apply(&mut r.ide, Intent::EvaluateWatch(id)).unwrap();
    wait(&mut r, "the watch", |ide| {
        ide.debug_session().is_some_and(|s| {
            matches!(&s.watches()[0].result, ide_core::debug::WatchResult::Value { value, .. } if value == "2")
        })
    });
    // The console evaluates what was typed, and shows both.
    dock.apply(&mut r.ide, Intent::Evaluate("boom".into()))
        .unwrap();
    wait(&mut r, "the answer", |ide| {
        ide.debug_session()
            .is_some_and(|s| s.console().any(|l| l.category == "error"))
    });
    dock.sync_console(&r.ide);
    let n = dock.console.lines();
    let lines: Vec<(&str, debug::LineLook)> = (0..n)
        .map(|i| (dock.console.line(i), dock.console.look(i)))
        .collect();
    assert!(
        lines.contains(&("> boom", debug::LineLook::Input)),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(_, look)| *look == debug::LineLook::Warning),
        "{lines:?}"
    );
    // Unchanged, the console is not built again.
    let version = dock.console.version;
    dock.sync_console(&r.ide);
    assert_eq!(dock.console.version, version);

    // A new stop forgets the opened nodes (references are per stop).
    dock.apply(&mut r.ide, Intent::StepOver).unwrap();
    wait(&mut r, "the step", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 3)
            && ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    let view = dock.view(&r.ide, Vec::new());
    assert!(
        view.variables
            .iter()
            .all(|v| !matches!(v.kind, VarKind::Node { expanded: true, .. }))
    );
    dock.apply(&mut r.ide, Intent::Stop).unwrap();
    wait(&mut r, "the end", |ide| !debug::live(ide));
}

#[test]
fn a_hidden_debugger_builds_nothing_and_restart_needs_a_start() {
    let mut r = rig();
    let mut dock = Debugger::default();
    // Only `view` builds; reading marks for the gutter does not.
    let _ = debug::marks(&r.ide, &r.program.clone());
    assert_eq!(dock.builds, 0);
    let _ = dock.view(&r.ide, Vec::new());
    assert_eq!(dock.builds, 1);
    assert!(dock.apply(&mut r.ide, Intent::Restart).is_err());
}

#[test]
fn a_slow_or_disconnected_root_never_blocks_the_debugger() {
    let mut r = rig();
    let root = r.ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut r.ide, root, "box");
    remote.set_latency(Duration::from_secs(2));
    let p = r.program.clone();
    let mut dock = Debugger::default();
    let mut slowest = Duration::ZERO;
    for i in 0..50 {
        let t = Instant::now();
        r.ide.poll(Instant::now());
        if i == 10 {
            let _ = r.ide.toggle_breakpoint(&p, 2);
        }
        let _ = dock.view(&r.ide, Vec::new());
        let _ = debug::marks(&r.ide, &p);
        dock.sync_console(&r.ide);
        slowest = slowest.max(t.elapsed());
    }
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    remote.disconnect(&mut r.ide);
    let t = Instant::now();
    let view = dock.view(&r.ide, debug::targets(&r.ide, Some(&p)));
    assert!(t.elapsed() < Duration::from_millis(500));
    assert!(!view.controls.live);
    remote.reconnect(&mut r.ide);
    let _ = dock.view(&r.ide, Vec::new());
}

/// `src-tauri/tests/debug.rs` (targets, trust and refusals): an unknown
/// target and an untrusted folder start nothing, and say why.
#[test]
fn refused_starts_leave_no_session() {
    let mut r = rig();
    let mut dock = Debugger::default();
    let unknown = debug::DebugTarget::Program {
        project: "nope".into(),
        path: r.program.clone(),
    };
    let err = dock
        .apply(&mut r.ide, Intent::Start(unknown.clone()))
        .unwrap_err();
    assert!(!err.is_empty());
    r.ide.set_workspace_trust(false).unwrap();
    assert!(dock.apply(&mut r.ide, Intent::Start(unknown)).is_err());
    assert!(r.ide.debug_session().is_none());
    assert!(dock.last.is_none(), "a refused start is not restarted");
    let view = dock.view(&r.ide, Vec::new());
    assert!(!view.controls.live && !view.controls.can_restart);
}
