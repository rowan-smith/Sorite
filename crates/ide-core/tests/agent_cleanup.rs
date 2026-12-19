//! Interruption, takeover, revocation and cleanup (AG-005, specification
//! sections 4.5 and 7): with synthetic agent sessions and the fake debug
//! adapter, every way a session ends cleans up exactly what it owns and
//! nothing of the person's; takeover hands live sessions to the person
//! before cleanup can reach them; late results never reach the agent.
//! Agent launches arrive with AG-007, so sessions here are started with
//! the test-only held launch and recorded in the ledger directly.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_contracts::wire::{AgentSessionId, CharterBudgets, CharterRequest, OperationClass};
use ide_core::agent_sessions::{
    AgentRefusal, AgentSessionState, AuditOutcome, CLEANUP_FORCE_GRACE, CLEANUP_STEP_DEADLINE,
    EndReason, OwnedResource, Revocation, RouteBinding,
};
use ide_core::config::ConfigPaths;
use ide_core::debug::{DebugTarget, Holder, Resume, SessionState};
use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
use ide_core::text::{EditCommand, Movement};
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
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("w");
    fs::create_dir_all(&root).unwrap();
    let program = root.join("program.txt");
    fs::write(&program, "a = 1\nb = 2\nc = 3\nd = 4\nprint(d)\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        program,
        ide,
    }
}

fn plan(f: &Fixture, args: &[&str]) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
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

fn route() -> RouteBinding {
    RouteBinding {
        provider: "local".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

fn approve(ide: &mut Ide, budgets: Option<CharterBudgets>) -> AgentSessionId {
    let req = CharterRequest {
        roots: ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: vec![
            "debug.observe".into(),
            "debug.execution".into(),
            "debug.terminate".into(),
        ],
        budgets,
        purpose: "find why the total is wrong".into(),
    };
    let draft = ide.agent_charter_draft(7, route(), &req).unwrap();
    ide.approve_agent_charter(draft).unwrap()
}

fn holder(id: AgentSessionId) -> Holder {
    Holder::AgentSession(id.0)
}

fn state(ide: &Ide, id: AgentSessionId) -> AgentSessionState {
    ide.agent_session(id).unwrap().state
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn line_of(ide: &Ide, id: u64) -> Option<u32> {
    let session = ide.debug_session_by_id(id)?;
    if *session.state() != SessionState::Stopped {
        return None;
    }
    session.frames().first().map(|f| f.line)
}

fn live(ide: &Ide, id: u64) -> bool {
    ide.debug_session_by_id(id)
        .is_some_and(|s| s.state().is_live())
}

/// The person's own session, paused at line 2 on the person's breakpoint.
fn person_paused(f: &mut Fixture) -> u64 {
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let person = f.ide.start_debugging(plan(f, &[]), "person").unwrap();
    poll_until(&mut f.ide, "the person's stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    person
}

/// An agent-held session paused at line 2, recorded in `id`'s ledger.
fn agent_paused(f: &mut Fixture, id: AgentSessionId, args: &[&str]) -> u64 {
    if !f.ide.breakpoints().contains_key(&f.program) {
        f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    }
    let session = f
        .ide
        .start_debugging_held(plan(f, args), "agent", holder(id))
        .unwrap();
    f.ide
        .agent_own_for_test(id, OwnedResource::DebugSession(session))
        .unwrap();
    poll_until(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, session) == Some(2)
    });
    session
}

fn closed(ide: &Ide, id: AgentSessionId) -> bool {
    ide.agent_session(id).is_some_and(|v| v.state.is_closed())
}

fn report(ide: &Ide, id: AgentSessionId) -> Vec<String> {
    ide.agent_session(id).unwrap().cleanup_report
}

fn sealed_reports(ide: &Ide, id: AgentSessionId) -> usize {
    ide.agent_session(id)
        .unwrap()
        .audit
        .iter()
        .filter(|r| r.operation == "cleanup report")
        .count()
}

/// No adapter process tree the agent session held is left.
fn no_trees_left(ide: &mut Ide, id: AgentSessionId) {
    poll_until(ide, "the agent's process trees to go", |ide| {
        ide.debug_held_processes(holder(id)).is_empty()
    });
}

/// End `id` one way, then check the cleanup: the agent's session and
/// trees are gone, the person's session, breakpoint and files are not.
fn ends_cleanly(end: impl FnOnce(&mut Fixture, AgentSessionId), why: EndReason) {
    let mut f = fixture();
    let person = person_paused(&mut f);
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &[]);
    let temp = f.ide.agent_temp_folder(id).unwrap();
    fs::create_dir_all(temp.join("scratch")).unwrap();
    fs::write(temp.join("scratch/out.txt"), "x").unwrap();
    f.ide
        .agent_own_for_test(id, OwnedResource::TempFolder(temp.clone()))
        .unwrap();
    // A folder outside the session's temporary folder is never deleted,
    // even when the ledger names it.
    let outside = f.root.join("keep");
    fs::create_dir_all(&outside).unwrap();
    f.ide
        .agent_own_for_test(id, OwnedResource::TempFolder(outside.clone()))
        .unwrap();
    f.ide
        .agent_own_for_test(id, OwnedResource::Breakpoint(41))
        .unwrap();

    end(&mut f, id);
    poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
    assert_eq!(state(&f.ide, id), AgentSessionState::Closed(why));
    assert!(!live(&f.ide, agent), "the agent's session is stopped");
    no_trees_left(&mut f.ide, id);
    let lines = report(&f.ide, id);
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("debug session {agent}"))),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("breakpoint 41")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("left in place")),
        "{lines:?}"
    );
    assert_eq!(sealed_reports(&f.ide, id), 1);
    assert!(f.ide.agent_session(id).unwrap().ledger.is_empty());

    // Nothing of the person's moved.
    assert!(live(&f.ide, person));
    assert_eq!(line_of(&f.ide, person), Some(2));
    assert_eq!(f.ide.debug_holder(person), Some(Holder::Person));
    assert!(f.ide.breakpoints()[&f.program].contains(&2));
    assert!(outside.is_dir());
    let deadline = Instant::now() + Duration::from_secs(10);
    while temp.exists() {
        assert!(Instant::now() < deadline, "the temporary folder stays");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Cleanup again changes nothing.
    let audit = f.ide.agent_session(id).unwrap().audit.len();
    f.ide.end_agent_session(id);
    f.ide
        .agent_cleanup_at(Instant::now() + Duration::from_secs(600));
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.agent_session(id).unwrap().audit.len(), audit);
    assert!(live(&f.ide, person));
    f.ide.debug_stop_session(person);
}

#[test]
fn completion_cleans_up_only_what_the_agent_owns() {
    ends_cleanly(
        |f, id| f.ide.complete_agent_session(id),
        EndReason::Completed,
    );
}

#[test]
fn ending_by_the_person_cleans_up() {
    ends_cleanly(
        |f, id| f.ide.end_agent_session(id),
        EndReason::EndedByPerson,
    );
}

#[test]
fn an_interrupted_then_ended_session_cleans_up() {
    ends_cleanly(
        |f, id| {
            f.ide.interrupt_agent_session(id, false).unwrap();
            f.ide.end_agent_session(id);
        },
        EndReason::EndedByPerson,
    );
}

#[test]
fn expiry_cleans_up() {
    ends_cleanly(
        |f, _| {
            f.ide
                .agent_sessions_poll_at(Instant::now() + Duration::from_secs(61 * 60));
        },
        EndReason::Expired,
    );
}

#[test]
fn revocation_cleans_up() {
    ends_cleanly(
        |f, _| {
            f.ide.agent_route_changed(
                7,
                &RouteBinding {
                    model: "other".into(),
                    ..route()
                },
            )
        },
        EndReason::Revoked(Revocation::RouteChanged),
    );
}

#[test]
fn an_adapter_crash_leaves_nothing_owned() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &["--crash-on-continue"]);
    f.ide
        .debug_resume_at(DebugTarget::session(agent), Resume::Continue)
        .unwrap();
    poll_until(&mut f.ide, "the crash to be noticed", |ide| {
        ide.agent_session(id).unwrap().ledger.is_empty()
    });
    assert!(!live(&f.ide, agent));
    assert_eq!(state(&f.ide, id), AgentSessionState::Active);
    assert!(
        f.ide
            .agent_session(id)
            .unwrap()
            .audit
            .iter()
            .any(|r| r.operation == "debug session ended")
    );
    no_trees_left(&mut f.ide, id);
    f.ide.end_agent_session(id);
    assert!(closed(&f.ide, id));
}

#[test]
fn a_program_that_ends_on_its_own_leaves_nothing_owned() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &[]);
    // No breakpoint further on: the program runs to its end.
    f.ide
        .debug_resume_at(DebugTarget::session(agent), Resume::Continue)
        .unwrap();
    poll_until(&mut f.ide, "the end to be noticed", |ide| {
        ide.agent_session(id).unwrap().ledger.is_empty()
    });
    no_trees_left(&mut f.ide, id);
    f.ide.end_agent_session(id);
    assert!(closed(&f.ide, id));
}

#[test]
fn an_adapter_that_ignores_the_stop_is_forced_after_the_deadline() {
    let mut f = fixture();
    let person = person_paused(&mut f);
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &["--ignore-disconnect", "--no-terminate"]);
    f.ide.end_agent_session(id);
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Draining(EndReason::EndedByPerson)
    );
    // Past the step deadline: the agent's trees are killed.
    f.ide
        .agent_cleanup_at(Instant::now() + CLEANUP_STEP_DEADLINE);
    poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
    assert!(!live(&f.ide, agent));
    no_trees_left(&mut f.ide, id);
    assert!(live(&f.ide, person), "the person's session is untouched");
    f.ide.debug_stop_session(person);
}

#[test]
fn interrupt_with_requests_in_flight_delivers_nothing_late() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    let query = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugObserve, "stackTrace")
        .unwrap();
    let step = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugExecution, "next")
        .unwrap();
    let before = f.ide.agent_session(id).unwrap().generation;
    f.ide.interrupt_agent_session(id, false).unwrap();
    let view = f.ide.agent_session(id).unwrap();
    assert!(view.generation > before);
    // Request cancellation is not effect cancellation: both stay listed
    // for the person until their outcome is known.
    assert_eq!(view.in_flight.len(), 2);

    // Nothing is admitted afterwards, at either generation.
    for g in [before, view.generation] {
        assert!(matches!(
            f.ide
                .agent_admit_for_test(id, g, OperationClass::DebugObserve, &route(), "op"),
            Err(AgentRefusal::Stale { .. } | AgentRefusal::NotActive(_))
        ));
    }
    // The answers arrive late: neither reaches the agent; the step is
    // shown to the person as an effect that may have happened.
    assert!(!f.ide.agent_result_for_test(id, query));
    assert!(!f.ide.agent_result_for_test(id, step));
    let view = f.ide.agent_session(id).unwrap();
    assert!(view.in_flight.is_empty());
    assert_eq!(view.late.len(), 2);
    assert!(
        view.late
            .iter()
            .any(|l| l.operation == "next" && l.effect_possible)
    );
    assert!(
        view.late
            .iter()
            .any(|l| l.operation == "stackTrace" && !l.effect_possible)
    );
    assert_eq!(
        view.audit
            .iter()
            .filter(|r| r.outcome == AuditOutcome::Stale
                && r.targets.iter().any(|t| t.contains("late result")))
            .count(),
        2
    );

    // After a resume, an answer to something dispatched before the
    // interrupt is still not delivered (older generation).
    let again = {
        f.ide.resume_agent_session(id).unwrap();
        let t = f
            .ide
            .agent_dispatched_for_test(id, OperationClass::DebugObserve, "scopes")
            .unwrap();
        f.ide.interrupt_agent_session(id, true).unwrap();
        f.ide.resume_agent_session(id).unwrap();
        t
    };
    assert!(!f.ide.agent_result_for_test(id, again));
    // A current one is delivered.
    let now = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugObserve, "threads")
        .unwrap();
    assert!(f.ide.agent_result_for_test(id, now));
}

#[test]
fn a_step_dispatched_before_an_interrupt_is_reported_to_the_person_not_the_agent() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &["--delay", "next=300"]);
    let token = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugExecution, "next")
        .unwrap();
    f.ide
        .debug_resume_at(DebugTarget::session(agent), Resume::StepOver)
        .unwrap();
    f.ide.interrupt_agent_session(id, false).unwrap();
    // The step still happens: the program moves on.
    poll_until(&mut f.ide, "the step", |ide| line_of(ide, agent) == Some(3));
    assert!(!f.ide.agent_result_for_test(id, token));
    let late = f.ide.agent_session(id).unwrap().late;
    assert_eq!(late.len(), 1);
    assert!(late[0].effect_possible && !late[0].unknown);
    f.ide.end_agent_session(id);
    poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
}

#[test]
fn operations_still_in_flight_at_the_deadline_are_settled_as_unknown() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    f.ide
        .agent_dispatched_for_test(id, OperationClass::DebugExecution, "continue")
        .unwrap();
    f.ide.end_agent_session(id);
    assert!(matches!(state(&f.ide, id), AgentSessionState::Draining(_)));
    f.ide.agent_cleanup_at(Instant::now());
    assert!(matches!(state(&f.ide, id), AgentSessionState::Draining(_)));
    f.ide
        .agent_cleanup_at(Instant::now() + CLEANUP_STEP_DEADLINE);
    assert!(closed(&f.ide, id));
    let view = f.ide.agent_session(id).unwrap();
    assert!(view.late[0].unknown && view.late[0].effect_possible);
    assert!(
        view.cleanup_report
            .iter()
            .any(|l| l.contains("outcome unknown")),
        "{:?}",
        view.cleanup_report
    );
}

#[test]
fn takeover_hands_the_session_to_the_person_and_cleanup_cannot_touch_it() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &[]);
    let tree = f.ide.debug_held_processes(holder(id));
    assert_eq!(tree.len(), 1);
    let in_flight = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugObserve, "variables")
        .unwrap();
    let g = f.ide.agent_session(id).unwrap().generation;

    f.ide.take_over_agent_session(id).unwrap();
    // The agent's rights end at once.
    assert!(
        f.ide
            .agent_admit_for_test(id, g, OperationClass::DebugObserve, &route(), "op")
            .is_err()
    );
    assert!(!f.ide.agent_result_for_test(id, in_flight));
    // The session and its adapter tree are the person's now.
    assert_eq!(f.ide.debug_holder(agent), Some(Holder::Person));
    assert!(f.ide.debug_held_processes(holder(id)).is_empty());
    assert!(
        f.ide
            .debug_held_processes(Holder::Person)
            .contains(&tree[0])
    );
    let lines = report(&f.ide, id);
    assert!(
        lines.iter().any(|l| l.contains("handed to you")),
        "{lines:?}"
    );

    // Cleanup, a stop by the agent's holder and a late pass long after
    // change nothing transferred.
    assert_eq!(f.ide.debug_stop_held(holder(id)), 0);
    f.ide.end_agent_session(id);
    f.ide
        .agent_cleanup_at(Instant::now() + Duration::from_secs(600));
    poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::TakenOver)
    );
    std::thread::sleep(Duration::from_millis(100));
    f.ide.poll(Instant::now());
    assert!(live(&f.ide, agent));

    // The person can step it.
    f.ide.debug_focus(agent).unwrap();
    f.ide.debug_step_over().unwrap();
    poll_until(&mut f.ide, "the person's step", |ide| {
        line_of(ide, agent) == Some(3)
    });
    f.ide.debug_stop_session(agent);
}

#[test]
fn a_hundred_session_cycles_leak_nothing() {
    let mut f = fixture();
    let first = approve(&mut f.ide, None);
    let base = f.ide.agent_temp_folder(first).unwrap();
    let base = base.parent().unwrap().to_owned();
    let mut last = None;
    for i in 0..100 {
        let id = approve(&mut f.ide, None);
        let temp = f.ide.agent_temp_folder(id).unwrap();
        fs::create_dir_all(&temp).unwrap();
        f.ide
            .agent_own_for_test(id, OwnedResource::TempFolder(temp))
            .unwrap();
        if i % 10 == 0 {
            agent_paused(&mut f, id, &[]);
        }
        f.ide
            .agent_dispatched_for_test(id, OperationClass::DebugObserve, "threads")
            .unwrap();
        f.ide.end_agent_session(id);
        f.ide
            .agent_cleanup_at(Instant::now() + CLEANUP_STEP_DEADLINE + CLEANUP_FORCE_GRACE);
        poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
        no_trees_left(&mut f.ide, id);
        last = Some(id);
    }
    let last = last.unwrap();
    // Closed sessions kept in memory stay bounded; no tree, no debug
    // session and no temporary folder is left.
    assert!(f.ide.agent_sessions().len() <= 1 + 8);
    assert!(f.ide.agent_session(last).is_some());
    assert!(
        f.ide.debug_sessions().iter().all(|s| !live(&f.ide, s.id)),
        "{:?}",
        f.ide.debug_sessions()
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = fs::read_dir(&base).map_or(0, |d| d.count());
        if left == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "{left} temporary folders left");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn typing_stays_responsive_while_an_agent_adapter_stalls() {
    let mut f = fixture();
    let path = f.root.join("notes.txt");
    fs::write(&path, "notes\n").unwrap();
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.move_caret(doc, Movement::DocumentEnd, false);
    let id = approve(&mut f.ide, None);
    let agent = agent_paused(&mut f, id, &["--delay", "next=3000"]);
    f.ide
        .debug_resume_at(DebugTarget::session(agent), Resume::StepOver)
        .unwrap();
    // The stalled adapter's session is ended while the person types.
    f.ide.end_agent_session(id);
    let mut worst = Duration::ZERO;
    for c in "typing while the adapter stalls".chars() {
        let started = Instant::now();
        f.ide.edit(doc, EditCommand::Type(c.to_string()));
        f.ide.poll(Instant::now());
        worst = worst.max(started.elapsed());
        std::thread::sleep(Duration::from_millis(10));
    }
    // Advisory figure; the check is only that nothing waited on the
    // adapter's three seconds.
    eprintln!("worst keystroke with poll: {worst:?}");
    assert!(worst < Duration::from_secs(1), "{worst:?}");
    assert!(
        f.ide
            .document(doc)
            .unwrap()
            .text
            .text()
            .to_string()
            .ends_with("typing while the adapter stalls")
    );
    f.ide
        .agent_cleanup_at(Instant::now() + CLEANUP_STEP_DEADLINE);
    poll_until(&mut f.ide, "cleanup", |ide| closed(ide, id));
    no_trees_left(&mut f.ide, id);
}

#[test]
fn shutdown_ends_and_cleans_up_every_agent_session() {
    let mut f = fixture();
    let id = approve(&mut f.ide, None);
    agent_paused(&mut f, id, &["--ignore-disconnect", "--no-terminate"]);
    let other = approve(&mut f.ide, None);
    f.ide.shutdown();
    for s in [id, other] {
        assert_eq!(
            state(&f.ide, s),
            AgentSessionState::Closed(EndReason::Shutdown)
        );
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f.ide.debug_held_processes(holder(id)).is_empty() {
        assert!(Instant::now() < deadline, "a tree outlived shutdown");
        std::thread::sleep(Duration::from_millis(5));
    }
}
