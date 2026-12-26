//! Sessions against the deterministic fake adapter: sequencing, events
//! before responses, breakpoints, stepping, stale answers, explicit
//! evaluation, refused reverse requests, broken adapters, timeouts, tiny
//! limits and process-tree clean-up.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_debug::{
    AdapterCommand, Children, LaunchSpec, Limits, RequestKind, Session, SessionEvent, SessionState,
    Transport, WatchResult,
};
use ide_process::{Owner, Supervisor};
use serde_json::json;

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

const PROGRAM: &str = "a = 1\nb = 2\n\nc = a + b\nprint(c)\n";

struct Fixture {
    dir: tempfile::TempDir,
    program: PathBuf,
    record: PathBuf,
    supervisor: Supervisor,
    transport: Transport,
}

fn fixture(program: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let program_path = dir.path().join("program.txt");
    std::fs::write(&program_path, program).unwrap();
    Fixture {
        record: dir.path().join("record.log"),
        program: program_path,
        dir,
        supervisor: Supervisor::new(),
        transport: Transport::Stdio,
    }
}

impl Fixture {
    fn start(
        &self,
        flags: &[&str],
        limits: Limits,
        breakpoints: &[u32],
    ) -> Result<Session, ide_debug::SessionError> {
        let arguments = json!({ "program": self.program });
        self.launch(
            flags,
            limits,
            breakpoints,
            self.transport,
            RequestKind::Launch,
            arguments,
        )
    }

    fn launch(
        &self,
        flags: &[&str],
        limits: Limits,
        breakpoints: &[u32],
        transport: Transport,
        request: RequestKind,
        arguments: serde_json::Value,
    ) -> Result<Session, ide_debug::SessionError> {
        let mut args: Vec<String> = flags.iter().map(|f| (*f).to_owned()).collect();
        args.extend([
            "--record".into(),
            self.record.to_string_lossy().into_owned(),
        ]);
        let spec = LaunchSpec {
            adapter: AdapterCommand {
                program: fake_adapter(),
                args,
                cwd: self.dir.path().to_path_buf(),
                env: Vec::new(),
            },
            adapter_id: "fake".into(),
            request,
            arguments,
            target: ide_process::ExecutionTarget::Local,
            transport,
            holder: ide_process::Holder::Person,
        };
        let mut initial = BTreeMap::new();
        if !breakpoints.is_empty() {
            initial.insert(self.program.clone(), breakpoints.to_vec());
        }
        Session::start(
            &spec,
            Owner {
                workspace: self.dir.path().to_path_buf(),
                provider: "fake-dap".into(),
                operation: 1,
            },
            &self.supervisor,
            limits,
            None,
            &(&initial).into(),
        )
    }

    fn commands(&self) -> Vec<String> {
        std::fs::read_to_string(&self.record)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v["command"].as_str().map(str::to_owned))
            .collect()
    }

    fn notes(&self) -> Vec<String> {
        std::fs::read_to_string(&self.record)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.starts_with('{'))
            .map(str::to_owned)
            .collect()
    }
}

fn pump(
    session: &mut Session,
    what: &str,
    mut done: impl FnMut(&Session) -> bool,
) -> Vec<SessionEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    loop {
        events.extend(session.poll(Instant::now()));
        if done(session) {
            return events;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; state {:?}",
            session.state()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn stopped_at(session: &Session, line: u32) -> bool {
    *session.state() == SessionState::Stopped
        && session.frames().first().is_some_and(|f| f.line == line)
        && !session.scopes().is_empty()
}

fn alive(pid: u32) -> bool {
    if cfg!(unix) {
        Path::new(&format!("/proc/{pid}")).exists()
            || Command::new("kill")
                .args(["-0", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    } else {
        false
    }
}

#[test]
fn a_session_runs_to_breakpoints_steps_and_ends_cleanly() {
    let f = fixture(PROGRAM);
    let limits = Limits {
        frames_page: 2,
        ..Limits::default()
    };
    // Line 3 is empty: unverified.
    let mut session = f.start(&["--frames", "4"], limits, &[2, 3]).unwrap();
    let events = pump(&mut session, "the first stop", |s| stopped_at(s, 2));
    assert!(
        events.contains(&SessionEvent::Location {
            path: f.program.clone(),
            line: 2,
            column: 1
        }),
        "{events:?}"
    );
    // Sequencing: configuration after `initialized`, default filters only.
    let commands = f.commands();
    assert_eq!(
        commands[..5],
        [
            "initialize",
            "launch",
            "setBreakpoints",
            "setExceptionBreakpoints",
            "configurationDone"
        ]
    );
    assert!(f.notes().contains(&"FILTERS [\"uncaught\"]".to_owned()));
    let bps = &session.breakpoints()[&f.program];
    assert!(bps[0].verified);
    assert!(!bps[1].verified);
    assert_eq!(bps[1].message.as_deref(), Some("no code on this line"));
    assert!(session.debuggee_pid().is_some());

    // Frames are paged; nothing beyond the call stack and scopes was asked.
    assert_eq!(session.frames().len(), 2);
    assert!(session.more_frames());
    session.load_more_frames().unwrap();
    pump(&mut session, "more frames", |s| s.frames().len() == 4);
    session.load_more_frames().unwrap();
    pump(&mut session, "the last frame", |s| s.frames().len() == 5);
    assert!(!session.more_frames());
    assert!(
        !f.commands().contains(&"variables".to_owned()),
        "variables are lazy"
    );

    // Variables on request; a lazy one is marked; the expensive scope is
    // not fetched.
    session.expand(100).unwrap();
    pump(&mut session, "locals", |s| {
        matches!(s.children(100), Some(Children::Loaded { .. }))
    });
    let Some(Children::Loaded { items, truncated }) = session.children(100) else {
        unreachable!()
    };
    assert!(!truncated);
    assert_eq!(items[0].value, "2");
    assert!(items[2].lazy);
    session.expand(101).unwrap();
    session.expand(200).unwrap();
    pump(&mut session, "children", |s| {
        matches!(s.children(101), Some(Children::Loaded { .. }))
            && matches!(s.children(200), Some(Children::Loaded { .. }))
    });
    let snapshot = session.snapshot().unwrap();
    let safe = |name: &str| {
        snapshot
            .values
            .iter()
            .find(|v| v.provenance.path == name)
            .unwrap_or_else(|| panic!("{name}: {snapshot:?}"))
            .safe_inspection
    };
    assert!(safe("line"));
    assert!(safe("obj.f0"));
    assert!(!safe("getter"), "lazy values would run a getter");
    assert!(!safe("G"), "expensive scope");
    assert_eq!(
        snapshot.values[0].provenance.suspend,
        session.suspend_generation()
    );

    // Watches are evaluated only when asked.
    let watch = session.add_watch("line").unwrap();
    let bad = session.add_watch("boom").unwrap();
    assert!(!f.notes().iter().any(|n| n.starts_with("EVAL")));
    session.evaluate_watch(watch).unwrap();
    session.evaluate_watch(bad).unwrap();
    pump(&mut session, "watch results", |s| {
        s.watches()
            .iter()
            .all(|w| !matches!(w.result, WatchResult::Pending))
    });
    assert!(
        matches!(&session.watches()[0].result, WatchResult::Value { value, .. } if value == "2")
    );
    assert!(matches!(&session.watches()[1].result, WatchResult::Error(e) if e.contains("boom")));

    // A step: stale answers are dropped, the view is cleared on resume.
    let before = session.suspend_generation();
    session.expand(102).unwrap();
    session.step_over().unwrap();
    assert!(session.frames().is_empty() && session.scopes().is_empty());
    assert!(session.children(102).is_none());
    assert!(session.snapshot().is_none());
    assert!(matches!(
        session.watches()[0].result,
        WatchResult::NotEvaluated
    ));
    pump(&mut session, "the step", |s| stopped_at(s, 3));
    assert!(session.suspend_generation() >= before + 2);
    assert!(
        session.children(102).is_none(),
        "the late answer was dropped"
    );

    // Continue past the end: exited, terminated, disconnect, ended.
    session.continue_().unwrap();
    pump(&mut session, "the end", |s| {
        *s.state() == SessionState::Ended
    });
    assert_eq!(session.exit_code(), Some(0));
    assert!(session.console().any(|l| l.text == "done"));
    assert!(
        f.commands()
            .ends_with(&["continue".to_owned(), "disconnect".to_owned()])
    );
    let pid = session.adapter_pid();
    let deadline = Instant::now() + Duration::from_secs(5);
    // The supervisor reaps on its own thread, so on Windows the process can
    // be gone a moment before its registry entry is.
    while (alive(pid) || !f.supervisor.live().is_empty()) && Instant::now() < deadline {
        session.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(pid), "the adapter is gone");
    assert!(f.supervisor.live().is_empty());
}

#[test]
fn breakpoints_change_while_running_and_exceptions_report_details() {
    let f = fixture("x = 1\ny = 2\nraise ValueError\n");
    let mut session = f.start(&[], Limits::default(), &[]).unwrap();
    pump(&mut session, "the exception", |s| {
        stopped_at(s, 3) && s.exception().is_some()
    });
    assert_eq!(session.stop_info().unwrap().reason, "exception");
    assert_eq!(session.exception().unwrap().id, "ValueError");
    // Replace the source's breakpoints; the adapter gets the whole set.
    session.set_breakpoints(&f.program, &[1, 2, 2]).unwrap();
    pump(&mut session, "verification", |s| {
        s.breakpoints()[&f.program].iter().all(|b| b.verified)
    });
    assert_eq!(session.breakpoints()[&f.program].len(), 2);
    session.set_breakpoints(&f.program, &[]).unwrap();
    assert!(session.breakpoints().is_empty());
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
    assert_eq!(*session.state(), SessionState::Ended);
    let commands = f.commands();
    let terminate = commands.iter().position(|c| c == "terminate").unwrap();
    assert_eq!(commands[terminate + 1], "disconnect");
}

#[test]
fn reverse_requests_are_refused_and_nothing_runs() {
    let f = fixture(PROGRAM);
    let marker = Path::new("/tmp/should-not-exist");
    let _ = std::fs::remove_file(marker);
    let mut session = f
        .start(&["--reverse-requests"], Limits::default(), &[])
        .unwrap();
    pump(&mut session, "the refusals", |s| {
        s.refused_requests().len() == 2
    });
    assert_eq!(
        session.refused_requests(),
        ["runInTerminal", "startDebugging"]
    );
    pump(&mut session, "the answers", |_| {
        f.notes().iter().filter(|n| n.starts_with("ANSWER")).count() == 2
    });
    assert!(f.notes().contains(&"ANSWER runInTerminal false".to_owned()));
    assert!(
        f.notes()
            .contains(&"ANSWER startDebugging false".to_owned())
    );
    assert!(!marker.exists());
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn broken_adapters_fail_the_session_with_a_reason() {
    for (flag, expected) in [
        ("--malformed-after-init", "output is invalid"),
        ("--oversized-after-init", "output is invalid"),
        ("--truncate-after-init", "stream ended inside a message"),
        ("--fail-launch", "could not be started: no such program"),
    ] {
        let f = fixture(PROGRAM);
        let mut session = f.start(&[flag], Limits::default(), &[]).unwrap();
        let events = pump(&mut session, flag, |s| !s.state().is_live());
        match session.state() {
            SessionState::Failed(message) => {
                assert!(message.contains(expected), "{flag}: {message}")
            }
            other => panic!("{flag}: {other:?}"),
        }
        assert!(events.iter().any(|e| matches!(e, SessionEvent::Failed(_))));
    }

    // Output cut off partway through a message after the program exited
    // (lldb-dap does this while tearing down): the session ended.
    let f = fixture(PROGRAM);
    let mut session = f
        .start(&["--truncate-at-exit"], Limits::default(), &[])
        .unwrap();
    pump(&mut session, "the end", |s| !s.state().is_live());
    assert_eq!(*session.state(), SessionState::Ended);

    // A crash while running.
    let f = fixture(PROGRAM);
    let mut session = f
        .start(&["--crash-on-continue"], Limits::default(), &[1])
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 1));
    session.continue_().unwrap();
    pump(&mut session, "the crash", |s| !s.state().is_live());
    assert!(
        matches!(session.state(), SessionState::Failed(m) if m.contains("stopped unexpectedly")),
        "{:?}",
        session.state()
    );
    // The shared policy counted the crash and did not restart the adapter.
    assert_eq!(session.supervision().restarts(), 1);
    assert_eq!(session.supervision().restart_at(), None);

    // The target went away: the session ends and nothing restarts.
    let f = fixture(PROGRAM);
    let mut session = f.start(&[], Limits::default(), &[1]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 1));
    let pid = session.adapter_pid();
    session.target_lost();
    assert!(
        matches!(session.state(), SessionState::Failed(m) if m.contains("target disconnected")),
        "{:?}",
        session.state()
    );
    assert!(session.supervision().is_suspended());
    assert!(session.continue_().is_err());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive(pid) {
        assert!(std::time::Instant::now() < deadline, "adapter still alive");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn duplicate_and_late_answers_are_ignored_and_slow_ones_time_out() {
    let f = fixture(PROGRAM);
    let mut session = f
        .start(&["--duplicate-responses"], Limits::default(), &[2])
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    session.continue_().unwrap();
    pump(&mut session, "the end", |s| !s.state().is_live());
    assert_eq!(*session.state(), SessionState::Ended);

    // Launch never answered in time.
    let f = fixture(PROGRAM);
    let limits = Limits {
        launch_timeout: Duration::from_millis(200),
        stop_grace: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut session = f.start(&["--delay", "launch=3000"], limits, &[]).unwrap();
    pump(&mut session, "the timeout", |s| !s.state().is_live());
    assert!(
        matches!(session.state(), SessionState::Failed(m) if m.contains("did not answer in time"))
    );

    // A slow evaluation times out without ending the session.
    let f = fixture(PROGRAM);
    let limits = Limits {
        request_timeout: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut session = f
        .start(&["--delay", "evaluate=1000"], limits, &[2])
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    let w = session.add_watch("x").unwrap();
    session.evaluate_watch(w).unwrap();
    pump(
        &mut session,
        "the watch timeout",
        |s| matches!(&s.watches()[0].result, WatchResult::Error(e) if e.contains("in time")),
    );
    assert_eq!(*session.state(), SessionState::Stopped);
    // The late answer arrives and is ignored.
    std::thread::sleep(Duration::from_millis(900));
    session.poll(Instant::now());
    assert!(matches!(
        &session.watches()[0].result,
        WatchResult::Error(_)
    ));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn tiny_limits_bound_everything() {
    let f = fixture(PROGRAM);
    let limits = Limits {
        max_variables: 2,
        max_frames: 3,
        frames_page: 2,
        max_watches: 1,
        console_lines: 1,
        max_pending: 2,
        ..Limits::default()
    };
    let mut session = f
        .start(
            &[
                "--children",
                "5",
                "--frames",
                "10",
                "--delay",
                "variables=300",
            ],
            limits,
            &[2],
        )
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    session.load_more_frames().unwrap();
    pump(&mut session, "frames", |s| s.frames().len() == 3);
    assert!(!session.more_frames());
    session.expand(101).unwrap();
    session.expand(100).unwrap();
    let err = session.expand(200).unwrap_err();
    assert!(
        err.to_string().contains("too many debugger requests"),
        "{err}"
    );
    pump(&mut session, "children", |s| {
        matches!(s.children(101), Some(Children::Loaded { .. }))
    });
    let Some(Children::Loaded { items, truncated }) = session.children(101) else {
        unreachable!()
    };
    assert_eq!(items.len(), 2);
    assert!(truncated);
    session.add_watch("a").unwrap();
    assert!(session.add_watch("b").is_err());
    session.continue_().unwrap();
    pump(&mut session, "the end", |s| !s.state().is_live());
    assert_eq!(session.console().count(), 1);
    assert!(session.console_dropped() > 0);
}

#[test]
#[cfg(unix)]
fn an_adapter_that_ignores_disconnect_is_killed_with_its_children() {
    let f = fixture(PROGRAM);
    let pid_file = f.dir.path().join("child.pid");
    let limits = Limits {
        stop_grace: Duration::from_millis(300),
        ..Limits::default()
    };
    let mut session = f
        .start(
            &[
                "--ignore-disconnect",
                "--no-terminate",
                "--spawn-child",
                pid_file.to_str().unwrap(),
            ],
            limits,
            &[2],
        )
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    let child: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(alive(child));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
    let deadline = Instant::now() + Duration::from_secs(5);
    while (alive(child) || !f.supervisor.live().is_empty()) && Instant::now() < deadline {
        session.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(child), "the adapter's child was killed");
    assert!(f.supervisor.live().is_empty());
}

/// lldb-dap answers its first `threads` with the list from before the
/// program ran: that one must not be the answer to the first stop.
#[test]
fn the_first_stop_shows_the_threads_there_are_now() {
    let f = fixture(PROGRAM);
    let mut session = f
        .start(&["--threads", "--first-threads"], Limits::default(), &[2])
        .unwrap();
    pump(&mut session, "the threads", |s| {
        stopped_at(s, 2) && s.threads().len() == 2
    });
}

#[test]
fn another_thread_can_be_inspected_and_async_boundaries_are_not_frames() {
    let f = fixture(PROGRAM);
    let mut session = f.start(&["--threads"], Limits::default(), &[2]).unwrap();
    pump(&mut session, "the stop", |s| {
        stopped_at(s, 2) && s.threads().len() == 2
    });
    assert_eq!(session.selected_thread(), Some(1));
    // Choosing the thread already shown changes nothing.
    assert!(session.select_thread(1).unwrap().is_empty());
    assert!(session.select_thread(9).is_err());

    session.select_thread(2).unwrap();
    assert_eq!(session.selected_thread(), Some(2));
    pump(&mut session, "the worker's stack", |s| {
        s.frames().len() == 3 && s.selected_frame() == Some(2000) && !s.scopes().is_empty()
    });
    let frames = session.frames();
    assert_eq!(frames[0].hint, ide_debug::FrameHint::Normal);
    assert_eq!(frames[1].hint, ide_debug::FrameHint::Label);
    assert_eq!(frames[2].hint, ide_debug::FrameHint::Subtle);
    assert_eq!(frames[2].path, None);
    assert_eq!(frames[2].source_reference, Some(7));
    let err = session.select_frame(2001).unwrap_err().to_string();
    assert!(err.contains("async boundary"), "{err}");
    session.select_frame(2002).unwrap();

    // Code with no file comes from the adapter, read-only.
    session.load_source(7).unwrap();
    session.load_source(99).unwrap();
    pump(&mut session, "the sources", |s| {
        matches!(s.source_text(7), Some(ide_debug::SourceText::Loaded { .. }))
            && matches!(s.source_text(99), Some(ide_debug::SourceText::Failed(_)))
    });
    let Some(ide_debug::SourceText::Loaded { text, truncated }) = session.source_text(7) else {
        unreachable!()
    };
    assert!(text.contains("function spawn") && !truncated);
    assert!(session.load_source(0).is_err());

    // The next stop shows the thread that stopped again.
    session.step_over().unwrap();
    assert_eq!(session.selected_thread(), None);
    pump(&mut session, "the step", |s| stopped_at(s, 3));
    assert_eq!(session.selected_thread(), Some(1));

    session.request_loaded_sources().unwrap();
    pump(&mut session, "the loaded sources", |s| {
        s.loaded_sources().len() == 2
    });
    let names: Vec<&str> = session
        .loaded_sources()
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["program", "gen.js"]);
    assert_eq!(
        session.loaded_sources()[0].path.as_deref(),
        Some(f.program.as_path())
    );
    assert_eq!(session.loaded_sources()[1].reference, Some(7));
    assert_eq!(session.process().map(|p| p.name.as_str()), Some("fake"));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn console_expressions_are_explicit_and_late_answers_lose_their_children() {
    let f = fixture(PROGRAM);
    let mut session = f.start(&[], Limits::default(), &[2]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    assert!(session.evaluate_console("   ").is_err());
    session.evaluate_console("obj").unwrap();
    session.evaluate_console("boom").unwrap();
    pump(&mut session, "the answers", |s| {
        s.console().any(|l| l.category == "error") && s.console().any(|l| l.category == "result")
    });
    let lines: Vec<(String, String, i64)> = session
        .console()
        .filter(|l| ["input", "result", "error"].contains(&l.category.as_str()))
        .map(|l| (l.category.clone(), l.text.clone(), l.reference))
        .collect();
    assert_eq!(lines[0], ("input".into(), "obj".into(), 0));
    assert_eq!(lines[1], ("input".into(), "boom".into(), 0));
    assert!(lines.contains(&("result".into(), "Obj".into(), 101)));
    assert!(
        lines
            .iter()
            .any(|(c, t, _)| c == "error" && t.contains("not defined"))
    );
    // The result's children, on request.
    session.expand(101).unwrap();
    pump(
        &mut session,
        "the children",
        |s| matches!(s.children(101), Some(Children::Loaded { items, .. }) if items.len() == 3),
    );
    // A console result never reaches a snapshot (prediction, AI context).
    assert!(session.snapshot().unwrap().values.is_empty());
    // Each expression was evaluated once, only because it was typed.
    let evals: Vec<String> = f
        .notes()
        .into_iter()
        .filter(|n| n.starts_with("EVAL"))
        .collect();
    assert_eq!(evals, ["EVAL obj", "EVAL boom"]);
    // The frame it ran in was the selected one.
    let evaluate = std::fs::read_to_string(&f.record)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v["command"] == "evaluate")
        .unwrap();
    assert_eq!(evaluate["arguments"]["context"], "repl");
    assert_eq!(evaluate["arguments"]["frameId"], 1000);
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());

    // An answer that comes after the program moved on is shown, but its
    // children belonged to the old stop.
    let f = fixture(PROGRAM);
    let limits = Limits {
        max_console_evaluations: 1,
        ..Limits::default()
    };
    let mut session = f.start(&["--delay", "evaluate=400"], limits, &[2]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    session.evaluate_console("obj").unwrap();
    let err = session.evaluate_console("line").unwrap_err().to_string();
    assert!(err.contains("still being evaluated"), "{err}");
    session.step_over().unwrap();
    pump(&mut session, "the late answer", |s| {
        s.console().any(|l| l.category == "result")
    });
    let result = session.console().find(|l| l.category == "result").unwrap();
    assert_eq!((result.text.as_str(), result.reference), ("Obj", 0));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn loaded_sources_follow_events_and_sources_are_bounded() {
    let f = fixture("a = 1\nload\nb = 2\nc = 3\n");
    let limits = Limits {
        max_loaded_sources: 1,
        max_sources: 1,
        max_source_bytes: 5,
        ..Limits::default()
    };
    let mut session = f.start(&[], limits, &[3]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 3));
    // Announced by the adapter as it was loaded.
    assert_eq!(session.loaded_sources().len(), 1);
    assert_eq!(session.loaded_sources()[0].name, "late.js");
    assert_eq!(session.loaded_sources()[0].reference, Some(8));
    // The full list replaces it, cut at the limit.
    session.request_loaded_sources().unwrap();
    pump(&mut session, "the list", |s| {
        s.loaded_sources_dropped() == 1
    });
    assert_eq!(session.loaded_sources()[0].name, "program");

    session.load_source(7).unwrap();
    pump(&mut session, "the source", |s| {
        matches!(s.source_text(7), Some(ide_debug::SourceText::Loaded { .. }))
    });
    assert_eq!(
        session.source_text(7),
        Some(&ide_debug::SourceText::Loaded {
            text: "// ge".into(),
            truncated: true
        })
    );
    // One source kept: the next replaces it.
    session.load_source(8).unwrap();
    assert_eq!(session.source_text(7), None);
    pump(&mut session, "the other source", |s| {
        matches!(s.source_text(8), Some(ide_debug::SourceText::Loaded { .. }))
    });
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());

    // A debugger that does not list loaded sources says so.
    let f = fixture(PROGRAM);
    let mut session = f.start(&["--basic"], Limits::default(), &[2]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    let err = session.request_loaded_sources().unwrap_err().to_string();
    assert!(err.contains("does not list loaded sources"), "{err}");
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn registers_memory_and_disassembly_are_read_only_bounded_and_of_one_stop() {
    use ide_debug::{
        DisassemblyState, InstructionStep, MAX_INSTRUCTIONS, MAX_MEMORY_READ, MemoryState,
    };
    let f = fixture(PROGRAM);
    let mut session = f.start(&["--native"], Limits::default(), &[2]).unwrap();
    pump(&mut session, "the stop", |s| {
        stopped_at(s, 2) && s.scopes().len() == 3
    });
    let registers = session.scopes().iter().find(|s| s.registers).unwrap();
    assert_eq!(registers.name, "Registers");
    let reference = registers.reference;
    session.expand(reference).unwrap();
    session.expand(100).unwrap();
    pump(&mut session, "registers and locals", |s| {
        matches!(s.children(reference), Some(Children::Loaded { .. }))
            && matches!(s.children(100), Some(Children::Loaded { .. }))
    });
    let Some(Children::Loaded { items, .. }) = session.children(100) else {
        unreachable!()
    };
    let memory = items
        .iter()
        .find(|v| v.name == "obj")
        .unwrap()
        .memory_reference
        .clone();
    assert_eq!(memory.as_deref(), Some("0x2000"));

    // Memory: what was asked for, with the unreadable rest counted.
    session.read_memory("0x2000", 60, 8).unwrap();
    pump(&mut session, "the memory", |s| {
        matches!(
            s.memory().map(|m| &m.state),
            Some(MemoryState::Loaded { .. })
        )
    });
    assert_eq!(
        session.memory().unwrap().state,
        MemoryState::Loaded {
            address: "0x203c".into(),
            bytes: vec![60, 61, 62, 63],
            unreadable: 4
        }
    );
    session.read_memory("0x9999", 0, 4).unwrap();
    pump(&mut session, "the refusal", |s| {
        matches!(s.memory().map(|m| &m.state), Some(MemoryState::Failed(_)))
    });
    assert!(session.read_memory("0x2000", 0, 0).is_err());
    assert!(
        session
            .read_memory("0x2000", 0, MAX_MEMORY_READ + 1)
            .is_err()
    );
    assert!(session.read_memory("", 0, 4).is_err());

    // Disassembly with the source carried forward for a mixed view.
    let pointer = session.frames()[0].instruction_pointer.clone().unwrap();
    session.disassemble(&pointer, 0, 4).unwrap();
    pump(&mut session, "the disassembly", |s| {
        matches!(
            s.disassembly().map(|d| &d.state),
            Some(DisassemblyState::Loaded(_))
        )
    });
    let Some(DisassemblyState::Loaded(instructions)) =
        session.disassembly().map(|d| d.state.clone())
    else {
        unreachable!()
    };
    assert_eq!(instructions.len(), 4);
    assert_eq!(instructions[1].address, "0x1004");
    assert_eq!(instructions[1].path.as_deref(), Some(f.program.as_path()));
    assert_eq!(
        instructions
            .iter()
            .map(|i| i.line.unwrap())
            .collect::<Vec<_>>(),
        [1, 1, 2, 2]
    );
    assert!(
        session
            .disassemble(&pointer, 0, MAX_INSTRUCTIONS + 1)
            .is_err()
    );

    // Nothing is ever written to the debuggee.
    assert!(!f.commands().iter().any(|c| c == "writeMemory"));

    // Instruction steps; what was read belonged to the old stop.
    session.step_instruction(InstructionStep::Over).unwrap();
    assert!(session.memory().is_none() && session.disassembly().is_none());
    pump(&mut session, "the step", |s| stopped_at(s, 3));
    assert!(f.notes().contains(&"STEP next instruction".to_owned()));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());

    // An answer longer than asked for is refused, not kept.
    let f = fixture(PROGRAM);
    let mut session = f
        .start(&["--native", "--overread"], Limits::default(), &[2])
        .unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    session.read_memory("0x2000", 0, 4).unwrap();
    pump(
        &mut session,
        "the refusal",
        |s| matches!(s.memory().map(|m| &m.state), Some(MemoryState::Failed(e)) if e.contains("more memory")),
    );
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());

    // A debugger without native support says so.
    let f = fixture(PROGRAM);
    let mut session = f.start(&[], Limits::default(), &[2]).unwrap();
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    assert!(session.scopes().iter().all(|s| !s.registers));
    for err in [
        session.read_memory("0x2000", 0, 4).unwrap_err(),
        session.disassemble("0x1000", 0, 4).unwrap_err(),
        session.step_instruction(InstructionStep::Into).unwrap_err(),
    ] {
        assert!(err.to_string().starts_with("this debugger cannot"), "{err}");
    }
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
}

#[test]
fn an_adapter_server_is_reached_on_loopback_and_child_sessions_join_it() {
    let mut f = fixture(PROGRAM);
    f.transport = Transport::Server;
    let mut parent = f
        .start(&["--server", "--child"], Limits::default(), &[2])
        .unwrap();
    let server = parent.adapter_pid();
    assert!(server > 0);
    let events = pump(&mut parent, "the child request", |s| {
        !s.child_requests().is_empty()
    });
    assert!(events.contains(&SessionEvent::ChildRequested));
    let port = parent.server_port().expect("the server's port");
    let request = parent.take_child_requests().remove(0);
    assert_eq!(request.request, RequestKind::Launch);
    assert_eq!(request.configuration["__pendingTargetId"], "child-1");

    // The child joins the same server; no process of its own.
    let mut child = f
        .launch(
            &[],
            Limits::default(),
            &[2],
            Transport::Connect { port },
            request.request,
            request.configuration.clone(),
        )
        .unwrap();
    parent.answer_child(request.seq, Ok(()));
    assert_eq!(child.adapter_pid(), 0);
    assert_eq!(child.server_port(), Some(port));
    pump(&mut child, "the child's stop", |s| stopped_at(s, 2));
    pump(&mut parent, "the answer", |_| {
        f.notes().contains(&"ANSWER startDebugging true".to_owned())
    });
    // The parent itself never stopped.
    assert_eq!(*parent.state(), SessionState::Running);

    // Ending the child leaves the parent and its server running.
    child.stop();
    pump(&mut child, "the child's end", |s| !s.state().is_live());
    parent.poll(Instant::now());
    assert!(parent.state().is_live());
    if cfg!(unix) {
        assert!(alive(server));
    }
    parent.stop();
    pump(&mut parent, "the end", |s| !s.state().is_live());
    if cfg!(unix) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(server) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(server), "the adapter server outlived its session");
    }
}

#[test]
fn a_refused_child_is_reported_and_a_silent_server_fails_the_session() {
    let mut f = fixture(PROGRAM);
    f.transport = Transport::Server;
    let mut parent = f
        .start(&["--server", "--child"], Limits::default(), &[])
        .unwrap();
    pump(&mut parent, "the child request", |s| {
        !s.child_requests().is_empty()
    });
    let request = parent.take_child_requests().remove(0);
    parent.answer_child(request.seq, Err("too many debug sessions".into()));
    pump(&mut parent, "the refusal", |s| {
        s.console()
            .any(|l| l.text.contains("too many debug sessions"))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f
        .notes()
        .contains(&"ANSWER startDebugging false".to_owned())
    {
        assert!(
            Instant::now() < deadline,
            "the adapter never got the refusal"
        );
        parent.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    parent.stop();
    pump(&mut parent, "the end", |s| !s.state().is_live());

    // A server that never says where it listens: the launch times out
    // and the process is ended.
    let mut f = fixture(PROGRAM);
    f.transport = Transport::Server;
    let limits = Limits {
        launch_timeout: Duration::from_millis(300),
        stop_grace: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut session = f
        .start(&["--server", "--never-announce"], limits, &[])
        .unwrap();
    let pid = session.adapter_pid();
    pump(&mut session, "the failure", |s| !s.state().is_live());
    assert!(
        matches!(session.state(), SessionState::Failed(_)),
        "{:?}",
        session.state()
    );
    if cfg!(unix) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(pid));
    }

    // A port nothing listens on.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let f = fixture(PROGRAM);
    let mut session = f
        .launch(
            &[],
            Limits::default(),
            &[],
            Transport::Connect { port },
            RequestKind::Launch,
            json!({}),
        )
        .unwrap();
    pump(&mut session, "the failure", |s| !s.state().is_live());
    assert!(
        matches!(session.state(), SessionState::Failed(m) if m.contains("could not connect")),
        "{:?}",
        session.state()
    );
}

/// The fake adapter started as a server by hand; ended when dropped.
struct ServerProcess(std::process::Child);

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start the fake adapter as a server by hand; its port.
fn fake_server() -> (ServerProcess, u16) {
    fake_server_with(&[])
}

fn fake_server_with(flags: &[&str]) -> (ServerProcess, u16) {
    use std::io::BufRead;
    let mut server = ServerProcess(
        Command::new(fake_adapter())
            .arg("--server")
            .args(flags)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut out = std::io::BufReader::new(server.0.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap_or(0) > 0,
            "the server ended"
        );
        if let Some(port) = ide_debug::connection::announced_port(&line) {
            std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
            return (server, port);
        }
    }
}

#[test]
fn a_deferred_session_waits_for_its_port_and_gets_its_arguments_first() {
    let f = fixture(PROGRAM);
    let mut session = f
        .launch(
            &[],
            Limits::default(),
            &[2],
            Transport::Deferred,
            RequestKind::Launch,
            json!({}),
        )
        .unwrap();
    assert_eq!(*session.state(), SessionState::Launching);
    assert_eq!(session.adapter_pid(), 0);
    // Resolved values go into the launch arguments before they are sent.
    session
        .set_launch_argument("/program", json!(f.program))
        .unwrap();
    session
        .set_launch_argument("/nested/value", json!(1))
        .unwrap();
    assert!(session.set_launch_argument("//", json!(1)).is_err());
    std::thread::sleep(Duration::from_millis(50));
    session.poll(Instant::now());
    assert_eq!(*session.state(), SessionState::Launching);

    let (server, port) = fake_server();
    session.connect(Ok(ide_debug::Endpoint::port(port)));
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    assert!(session.set_launch_argument("/program", json!("x")).is_err());
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
    drop(server);

    // No adapter after all: the session fails with the reason.
    let mut session = f
        .launch(
            &[],
            Limits::default(),
            &[],
            Transport::Deferred,
            RequestKind::Launch,
            json!({}),
        )
        .unwrap();
    session.connect(Err(
        "the language server could not start the debugger".into()
    ));
    pump(&mut session, "the failure", |s| !s.state().is_live());
    assert_eq!(
        *session.state(),
        SessionState::Failed("the language server could not start the debugger".into())
    );

    // Not told yet: nothing times out (the owner bounds the wait); once
    // told, answers are timed from then.
    let limits = Limits {
        launch_timeout: Duration::from_millis(200),
        ..Limits::default()
    };
    let mut session = f
        .launch(
            &[],
            limits,
            &[],
            Transport::Deferred,
            RequestKind::Launch,
            json!({}),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    session.poll(Instant::now());
    assert_eq!(*session.state(), SessionState::Launching);
    assert_eq!(session.next_deadline(), None);
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    session.connect(Ok(ide_debug::Endpoint::port(
        silent.local_addr().unwrap().port(),
    )));
    pump(&mut session, "the timeout", |s| !s.state().is_live());
    assert!(matches!(session.state(), SessionState::Failed(m) if m.contains("in time")));
}

#[test]
fn an_adapter_listening_beyond_loopback_is_refused_and_tokens_are_sent_first() {
    // Listening on every interface: refused, though the host would only
    // connect through loopback.
    let mut f = fixture(PROGRAM);
    f.transport = Transport::Server;
    let exposed = ide_debug::connection::exposure;
    let wildcard = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let detectable = exposed(wildcard.local_addr().unwrap().port()).is_some();
    drop(wildcard);
    if detectable {
        let mut session = f
            .start(&["--server", "--bind", "0.0.0.0"], Limits::default(), &[])
            .unwrap();
        pump(&mut session, "the refusal", |s| !s.state().is_live());
        assert!(
            matches!(session.state(), SessionState::Failed(m) if m.contains("not only on loopback")),
            "{:?}",
            session.state()
        );
        // Deferred ports are checked the same way.
        let (_server, port) = fake_server_with(&["--bind", "0.0.0.0"]);
        let mut session = f
            .launch(
                &[],
                Limits::default(),
                &[],
                Transport::Deferred,
                RequestKind::Launch,
                json!({ "program": f.program }),
            )
            .unwrap();
        session.connect(Ok(ide_debug::Endpoint::port(port)));
        pump(&mut session, "the refusal", |s| !s.state().is_live());
        assert!(
            matches!(session.state(), SessionState::Failed(m) if m.contains("not only on loopback")),
            "{:?}",
            session.state()
        );
    }

    // A server that wants a token gets it before any protocol message...
    let (server, port) = fake_server_with(&["--token", "s3cret"]);
    let mut session = f
        .launch(
            &[],
            Limits::default(),
            &[2],
            Transport::Deferred,
            RequestKind::Launch,
            json!({ "program": f.program }),
        )
        .unwrap();
    session.connect(Ok(ide_debug::Endpoint {
        port,
        handshake: Some(b"AUTH s3cret\n".to_vec()),
    }));
    pump(&mut session, "the stop", |s| stopped_at(s, 2));
    session.stop();
    pump(&mut session, "the end", |s| !s.state().is_live());
    // ...and without it the server ends the connection.
    let limits = Limits {
        launch_timeout: Duration::from_millis(500),
        ..Limits::default()
    };
    let mut session = f
        .launch(
            &[],
            limits,
            &[],
            Transport::Deferred,
            RequestKind::Launch,
            json!({ "program": f.program }),
        )
        .unwrap();
    session.connect(Ok(ide_debug::Endpoint::port(port)));
    pump(&mut session, "the failure", |s| !s.state().is_live());
    assert!(matches!(session.state(), SessionState::Failed(_)));
    drop(server);
    // The token is never printed.
    let endpoint = ide_debug::Endpoint {
        port: 1,
        handshake: Some(b"AUTH s3cret\n".to_vec()),
    };
    assert!(!format!("{endpoint:?}").contains("s3cret"));
}

#[test]
fn child_sessions_only_join_targets_the_adapter_started() {
    use ide_debug::check_child_configuration as check;
    let parent = json!({ "type": "pwa-node", "program": "/w/main.js" });
    let launch = RequestKind::Launch;
    assert!(
        check(
            &parent,
            launch,
            &json!({ "type": "pwa-node", "name": "main.js", "__pendingTargetId": "t1" })
        )
        .is_ok()
    );
    for (configuration, reason) in [
        (json!({ "name": "x" }), "without naming a target"),
        (
            json!({ "type": "node", "__pendingTargetId": "t1" }),
            "cannot be a `node` session",
        ),
        (
            json!({ "__pendingTargetId": "t1", "program": "/bin/sh" }),
            "`program`",
        ),
        (
            json!({ "__pendingTargetId": "t1", "processId": 1 }),
            "`processId`",
        ),
        (
            json!({ "__pendingTargetId": "t1", "port": 9229, "address": "10.0.0.2" }),
            "`address`",
        ),
        (
            json!({ "__pendingTargetId": "t1", "env": { "A": "1" } }),
            "`env`",
        ),
        (
            json!({ "__pendingTargetId": { "nested": 1 } }),
            "short value",
        ),
        (
            json!({ "__pendingTargetId": "t1", "request": "attach" }),
            "differs",
        ),
        (json!("text"), "must be an object"),
    ] {
        let err = check(&parent, launch, &configuration).unwrap_err();
        assert!(err.contains(reason), "{configuration}: {err}");
    }

    // Through a real exchange: the adapter's request is answered with the
    // refusal and never reaches the owner.
    for config in [
        r#"{"type":"fake","__pendingTargetId":"child-1","program":"/bin/sh"}"#,
        r#"{"type":"fake","__pendingTargetId":"child-1","processId":1}"#,
        r#"{"type":"fake","name":"worker"}"#,
        "[1]",
    ] {
        let mut f = fixture(PROGRAM);
        f.transport = Transport::Server;
        let mut parent = f
            .start(
                &["--server", "--child", "--child-config", config],
                Limits::default(),
                &[],
            )
            .unwrap();
        pump(&mut parent, "the refusal", |_| {
            f.notes()
                .contains(&"ANSWER startDebugging false".to_owned())
        });
        assert!(parent.child_requests().is_empty(), "{config}");
        assert!(
            parent.console().any(|l| l.text.contains("child session")),
            "{config}"
        );
        parent.stop();
        pump(&mut parent, "the end", |s| !s.state().is_live());
    }
}
