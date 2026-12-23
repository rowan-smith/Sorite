//! Breakpoints beyond a plain line (Phase 3 019) with the fake adapter:
//! conditions, hit counts, logpoints, function and data breakpoints,
//! exception filters, a debugger that supports none of them (never
//! faked), breakpoints turned off, and keeping all of it per workspace.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{BreakpointOptions, DataAccess, FunctionBreakpoint, SessionState};
use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
use ide_core::{Ide, IdeOptions};

fn fake_adapter() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    program: PathBuf,
    ide: Ide,
}

fn open(dir: &Path, root: &Path) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    ide.open_workspace(root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn fixture(program: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("program.txt");
    fs::write(&path, program).unwrap();
    let ide = open(dir.path(), &root);
    Fixture {
        dir,
        root,
        program: path,
        ide,
    }
}

fn plan(f: &Fixture, flags: &[&str]) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: flags.iter().map(|f| (*f).to_owned()).collect(),
            cwd: f.root.clone(),
            env: BTreeMap::new(),
        },
        adapter_id: "fake".into(),
        adapter_version: None,
        request: DebugRequest::Launch {
            program: f.program.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": f.program }),
        cwd: f.root.clone(),
        locals_without_side_effects: false,
        transport: ide_core::languages::provider::AdapterTransport::Stdio,
    }
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn state(ide: &Ide) -> SessionState {
    ide.debug_session().unwrap().state().clone()
}

/// Wait for the next stop or the end; the stop's line and reason.
fn next_stop(ide: &mut Ide) -> Option<(u32, String)> {
    poll_until(ide, "a stop or the end", |ide| {
        matches!(state(ide), SessionState::Stopped | SessionState::Ended)
            && (state(ide) == SessionState::Ended || ide.debug_position().is_some())
    });
    if state(ide) == SessionState::Ended {
        return None;
    }
    let line = ide.debug_position().unwrap().1;
    let reason = ide
        .debug_session()
        .unwrap()
        .stop_info()
        .unwrap()
        .reason
        .clone();
    Some((line, reason))
}

fn resume(ide: &mut Ide) -> Option<(u32, String)> {
    ide.debug_continue().unwrap();
    poll_until(ide, "running", |ide| ide.debug_position().is_none());
    next_stop(ide)
}

fn console(ide: &Ide) -> String {
    ide.debug_session()
        .unwrap()
        .console()
        .map(|l| format!("{}\n", l.text))
        .collect()
}

fn options(c: Option<&str>, h: Option<&str>, l: Option<&str>) -> BreakpointOptions {
    BreakpointOptions {
        condition: c.map(Into::into),
        hit_condition: h.map(Into::into),
        log_message: l.map(Into::into),
    }
}

#[test]
fn conditions_hit_counts_and_logpoints_decide_when_to_stop() {
    // Lines 1 to 3 run three times (`again 2` jumps back twice).
    let mut f = fixture("a = 1\nb = 2\nagain 2\nc = 3\n");
    let p = f.program.clone();
    f.ide
        .set_breakpoint(&p, 1, options(None, None, Some("at {line}")), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 2, options(None, Some("3"), None), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 4, options(Some("false"), None, None), true)
        .unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    // Only the third pass of line 2 stops; the logpoint never stops.
    assert_eq!(next_stop(&mut f.ide), Some((2, "breakpoint".into())));
    assert_eq!(console(&f.ide).matches("at a = 1").count(), 3);
    // Line 4's condition is false: the program runs to its end.
    assert_eq!(resume(&mut f.ide), None);
    let status = f.ide.debug_session().unwrap().breakpoints()[&p].clone();
    assert!(status.iter().all(|b| b.verified), "{status:?}");
}

#[test]
fn a_logpoint_counts_its_hits_and_keeps_its_latest_messages_as_a_tracepoint() {
    // Line 1 runs three times; line 3's logpoint is reached once.
    let mut f = fixture("a = 1\nagain 2\nb = 2\nend\n");
    let p = f.program.clone();
    f.ide
        .set_breakpoint(&p, 1, options(None, None, Some("seen {line}")), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 3, options(None, None, Some("once {line}")), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 4, options(None, None, None), true)
        .unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    assert_eq!(next_stop(&mut f.ide), Some((4, "breakpoint".into())));
    let status = f.ide.debug_session().unwrap().breakpoints()[&p].clone();
    let at = |line: u32| status.iter().find(|b| b.line == line).unwrap();
    assert_eq!(at(1).hits, 3, "{status:?}");
    assert_eq!(
        at(1).trace.iter().map(String::as_str).collect::<Vec<_>>(),
        ["seen a = 1"; 3]
    );
    assert_eq!(at(3).hits, 1);
    assert_eq!(at(3).trace, ["once b = 2"]);
    // A plain breakpoint is never a tracepoint, and the messages stay in
    // the console as before.
    assert_eq!(at(4).hits, 0);
    assert_eq!(console(&f.ide).matches("seen a = 1").count(), 3);
    // Changing another breakpoint in the file keeps the count.
    f.ide.remove_breakpoint(&p, 4).unwrap();
    let status = f.ide.debug_session().unwrap().breakpoints()[&p].clone();
    assert_eq!(status.iter().find(|b| b.line == 1).unwrap().hits, 3);
}

#[test]
fn a_condition_on_the_line_and_a_breakpoint_turned_off() {
    let mut f = fixture("a\nb\nc\nd\n");
    let p = f.program.clone();
    f.ide
        .set_breakpoint(&p, 2, options(Some("line == 3"), None, None), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 3, options(Some("line == 3"), None, None), true)
        .unwrap();
    f.ide
        .set_breakpoint(&p, 1, BreakpointOptions::default(), false)
        .unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    assert_eq!(next_stop(&mut f.ide), Some((3, "breakpoint".into())));
    // Off: listed and kept, never sent.
    assert!(f.ide.breakpoints()[&p].contains(&1));
    assert!(!f.ide.breakpoint(&p, 1).unwrap().enabled);
    assert!(f.ide.breakpoint_status(&p, 1).is_none());
    // Turning it off while paused takes effect at once: line 3 is cleared.
    f.ide
        .set_breakpoint(&p, 3, BreakpointOptions::default(), false)
        .unwrap();
    assert_eq!(resume(&mut f.ide), None);
}

#[test]
fn function_breakpoints_stop_at_the_function_and_report_unknown_names() {
    let mut f = fixture("x\nfn main\ny\nfn helper\nz\n");
    f.ide
        .set_function_breakpoints(vec![
            FunctionBreakpoint {
                name: "helper".into(),
                condition: None,
                hit_condition: None,
            },
            FunctionBreakpoint {
                name: "missing".into(),
                condition: None,
                hit_condition: None,
            },
        ])
        .unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    assert_eq!(
        next_stop(&mut f.ide),
        Some((4, "function breakpoint".into()))
    );
    let status = f.ide.debug_function_breakpoints().to_vec();
    assert!(status[0].verified, "{status:?}");
    assert!(!status[1].verified);
    assert_eq!(status[1].message.as_deref(), Some("no such function"));
    // Bounded and checked.
    let err = f
        .ide
        .set_function_breakpoints(vec![FunctionBreakpoint {
            name: "  ".into(),
            condition: None,
            hit_condition: None,
        }])
        .unwrap_err();
    assert!(err.contains("function name"), "{err}");
    assert_eq!(f.ide.function_breakpoints().len(), 2, "unchanged");
}

#[test]
fn data_breakpoints_watch_a_value_of_the_session_and_say_when_they_cannot() {
    let mut f = fixture("start\nobj = 1\nnothing\nobj = 2\nend\n");
    let p = f.program.clone();
    f.ide.toggle_breakpoint(&p, 1).unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    assert_eq!(next_stop(&mut f.ide), Some((1, "breakpoint".into())));
    // `obj` lives in Locals (variables reference 100) in the fake adapter.
    f.ide
        .debug_add_data_breakpoint(100, "obj", DataAccess::Write)
        .unwrap();
    f.ide
        .debug_add_data_breakpoint(100, "obj", DataAccess::Read)
        .unwrap();
    f.ide
        .debug_add_data_breakpoint(100, "line", DataAccess::Write)
        .unwrap();
    poll_until(&mut f.ide, "three answers", |ide| {
        ide.debug_data_breakpoints().len() == 3 && ide.debug_data_breakpoints()[0].verified
    });
    let data = f.ide.debug_data_breakpoints().to_vec();
    assert!(
        data[1]
            .message
            .as_deref()
            .unwrap()
            .contains("cannot stop on read"),
        "{data:?}"
    );
    assert!(
        data[2]
            .message
            .as_deref()
            .unwrap()
            .contains("cannot be watched"),
        "{data:?}"
    );
    assert!(!data[1].verified && !data[2].verified);
    assert_eq!(resume(&mut f.ide), Some((2, "data breakpoint".into())));
    // Removed: the program runs on past the next write.
    f.ide.debug_remove_data_breakpoint(0).unwrap();
    assert_eq!(resume(&mut f.ide), None);
    assert!(f.ide.debug_remove_data_breakpoint(9).is_err());
}

#[test]
fn exception_filters_are_chosen_per_debugger_and_kept() {
    let mut f = fixture("a\nraise\nb\n");
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    let id = f.ide.debug_label().unwrap().0;
    assert_eq!(next_stop(&mut f.ide), Some((2, "exception".into())));
    let filters = f.ide.debug_exception_filters(id);
    assert_eq!(
        filters,
        [
            ("raised".to_owned(), "Raised".to_owned(), false),
            ("uncaught".to_owned(), "Uncaught".to_owned(), true)
        ]
    );
    let err = f
        .ide
        .set_debug_exception_filters(id, vec!["nope".into()])
        .unwrap_err();
    assert!(err.contains("no exception filter `nope`"), "{err}");
    f.ide.set_debug_exception_filters(id, Vec::new()).unwrap();
    assert!(
        f.ide
            .debug_exception_filters(id)
            .iter()
            .all(|(_, _, on)| !on)
    );
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the end", |ide| {
        state(ide) == SessionState::Ended
    });
    // The next session of this debugger starts with nothing on: no stop.
    f.ide.start_debugging(plan(&f, &[]), "again").unwrap();
    assert_eq!(next_stop(&mut f.ide), None);
}

#[test]
fn a_debugger_without_these_kinds_never_gets_a_plain_breakpoint_instead() {
    let mut f = fixture("a\nb\nfn main\nc\n");
    let p = f.program.clone();
    f.ide
        .set_breakpoint(&p, 2, options(Some("true"), None, None), true)
        .unwrap();
    f.ide.toggle_breakpoint(&p, 4).unwrap();
    f.ide
        .set_function_breakpoints(vec![FunctionBreakpoint {
            name: "main".into(),
            condition: None,
            hit_condition: None,
        }])
        .unwrap();
    f.ide
        .start_debugging(plan(&f, &["--basic"]), "program")
        .unwrap();
    // Line 2 (conditional) and `main` are not set; line 4 is.
    assert_eq!(next_stop(&mut f.ide), Some((4, "breakpoint".into())));
    let line2 = f.ide.breakpoint_status(&p, 2).unwrap().clone();
    assert!(!line2.verified);
    assert!(
        line2
            .message
            .as_deref()
            .unwrap()
            .contains("does not support breakpoint conditions"),
        "{line2:?}"
    );
    let functions = f.ide.debug_function_breakpoints().to_vec();
    assert!(
        functions[0]
            .message
            .as_deref()
            .unwrap()
            .contains("does not support function"),
        "{functions:?}"
    );
    let err = f
        .ide
        .debug_add_data_breakpoint(100, "obj", DataAccess::Write)
        .unwrap_err();
    assert!(err.contains("does not support data breakpoints"), "{err}");
}

#[test]
fn breakpoints_options_and_filters_are_kept_per_workspace() {
    let mut f = fixture("a\nb\nc\n");
    let p = f.program.clone();
    f.ide
        .set_breakpoint(
            &p,
            2,
            options(Some("x > 1"), Some("2"), Some("b {line}")),
            true,
        )
        .unwrap();
    f.ide
        .set_breakpoint(&p, 3, BreakpointOptions::default(), false)
        .unwrap();
    f.ide
        .set_function_breakpoints(vec![FunctionBreakpoint {
            name: "main".into(),
            condition: Some("n == 1".into()),
            hit_condition: None,
        }])
        .unwrap();
    f.ide.start_debugging(plan(&f, &[]), "program").unwrap();
    let id = f.ide.debug_label().unwrap().0;
    poll_until(&mut f.ide, "filters known", |ide| {
        !ide.debug_exception_filters(id).is_empty()
    });
    f.ide
        .set_debug_exception_filters(id, vec!["raised".into()])
        .unwrap();
    let file = fs::read_to_string(f.dir.path().join("config/breakpoints.toml")).unwrap();
    assert!(
        file.contains("path = \"program.txt\""),
        "relative to the folder: {file}"
    );
    drop(f.ide);

    let ide = open(f.dir.path(), &f.root);
    let entry = ide.breakpoint(&p, 2).unwrap();
    assert_eq!(
        entry.options,
        options(Some("x > 1"), Some("2"), Some("b {line}"))
    );
    assert!(entry.enabled);
    assert!(!ide.breakpoint(&p, 3).unwrap().enabled);
    assert_eq!(
        ide.function_breakpoints()[0].condition.as_deref(),
        Some("n == 1")
    );
    drop(ide);

    // Another folder has its own (none).
    let other = f.root.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    let ide = open(f.dir.path(), &other);
    assert!(ide.breakpoints().is_empty());
    assert!(ide.function_breakpoints().is_empty());
}

#[test]
fn a_damaged_or_newer_breakpoints_file_is_reported_and_never_overwritten() {
    let f = fixture("a\nb\n");
    let p = f.program.clone();
    drop(f.ide);
    let path = f.dir.path().join("config/breakpoints.toml");
    for text in ["not [valid toml", "version = 99\n"] {
        fs::write(&path, text).unwrap();
        let mut ide = open(f.dir.path(), &f.root);
        assert!(!ide.breakpoint_problems().is_empty(), "{text}");
        ide.toggle_breakpoint(&p, 1).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text, "kept as it was");
    }
}

#[test]
fn options_are_checked_and_clearing_removes_everything() {
    let mut f = fixture("a\nb\n");
    let p = f.program.clone();
    let err = f
        .ide
        .set_breakpoint(&p, 1, options(Some("a\nb"), None, None), true)
        .unwrap_err();
    assert!(err.contains("condition"), "{err}");
    assert!(
        f.ide
            .set_breakpoint(&p, 0, BreakpointOptions::default(), true)
            .is_err()
    );
    assert!(f.ide.breakpoints().is_empty());
    // Blank options are an ordinary breakpoint.
    f.ide
        .set_breakpoint(&p, 1, options(Some("  "), Some(""), None), true)
        .unwrap();
    assert!(f.ide.breakpoint(&p, 1).unwrap().options.is_plain());
    // Toggling a breakpoint with options removes it with them.
    f.ide
        .set_breakpoint(&p, 2, options(Some("x"), None, None), true)
        .unwrap();
    assert!(!f.ide.toggle_breakpoint(&p, 2).unwrap());
    assert!(f.ide.breakpoint(&p, 2).is_none());
    f.ide.clear_breakpoints().unwrap();
    assert!(f.ide.breakpoints().is_empty());
}
