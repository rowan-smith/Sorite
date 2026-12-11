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
    WatchResult,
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
    }
}

impl Fixture {
    fn start(
        &self,
        flags: &[&str],
        limits: Limits,
        breakpoints: &[u32],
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
            request: RequestKind::Launch,
            arguments: json!({ "program": self.program }),
            target: ide_process::ExecutionTarget::Local,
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
