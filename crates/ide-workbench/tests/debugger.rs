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
    start_with(r, &[]);
}

fn start_with(r: &mut Rig, args: &[&str]) {
    let plan = LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: r.root.clone(),
            env: Default::default(),
        },
        adapter_id: "fake".into(),
        adapter_version: None,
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
    let controls =
        RunControls::default().controls(&[], &ide.active_task_runs(), ide.debug_session());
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
fn a_logpoint_row_shows_its_hits_and_latest_messages() {
    let mut r = rig();
    let mut dock = Debugger::default();
    let p = r.program.clone();
    fs::write(&p, "a = 1\nagain 4\nb = 2\nend\n").unwrap();
    let log = BreakpointOptions {
        log_message: Some("seen {line}".into()),
        ..BreakpointOptions::default()
    };
    r.ide.set_breakpoint(&p, 1, log, true).unwrap();
    r.ide.toggle_breakpoint(&p, 4).unwrap();
    start(&mut r);
    wait(&mut r, "the stop", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 4)
    });
    let view = dock.view(&r.ide, Vec::new());
    let row = view
        .breakpoints
        .iter()
        .find(|b| b.kind == BreakpointKind::Log)
        .unwrap();
    assert_eq!(row.status.as_deref(), Some("set, logged 5 times"));
    // Only the latest few, oldest first.
    assert_eq!(row.trace, ["seen a = 1"; debug::TRACE_ROWS]);
    let plain = view
        .breakpoints
        .iter()
        .find(|b| b.kind == BreakpointKind::Line)
        .unwrap();
    assert_eq!(plain.status.as_deref(), Some("set"));
    assert!(plain.trace.is_empty());
}

#[test]
fn the_prediction_section_explains_inputs_and_sets_the_suggested_breakpoint() {
    let mut r = rig();
    let mut dock = Debugger::default();
    let p = r.root.join("main.py");
    fs::write(&p, "x = 1\ny = line * 10\nz = compute(y)\nprint(z)\n").unwrap();
    r.program = p.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let plan = LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: Vec::new(),
            cwd: r.root.clone(),
            env: Default::default(),
        },
        adapter_id: "debugpy".into(),
        adapter_version: None,
        request: DebugRequest::Launch {
            program: p.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": p }),
        cwd: r.root.clone(),
        locals_without_side_effects: true,
        transport: AdapterTransport::Stdio,
    };
    r.ide.start_debugging(plan, "main").unwrap();
    wait(&mut r, "a prediction", |ide| {
        ide.prediction_insight().is_some()
    });
    let view = dock.view(&r.ide, Vec::new());
    let insight = view.prediction.insight.expect("insight");
    assert_eq!(
        insight.inputs,
        ["Line 2: line = 2 (observed in Locals.line); 10 (static: written in the source)"]
    );
    assert_eq!(insight.state, ["y = 20"]);
    assert_eq!(
        insight.suggestion.as_deref(),
        Some("Line 3: calls are not followed")
    );
    assert!(!insight.suggestion_set);
    dock.apply(&mut r.ide, Intent::SetSuggestedBreakpoint)
        .unwrap();
    assert!(r.ide.breakpoint(&p, 3).is_some());
    let view = dock.view(&r.ide, Vec::new());
    assert!(view.prediction.insight.unwrap().suggestion_set);
}

#[test]
fn a_frame_in_a_dependency_says_where_its_source_comes_from() {
    let mut r = rig();
    let mut dock = Debugger::default();
    // The program lives in an installed package of the workspace.
    let lib = r.root.join("node_modules/lib/notes.md");
    fs::create_dir_all(lib.parent().unwrap()).unwrap();
    fs::write(&lib, "a = 1\nb = 2\n").unwrap();
    r.program = lib.clone();
    r.ide.toggle_breakpoint(&lib, 2).unwrap();
    start(&mut r);
    wait(&mut r, "the stop", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 2)
    });
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.frames[0].text, "main  notes.md:2  (npm package)");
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

/// Phase 3 019 in the dock: exception filters, function and data
/// breakpoints, loaded sources (a file opens in the editor, a served one
/// is shown read-only), disassembly at the paused instruction, memory and
/// instruction steps; each offered only by a debugger that can.
#[test]
fn the_dock_offers_what_the_debugger_can_do() {
    let mut r = rig();
    fs::write(&r.program, "a = 1\nb = 2\nfn work\nobj = 3\nraise\nd = 4\n").unwrap();
    let p = r.program.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let mut dock = Debugger::default();
    // Function breakpoints are kept without a session.
    dock.apply(&mut r.ide, Intent::AddFunctionBreakpoint(" work ".into()))
        .unwrap();
    assert!(
        dock.apply(&mut r.ide, Intent::AddFunctionBreakpoint("work".into()))
            .is_err()
    );
    let view = dock.view(&r.ide, Vec::new());
    let function = view
        .breakpoints
        .iter()
        .find(|b| b.function.is_some())
        .unwrap();
    assert_eq!(function.text, "function work");
    assert_eq!(view.features, debug::Features::default());
    start_with(&mut r, &["--native", "--threads"]);
    wait(&mut r, "the stop", |ide| {
        ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    let view = dock.view(&r.ide, Vec::new());
    assert!(view.features.data_breakpoints && view.features.loaded_sources);
    assert!(view.features.disassemble && view.features.read_memory);
    assert!(view.features.step_instruction && view.features.function_breakpoints);
    let filters: Vec<(&str, bool)> = view
        .exception_filters
        .iter()
        .map(|f| (f.label.as_str(), f.on))
        .collect();
    assert_eq!(filters, [("Raised", false), ("Uncaught", true)]);
    dock.apply(
        &mut r.ide,
        Intent::SetExceptionFilter("raised".into(), true),
    )
    .unwrap();
    let view = dock.view(&r.ide, Vec::new());
    assert!(view.exception_filters.iter().all(|f| f.on));

    // Open Locals: obj carries its container, name and memory.
    dock.apply(&mut r.ide, Intent::Expand(100)).unwrap();
    wait(&mut r, "locals", |ide| {
        ide.debug_session().is_some_and(|s| {
            matches!(
                s.children(100),
                Some(ide_core::debug::Children::Loaded { .. })
            )
        })
    });
    let view = dock.view(&r.ide, Vec::new());
    let obj = view
        .variables
        .iter()
        .find(|v| v.text.starts_with("obj ="))
        .unwrap();
    assert_eq!(obj.variable, Some((100, "obj".to_owned())));
    assert_eq!(obj.memory.as_deref(), Some("0x2000"));
    assert!(
        view.variables[0].variable.is_none(),
        "a scope is no variable"
    );
    dock.apply(
        &mut r.ide,
        Intent::AddDataBreakpoint {
            container: 100,
            name: "obj".into(),
            access: ide_core::debug::DataAccess::Write,
        },
    )
    .unwrap();
    wait(&mut r, "the data breakpoint", |ide| {
        ide.debug_data_breakpoints()
            .first()
            .is_some_and(|d| d.verified)
    });
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.data_breakpoints[0].text, "obj (when written)");
    assert_eq!(view.data_breakpoints[0].status, "set");

    // Memory, as rows of sixteen bytes.
    dock.apply(
        &mut r.ide,
        Intent::ReadMemory {
            reference: "0x2000".into(),
            offset: 0,
        },
    )
    .unwrap();
    wait(&mut r, "memory", |ide| {
        ide.debug_session()
            .and_then(|s| s.memory())
            .is_some_and(|m| matches!(m.state, ide_core::debug::MemoryState::Loaded { .. }))
    });
    let view = dock.view(&r.ide, Vec::new());
    let memory = view.memory.unwrap();
    assert_eq!(memory.lines.len(), 4, "{memory:?}");
    assert!(
        memory.lines[0].starts_with("0x0000000000002000  00 01 02"),
        "{:?}",
        memory.lines[0]
    );
    assert!(memory.note.unwrap().contains("192 bytes"));
    assert!(
        dock.apply(
            &mut r.ide,
            Intent::ReadMemory {
                reference: " ".into(),
                offset: 0
            }
        )
        .is_err()
    );

    // Disassembly is fetched when its tab is shown, once per stop.
    assert_eq!(wanted_now(&mut dock, &r), None);
    dock.tab = Tab::Disassembly;
    let view = dock.view(&r.ide, Vec::new());
    assert!(view.can_disassemble);
    let intent = dock.wanted(&r.ide, &view).unwrap();
    assert_eq!(intent, Intent::Disassemble);
    dock.apply(&mut r.ide, intent).unwrap();
    assert_eq!(wanted_now(&mut dock, &r), None);
    wait(&mut r, "the disassembly", |ide| {
        ide.debug_session()
            .and_then(|s| s.disassembly())
            .is_some_and(|d| matches!(d.state, ide_core::debug::DisassemblyState::Loaded(_)))
    });
    let view = dock.view(&r.ide, Vec::new());
    let code = view.disassembly.unwrap();
    let current = code.current.unwrap();
    assert!(code.lines[current].contains("0x1000"), "{code:?}");
    assert!(code.lines.iter().any(|l| l.starts_with("notes.md:")));

    // Loaded sources: asked for once when the tab is shown.
    dock.tab = Tab::Sources;
    let view = dock.view(&r.ide, Vec::new());
    let intent = dock.wanted(&r.ide, &view).unwrap();
    assert_eq!(intent, Intent::RefreshSources);
    dock.apply(&mut r.ide, intent).unwrap();
    assert_eq!(wanted_now(&mut dock, &r), None);
    wait(&mut r, "loaded sources", |ide| {
        ide.debug_session()
            .is_some_and(|s| s.loaded_sources().len() == 2)
    });
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.sources[0].path.as_deref(), Some(p.as_path()));
    assert_eq!(view.sources[1].reference, Some(7));
    dock.apply(
        &mut r.ide,
        Intent::ShowSource {
            reference: 7,
            name: "gen.js".into(),
        },
    )
    .unwrap();
    wait(&mut r, "the served source", |ide| {
        ide.debug_session().is_some_and(|s| {
            matches!(
                s.source_text(7),
                Some(ide_core::debug::SourceText::Loaded { .. })
            )
        })
    });
    let view = dock.view(&r.ide, Vec::new());
    let source = view.source.unwrap();
    assert_eq!(source.lines, ["// generated", "function spawn() {}"]);
    assert!(source.title.contains("read-only"));

    // One machine instruction.
    dock.apply(
        &mut r.ide,
        Intent::StepInstruction(ide_core::debug::InstructionStep::Over),
    )
    .unwrap();
    wait(&mut r, "the instruction step", |ide| {
        ide.debug_session()
            .is_some_and(|s| s.state() == &SessionState::Stopped && !s.scopes().is_empty())
            && ide.debug_position().is_some_and(|(_, l)| l == 3)
    });
    dock.apply(&mut r.ide, Intent::RemoveDataBreakpoint(0))
        .unwrap();
    dock.apply(&mut r.ide, Intent::RemoveFunctionBreakpoint(0))
        .unwrap();
    assert!(r.ide.function_breakpoints().is_empty());
    dock.apply(&mut r.ide, Intent::Stop).unwrap();
    wait(&mut r, "the end", |ide| !debug::live(ide));
    let view = dock.view(&r.ide, Vec::new());
    assert!(!view.controls.live);
}

/// P4-037: a list of objects as a table. The fake debugger does not say
/// that listing runs no code, so its rows wait for the person.
#[test]
fn a_list_of_objects_is_a_table_whose_rows_are_read_when_asked() {
    use ide_workbench::model::debug_value::{ROWS_AT_ONCE, Shape};
    let mut r = rig();
    let p = r.program.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let mut dock = Debugger::default();
    start_with(&mut r, &["--orders", "50"]);
    wait(&mut r, "the stop", |ide| {
        ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    dock.view(&r.ide, Vec::new());
    dock.apply(&mut r.ide, Intent::Expand(100)).unwrap();
    let read = |r: &mut Rig, reference: i64| {
        wait(r, "the parts", |ide| {
            matches!(
                ide.debug_session().unwrap().children(reference),
                Some(ide_core::debug::Children::Loaded { .. })
            )
        });
    };
    read(&mut r, 100);
    let gone = Intent::ViewValue {
        container: 100,
        name: "nothing".into(),
    };
    assert!(dock.apply(&mut r.ide, gone).is_err());
    let orders = Intent::ViewValue {
        container: 100,
        name: "orders".into(),
    };
    dock.apply(&mut r.ide, orders).unwrap();
    assert_eq!(dock.tab, Tab::Value);
    read(&mut r, 110);
    // Nothing more is read on its own.
    assert_eq!(wanted_now(&mut dock, &r), None);
    let value = dock.view(&r.ide, Vec::new()).value.unwrap();
    assert!(value.ask);
    assert_eq!(value.unread.len(), ROWS_AT_ONCE);
    let last = *value.unread.last().unwrap();
    dock.apply(&mut r.ide, Intent::ReadRows(value.unread))
        .unwrap();
    read(&mut r, last);
    let value = dock.view(&r.ide, Vec::new()).value.unwrap();
    let Shape::Table { columns, rows } = &value.shape else {
        panic!("{value:?}")
    };
    assert_eq!(columns, &["#", "Value", "id", "total"]);
    assert_eq!(rows.len(), 50);
    assert_eq!(rows[7], ["7", "Order", "7", "(reading it runs code)"]);
    assert_eq!(rows[49], ["49", "Order", "", ""]);
    // The rest is offered next; the getter was never opened.
    assert!(value.ask);
    assert_eq!(value.unread.len(), 50 - ROWS_AT_ONCE);
    assert!(r.ide.debug_session().unwrap().children(102).is_none());

    // The next stop has other values: the view closes.
    dock.apply(&mut r.ide, Intent::StepOver).unwrap();
    wait(&mut r, "the step", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 3)
    });
    assert!(dock.view(&r.ide, Vec::new()).value.is_none());
    dock.apply(&mut r.ide, Intent::Stop).unwrap();
    wait(&mut r, "the end", |ide| !debug::live(ide));
}

/// P4-037: where each thread is and what it waits for come from the call
/// stacks alone; nothing is evaluated and no thread is selected for it.
#[test]
fn the_threads_tab_says_where_every_thread_is() {
    use ide_core::languages::concurrency::NATIVE_WAITS;
    use ide_workbench::model::debug_threads::{TaskSection, next_unread, notes};
    let mut r = rig();
    let p = r.program.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let mut dock = Debugger::default();
    start_with(&mut r, &["--threads", "--blocked"]);
    wait(&mut r, "the stop", |ide| {
        ide.debug_session()
            .is_some_and(|s| !s.scopes().is_empty() && s.threads().len() == 2)
    });
    // Read only while the tab is shown.
    assert_eq!(wanted_now(&mut dock, &r), None);
    dock.apply(&mut r.ide, Intent::ShowTab(Tab::Threads))
        .unwrap();
    let wanted = wanted_now(&mut dock, &r);
    assert_eq!(wanted, Some(Intent::ReadStacks(vec![1, 2])));
    // A debugger that can end at a call stack is not asked for them all.
    let session = r.ide.debug_session().unwrap();
    assert!(next_unread(session, Some("why")).is_empty());
    assert_eq!(notes(NATIVE_WAITS, 2, &[None, None], Some("why")), ["why"]);
    dock.apply(&mut r.ide, wanted.unwrap()).unwrap();
    assert_eq!(wanted_now(&mut dock, &r), None, "asked once");
    wait(&mut r, "the call stacks", |ide| {
        let s = ide.debug_session().unwrap();
        [1, 2].iter().all(|t| {
            matches!(
                s.thread_stack(*t),
                Some(ide_core::debug::StackState::Loaded(_))
            )
        })
    });
    let view = dock.view(&r.ide, Vec::new());
    let file = p.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(view.threads[0].at, format!("main, {file}:2"));
    assert_eq!(view.threads[1].at, format!("worker, {file}:1"));
    assert!(view.threads[0].selected && !view.threads[1].selected);
    // This program belongs to no project, so no language names its waits
    // or tasks, and the view says so rather than guess.
    assert_eq!(view.threads[1].waits, None);
    assert!(view.concurrency.notes[0].contains("not shown for this language"));
    assert_eq!(view.concurrency.tasks, TaskSection::Unavailable);
    assert!(dock.apply(&mut r.ide, Intent::ReadTasks).is_err());

    // The next stop has other call stacks.
    dock.apply(&mut r.ide, Intent::StepOver).unwrap();
    wait(&mut r, "the step", |ide| {
        ide.debug_position().is_some_and(|(_, l)| l == 3)
    });
    assert!(r.ide.debug_session().unwrap().thread_stack(2).is_none());
    dock.apply(&mut r.ide, Intent::Stop).unwrap();
    wait(&mut r, "the end", |ide| !debug::live(ide));
}

/// A debugger without the 019 kinds: nothing is offered or fetched.
#[test]
fn a_basic_debugger_offers_none_of_them() {
    let mut r = rig();
    let p = r.program.clone();
    r.ide.toggle_breakpoint(&p, 2).unwrap();
    let mut dock = Debugger::default();
    start_with(&mut r, &["--basic"]);
    wait(&mut r, "the stop", |ide| {
        ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    let view = dock.view(&r.ide, Vec::new());
    assert_eq!(view.features, debug::Features::default());
    for tab in [Tab::Sources, Tab::Disassembly, Tab::Memory] {
        dock.tab = tab;
        let view = dock.view(&r.ide, Vec::new());
        assert_eq!(dock.wanted(&r.ide, &view), None, "{tab:?}");
    }
    assert!(dock.apply(&mut r.ide, Intent::Disassemble).is_err());
    dock.apply(&mut r.ide, Intent::Stop).unwrap();
    wait(&mut r, "the end", |ide| !debug::live(ide));
}

fn wanted_now(dock: &mut Debugger, r: &Rig) -> Option<Intent> {
    let view = dock.view(&r.ide, Vec::new());
    dock.wanted(&r.ide, &view)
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
