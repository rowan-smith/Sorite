//! Session-addressed debugger operations and ownership (AG-002): an
//! operation names its session, thread and stop instead of using focus;
//! a session an agent session holds never moves the person's view; a
//! stale stop is refused with a typed error; stopping by holder ends
//! exactly the holder's sessions.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{DebugOpError, DebugTarget, Holder, Resume, SessionState, ViewEffects};
use ide_core::documents::DocumentId;
use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
use ide_core::{Ide, IdeEvent, IdeOptions};

const AGENT: Holder = Holder::AgentSession(1);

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

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    // Windows: agent-held trees need the suspended start (E-02, test
    // builds only until it is approved).
    #[cfg(windows)]
    ide_process::set_suspended_spawner(Some(ide_sys_job::spawn_suspended));
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let program = root.join("program.txt");
    fs::write(&program, "a = 1\nb = 2\nc = 3\nd = 4\nprint(d)\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        program,
        ide,
    }
}

fn launch(f: &Fixture) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: Vec::new(),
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

/// Keep polling for a while; return everything that happened.
fn settle(ide: &mut Ide) -> Vec<IdeEvent> {
    let until = Instant::now() + Duration::from_millis(300);
    let mut all = Vec::new();
    while Instant::now() < until {
        all.extend(ide.poll(Instant::now()));
        std::thread::sleep(Duration::from_millis(3));
    }
    all
}

fn line_of(ide: &Ide, id: u64) -> Option<u32> {
    let session = ide.debug_session_by_id(id)?;
    if *session.state() != SessionState::Stopped {
        return None;
    }
    session.frames().first().map(|f| f.line)
}

fn stop_of(ide: &Ide, id: u64) -> u64 {
    ide.debug_session_by_id(id).unwrap().suspend_generation()
}

fn navigated(events: &[IdeEvent]) -> bool {
    events.iter().any(|e| matches!(e, IdeEvent::Navigate(_)))
}

/// The person's session, paused at line 2 with the editor there.
fn person_paused(f: &mut Fixture) -> (u64, DocumentId) {
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let person = f.ide.start_debugging(launch(f), "person").unwrap();
    let mut events = poll_until(&mut f.ide, "the person's stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !navigated(&events) {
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
        .unwrap();
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));
    (person, doc)
}

#[test]
fn a_held_session_and_addressed_steps_never_move_the_persons_view() {
    let mut f = fixture();
    let (person, doc) = person_paused(&mut f);

    // An agent-held session starts and stops without taking focus.
    let agent = f
        .ide
        .start_debugging_held(launch(&f), "agent", AGENT)
        .unwrap();
    assert_eq!(f.ide.debug_holder(agent), Some(AGENT));
    assert_eq!(f.ide.debug_holder(person), Some(Holder::Person));
    let mut events = poll_until(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, agent) == Some(2)
    });
    events.extend(settle(&mut f.ide));
    assert!(!navigated(&events), "{events:?}");
    assert_eq!(f.ide.debug_label().map(|(id, _)| id), Some(person));
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));

    // Addressed by session, thread and stop: the agent's session moves,
    // the person's view does not.
    let session = f.ide.debug_session_by_id(agent).unwrap();
    let thread = session.stop_info().and_then(|s| s.thread).unwrap();
    let at = DebugTarget::session(agent)
        .thread(thread)
        .at_stop(stop_of(&f.ide, agent));
    f.ide.debug_resume_at(at, Resume::StepOver).unwrap();
    let mut events = poll_until(&mut f.ide, "the agent's step", |ide| {
        line_of(ide, agent) == Some(3)
    });
    events.extend(settle(&mut f.ide));
    assert!(!navigated(&events), "{events:?}");
    assert_eq!(f.ide.debug_label().map(|(id, _)| id), Some(person));
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));
    assert_eq!(
        line_of(&f.ide, person),
        Some(2),
        "the person's program stays"
    );

    // Selecting a frame of the agent's session shows nothing to the person.
    let frame = f.ide.debug_session_by_id(agent).unwrap().frames()[0].id;
    let events = f
        .ide
        .debug_select_frame_at(DebugTarget::session(agent), frame, ViewEffects::None)
        .unwrap();
    assert!(!navigated(&events), "{events:?}");
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));

    // The person's commands still act on the focused session only.
    f.ide.debug_step_over().unwrap();
    poll_until(&mut f.ide, "the person's step", |ide| {
        line_of(ide, person) == Some(3)
    });
    assert_eq!(line_of(&f.ide, agent), Some(3), "the agent's program stays");
    f.ide.debug_stop_session(agent);
    f.ide.debug_stop_session(person);
}

#[test]
fn an_addressed_step_on_the_persons_unfocused_session_leaves_focus_and_caret() {
    let mut f = fixture();
    let (first, doc) = person_paused(&mut f);
    let second = f.ide.start_debugging(launch(&f), "second").unwrap();
    poll_until(&mut f.ide, "the second stop", |ide| {
        line_of(ide, second) == Some(2)
    });
    f.ide.debug_focus(first).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));

    let at = DebugTarget::session(second).at_stop(stop_of(&f.ide, second));
    f.ide.debug_resume_at(at, Resume::StepOver).unwrap();
    let mut events = poll_until(&mut f.ide, "the step", |ide| {
        line_of(ide, second) == Some(3)
    });
    events.extend(settle(&mut f.ide));
    assert!(!navigated(&events), "{events:?}");
    assert_eq!(f.ide.debug_label().map(|(id, _)| id), Some(first));
    assert_eq!(f.ide.caret_display(doc), Some((2, 1)));
    assert_eq!(f.ide.debug_position().map(|(_, l)| l), Some(2));
    f.ide.debug_stop_session(second);
    f.ide.debug_stop_session(first);
}

#[test]
fn a_stale_stop_is_refused_with_a_typed_error() {
    let mut f = fixture();
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    f.ide.toggle_breakpoint(&f.program, 4).unwrap();
    let agent = f
        .ide
        .start_debugging_held(launch(&f), "agent", AGENT)
        .unwrap();
    poll_until(&mut f.ide, "the first stop", |ide| {
        line_of(ide, agent) == Some(2)
    });
    let seen = stop_of(&f.ide, agent);
    let at = DebugTarget::session(agent).at_stop(seen);
    f.ide.debug_resume_at(at, Resume::Continue).unwrap();
    poll_until(&mut f.ide, "the second stop", |ide| {
        line_of(ide, agent) == Some(4)
    });
    let current = stop_of(&f.ide, agent);
    assert!(current > seen, "a resume and a stop bump the generation");

    // Every operation addressed at the old stop is refused, and nothing
    // is sent: the program stays where it is.
    assert_eq!(
        f.ide.debug_resume_at(at, Resume::StepOver),
        Err(DebugOpError::Stale { seen, current })
    );
    assert_eq!(
        f.ide.debug_load_more_frames_at(at),
        Err(DebugOpError::Stale { seen, current })
    );
    settle(&mut f.ide);
    assert_eq!(line_of(&f.ide, agent), Some(4));

    // Other typed refusals.
    assert_eq!(
        f.ide
            .debug_resume_at(DebugTarget::session(999), Resume::Continue),
        Err(DebugOpError::NoSession)
    );
    let unknown_thread = DebugTarget::session(agent).thread(424_242);
    assert!(matches!(
        f.ide.debug_resume_at(unknown_thread, Resume::Continue),
        Err(DebugOpError::Refused(m)) if m.contains("no such thread")
    ));
    f.ide.debug_stop_session(agent);
}

#[test]
fn stopping_by_holder_ends_exactly_the_holders_sessions() {
    let mut f = fixture();
    // Two agent holders at once (the agent-session layer allows one live
    // agent debug session; this test drives the debugger directly).
    f.ide.agent_process_pool().set_holders(2);
    let (person, _) = person_paused(&mut f);
    let agent = f
        .ide
        .start_debugging_held(launch(&f), "agent", AGENT)
        .unwrap();
    let other = f
        .ide
        .start_debugging_held(launch(&f), "other agent", Holder::AgentSession(2))
        .unwrap();
    poll_until(&mut f.ide, "both agent stops", |ide| {
        line_of(ide, agent) == Some(2) && line_of(ide, other) == Some(2)
    });
    assert_eq!(f.ide.debug_held_processes(AGENT).len(), 1);
    assert_eq!(f.ide.debug_held_processes(Holder::Person).len(), 1);

    assert_eq!(f.ide.debug_stop_held(AGENT), 1);
    poll_until(&mut f.ide, "the agent's session to end", |ide| {
        ide.debug_session_by_id(agent)
            .is_some_and(|s| !s.state().is_live())
            && ide.debug_held_processes(AGENT).is_empty()
    });
    assert_eq!(
        line_of(&f.ide, person),
        Some(2),
        "the person's session runs on"
    );
    assert_eq!(
        line_of(&f.ide, other),
        Some(2),
        "another agent session runs on"
    );
    assert_eq!(f.ide.debug_held_processes(Holder::Person).len(), 1);
    assert_eq!(f.ide.debug_held_processes(Holder::AgentSession(2)).len(), 1);
    assert_eq!(f.ide.debug_stop_held(AGENT), 0, "nothing left to stop");
    f.ide.debug_stop_session(other);
    f.ide.debug_stop_session(person);
}

#[test]
fn a_held_session_never_takes_focus_even_when_nothing_else_is_paused() {
    let mut f = fixture();
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let agent = f
        .ide
        .start_debugging_held(launch(&f), "agent", AGENT)
        .unwrap();
    let mut events = poll_until(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, agent) == Some(2)
    });
    events.extend(settle(&mut f.ide));
    assert!(!navigated(&events), "no editor opened: {events:?}");
    assert_eq!(f.ide.debug_label(), None, "focus stays with nothing");
    assert_eq!(f.ide.debug_position(), None);
    // A person's session started now is focused as before.
    let person = f.ide.start_debugging(launch(&f), "person").unwrap();
    assert_eq!(f.ide.debug_label().map(|(id, _)| id), Some(person));
    f.ide.debug_stop_held(AGENT);
    f.ide.debug_stop_session(person);
}
