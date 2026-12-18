//! The core's debugger with the fake adapter: trust, breakpoints kept by
//! the core and sent to a running session, navigation to the stop, source
//! match evidence, revocation and clean-up.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{SessionState, SourceMatch};
use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeEvent, IdeOptions};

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
    _dir: tempfile::TempDir,
    root: PathBuf,
    program: PathBuf,
    ide: Ide,
}

fn fixture(trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let program = root.join("program.txt");
    fs::write(&program, "a = 1\nb = 2\nc = 3\nprint(c)\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    Fixture {
        _dir: dir,
        root,
        program,
        ide,
    }
}

fn plan(f: &Fixture, request: DebugRequest) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: Vec::new(),
            cwd: f.root.clone(),
            env: BTreeMap::new(),
        },
        adapter_id: "fake".into(),
        adapter_version: None,
        request,
        arguments: serde_json::json!({ "program": f.program }),
        cwd: f.root.clone(),
        locals_without_side_effects: false,
        transport: ide_core::languages::provider::AdapterTransport::Stdio,
    }
}

fn launch(f: &Fixture) -> LaunchPlan {
    plan(
        f,
        DebugRequest::Launch {
            program: f.program.clone(),
            args: Vec::new(),
        },
    )
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    loop {
        all.extend(ide.poll(Instant::now()));
        if done(ide) {
            return all;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn state(ide: &Ide) -> Option<SessionState> {
    ide.debug_session().map(|s| s.state().clone())
}

#[test]
fn debugging_needs_trust_and_attach_never_joins_this_process_or_process_0() {
    let mut f = fixture(false);
    let err = f.ide.start_debugging(launch(&f), "program").unwrap_err();
    assert!(err.contains("restricted"), "{err}");
    let err = f
        .ide
        .start_debugging(
            plan(&f, DebugRequest::Attach { process_id: 4242 }),
            "attach",
        )
        .unwrap_err();
    assert!(err.contains("restricted"), "attach needs trust too: {err}");
    f.ide.set_workspace_trust(true).unwrap();
    for process_id in [0, std::process::id()] {
        let err = f
            .ide
            .start_debugging(plan(&f, DebugRequest::Attach { process_id }), "attach")
            .unwrap_err();
        assert!(err.contains("cannot attach"), "{process_id}: {err}");
    }
    #[cfg(target_os = "linux")]
    {
        let err = f
            .ide
            .start_debugging(
                plan(
                    &f,
                    DebugRequest::Attach {
                        process_id: u32::MAX - 1,
                    },
                ),
                "attach",
            )
            .unwrap_err();
        assert!(err.contains("no process"), "{err}");
    }
    assert!(f.ide.debug_session().is_none(), "no adapter was started");
    assert!(f.ide.debug_sessions().is_empty());
}

#[test]
fn breakpoints_stops_navigation_and_source_evidence() {
    let mut f = fixture(true);
    assert!(f.ide.toggle_breakpoint(&f.program, 2).unwrap());
    f.ide.start_debugging(launch(&f), "program").unwrap();
    let mut events = poll_until(&mut f.ide, "the stop", |ide| {
        ide.debug_position().is_some_and(|(_, line)| line == 2)
            && ide.debug_session().is_some_and(|s| !s.scopes().is_empty())
    });
    // The file opens in the background, then the editor goes there.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))) {
        assert!(Instant::now() < deadline, "no navigation: {events:?}");
        events.extend(f.ide.poll(Instant::now()));
        std::thread::sleep(Duration::from_millis(3));
    }
    let doc = events
        .iter()
        .find_map(|e| match e {
            IdeEvent::Navigate(doc) => Some(*doc),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{events:?}"));
    assert_eq!(f.ide.document(doc).unwrap().path, f.program);
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));
    assert!(f.ide.breakpoint_status(&f.program, 2).unwrap().verified);

    // Source evidence is recorded in the background.
    poll_until(&mut f.ide, "the evidence", |ide| {
        ide.debug_source_match(&f.program) != SourceMatch::Unknown
    });
    assert_eq!(f.ide.debug_source_match(&f.program), SourceMatch::Verified);
    let (snapshot, source) = f.ide.debug_snapshot().unwrap();
    assert_eq!(source, SourceMatch::Verified);
    assert_eq!(snapshot.frames[0].line, 2);
    // Unsaved edits, then a changed file, are not the running code.
    f.ide.edit(doc, EditCommand::Insert("# ".into()));
    assert!(
        matches!(f.ide.debug_source_match(&f.program), SourceMatch::Changed(m) if m.contains("unsaved"))
    );
    f.ide.undo(doc);
    assert_eq!(f.ide.debug_source_match(&f.program), SourceMatch::Verified);
    fs::write(&f.program, "a = 1\nb = 2\nc = 30\nprint(c)\n").unwrap();
    assert!(
        matches!(f.ide.debug_source_match(&f.program), SourceMatch::Changed(m) if m.contains("changed after"))
    );

    // A breakpoint added while paused reaches the adapter.
    assert!(f.ide.toggle_breakpoint(&f.program, 4).unwrap());
    poll_until(&mut f.ide, "verification", |ide| {
        ide.breakpoint_status(&f.program, 4)
            .is_some_and(|b| b.verified)
    });
    f.ide.debug_continue().unwrap();
    assert!(f.ide.debug_position().is_none(), "cleared on resume");
    poll_until(&mut f.ide, "the second stop", |ide| {
        ide.debug_position().is_some_and(|(_, line)| line == 4)
    });
    f.ide.debug_step_over().unwrap();
    poll_until(&mut f.ide, "the step", |ide| {
        ide.debug_position().is_some_and(|(_, line)| line == 5)
    });
    // Removing every breakpoint, then running to the end.
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    f.ide.toggle_breakpoint(&f.program, 4).unwrap();
    assert!(f.ide.breakpoints().is_empty());
    f.ide.debug_continue().unwrap();
    let events = poll_until(&mut f.ide, "the end", |ide| {
        state(ide) == Some(SessionState::Ended)
    });
    assert!(
        events.iter().any(
            |e| matches!(e, IdeEvent::Notice(n) if format!("{n:?}").contains("Debugging ended"))
        )
    );
    assert!(f.ide.debug_position().is_none());
}

#[test]
fn revoking_trust_ends_the_session_and_its_processes() {
    let mut f = fixture(true);
    f.ide.toggle_breakpoint(&f.program, 1).unwrap();
    f.ide.start_debugging(launch(&f), "program").unwrap();
    poll_until(&mut f.ide, "the stop", |ide| ide.debug_position().is_some());
    let pid = f.ide.debug_session().unwrap().adapter_pid();
    assert!(
        f.ide.next_wakeup().is_some() || f.ide.debug_session().unwrap().pending_requests() == 0
    );
    f.ide.set_workspace_trust(false).unwrap();
    assert_eq!(state(&f.ide), Some(SessionState::Ended));
    assert!(f.ide.debug_position().is_none());
    let err = f.ide.debug_continue().unwrap_err();
    assert!(
        err.contains("no longer trusted") || err.contains("not paused"),
        "{err}"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::path::Path::new(&format!("/proc/{pid}/status")).exists()
        && fs::read_to_string(format!("/proc/{pid}/status")).is_ok_and(|s| !s.contains("zombie"))
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    if cfg!(target_os = "linux") {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        assert!(status.is_empty() || status.contains("zombie"), "{status}");
    }

    // A new session runs beside the old one and takes the focus;
    // stopping it leaves the other running.
    f.ide.set_workspace_trust(true).unwrap();
    let first = f.ide.start_debugging(launch(&f), "one").unwrap();
    let second = f.ide.start_debugging(launch(&f), "two").unwrap();
    assert!(second > first);
    assert_eq!(f.ide.debug_label().unwrap().1, "two");
    poll_until(&mut f.ide, "both stop", |ide| {
        [first, second].iter().all(|id| {
            ide.debug_session_by_id(*id)
                .is_some_and(|s| *s.state() == SessionState::Stopped)
        })
    });
    f.ide.debug_stop_session(second);
    let ended = |ide: &Ide, id| ide.debug_session_by_id(id).map(|s| s.state().clone());
    poll_until(&mut f.ide, "the end", |ide| {
        ended(ide, second) == Some(SessionState::Ended)
    });
    assert!(
        ended(&f.ide, first).is_some_and(|s| s.is_live()),
        "the first keeps going"
    );
    f.ide.debug_focus(first).unwrap();
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the first ends", |ide| {
        ended(ide, first) == Some(SessionState::Ended)
    });
}

#[test]
fn the_ai_snapshot_is_labelled_observed_and_goes_stale_on_resume_and_stop() {
    use ide_core::ai::host::{AiHost, ContextRequest};
    let mut f = fixture(true);
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    f.ide.start_debugging(launch(&f), "program").unwrap();
    poll_until(&mut f.ide, "the stop", |ide| {
        ide.debug_position().is_some_and(|(_, line)| line == 2)
    });
    let first = f.ide.ai_context(&ContextRequest::DebugSnapshot).unwrap();
    assert!(
        first
            .text
            .starts_with("Observed (reported by the debug adapter"),
        "{}",
        first.text
    );
    assert!(
        first.text.contains("program.txt:2 <- selected"),
        "{}",
        first.text
    );
    // Reading it changed nothing in the session.
    assert_eq!(
        f.ide
            .ai_context(&ContextRequest::DebugSnapshot)
            .unwrap()
            .revision,
        first.revision
    );
    assert_eq!(state(&f.ide), Some(SessionState::Stopped));

    f.ide.toggle_breakpoint(&f.program, 3).unwrap();
    poll_until(&mut f.ide, "verification", |ide| {
        ide.breakpoint_status(&f.program, 3)
            .is_some_and(|b| b.verified)
    });
    f.ide.debug_continue().unwrap();
    assert!(
        f.ide.ai_context(&ContextRequest::DebugSnapshot).is_err(),
        "nothing to share while running"
    );
    poll_until(&mut f.ide, "the second stop", |ide| {
        ide.debug_position().is_some_and(|(_, line)| line == 3)
    });
    let second = f.ide.ai_context(&ContextRequest::DebugSnapshot).unwrap();
    assert_ne!(
        second.revision, first.revision,
        "a new stop is a new revision"
    );
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the end", |ide| {
        ide.ai_context(&ContextRequest::DebugSnapshot).is_err()
    });
}
