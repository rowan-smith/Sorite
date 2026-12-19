//! Agent sessions (AG-003, ADR 0076): the charter a person approves, the
//! lifecycle and generation, every automatic revocation, IDE-side budgets
//! per session and across sessions, refusal floods, the in-flight list and
//! the audit trail. Nothing here reaches the debugger yet: admission is
//! called directly (AG-004 routes agent calls through it).

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::wire::{AgentSessionId, CharterBudgets, CharterRequest, OperationClass};
use ide_core::agent_sessions::{
    Acquire, AgentRefusal, AgentSessionState, BudgetKind, CharterDraft, EndReason,
    MAX_LIVE_AGENT_SESSIONS, OwnedResource, Revocation, RouteBinding,
};
use ide_core::config::ConfigPaths;
use ide_core::invalidations::Invalidation;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions};

const SHARED: &str = r#"
version = 1

[[configuration]]
id = "api"
name = "API"
type = "custom"
program = "dotnet"
args = ["run"]

[[configuration]]
id = "web"
name = "Frontend"
type = "custom"
program = "npm"
args = ["run", "dev"]
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    config: PathBuf,
    ide: Ide,
}

fn fixture(ai: bool) -> Fixture {
    ide_core::containment::use_test_supervisor();
    // Windows: agent-held trees need the suspended start (E-02, test
    // builds only until it is approved).
    #[cfg(windows)]
    ide_process::set_suspended_spawner(Some(ide_sys_job::spawn_suspended));
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join(".sorite")).unwrap();
    fs::write(root.join(".sorite/run.toml"), SHARED).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!("[ai]\nenabled = {ai}\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n"),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.run_configuration("web").is_none() {
        assert!(Instant::now() < deadline, "configurations never loaded");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
    Fixture {
        _dir: dir,
        config,
        ide,
    }
}

fn route() -> RouteBinding {
    RouteBinding {
        provider: "local".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

fn request(classes: &[&str], budgets: Option<CharterBudgets>) -> CharterRequest {
    CharterRequest {
        roots: Vec::new(),
        configurations: vec!["api".into(), "web".into()],
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets,
        purpose: "find why the total is wrong".into(),
    }
}

fn draft(ide: &Ide, classes: &[&str], budgets: Option<CharterBudgets>) -> CharterDraft {
    let mut req = request(classes, budgets);
    req.roots = ide
        .roots()
        .iter()
        .map(|w| ide_contracts::wire::RootId(w.id().0))
        .collect();
    ide.agent_charter_draft(7, route(), &req).unwrap()
}

fn approve(ide: &mut Ide, classes: &[&str], budgets: Option<CharterBudgets>) -> AgentSessionId {
    let d = draft(ide, classes, budgets);
    ide.approve_agent_charter(d).unwrap()
}

fn state(ide: &Ide, id: AgentSessionId) -> AgentSessionState {
    ide.agent_session(id).unwrap().state
}

fn generation(ide: &Ide, id: AgentSessionId) -> u64 {
    ide.agent_session(id).unwrap().generation
}

fn admit(ide: &mut Ide, id: AgentSessionId, class: OperationClass) -> Result<(), AgentRefusal> {
    let g = generation(ide, id);
    ide.agent_admit_for_test(id, g, class, &route(), "op")
}

const OBSERVE: &[&str] = &["debug.observe", "debug.execution", "debug.breakpoints"];

#[test]
fn with_ai_off_no_charter_is_approved_and_the_subsystem_never_exists() {
    let mut f = fixture(false);
    let d = draft(&f.ide, OBSERVE, None);
    let err = f.ide.approve_agent_charter(d).unwrap_err();
    assert!(err.contains("AI is switched off"), "{err}");
    assert!(!f.ide.agent_sessions_created());
    assert!(f.ide.agent_sessions().is_empty());
    f.ide.poll(Instant::now());
    assert!(!f.ide.agent_sessions_created());
}

#[test]
fn a_draft_holds_only_what_exists_and_clamps_budgets() {
    let f = fixture(true);
    let mut req = request(&["debug.observe", "debug.anything"], None);
    req.roots = vec![
        ide_contracts::wire::RootId(f.ide.roots()[0].id().0),
        ide_contracts::wire::RootId(9_999),
    ];
    req.configurations.push("nope".into());
    req.configurations.push("api".into());
    req.budgets = Some(CharterBudgets {
        operations: u32::MAX,
        breakpoints: 0,
        ..CharterBudgets::default()
    });
    let d = f.ide.agent_charter_draft(1, route(), &req).unwrap();
    assert_eq!(d.roots.len(), 1);
    assert_eq!(
        d.configurations
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["api", "web"]
    );
    assert_eq!(
        d.classes.iter().copied().collect::<Vec<_>>(),
        [OperationClass::DebugObserve]
    );
    assert_eq!(
        d.unknown,
        [
            "folder 9999",
            "configuration nope",
            "operation class debug.anything"
        ]
    );
    assert_eq!(d.budgets.operations, CharterBudgets::MAX.operations);
    assert_eq!(d.budgets.breakpoints, 1);
    assert!(!d.record_values);

    // Requests past the limits are refused, not cut; unknown fields are
    // refused at decode.
    let mut big = request(&[], None);
    big.configurations = (0..17).map(|i| format!("c{i}")).collect();
    assert!(f.ide.agent_charter_draft(1, route(), &big).is_err());
    assert!(serde_json::from_str::<CharterRequest>(r#"{"grant_all": true}"#).is_err());
}

#[test]
fn an_approved_session_admits_only_chartered_classes_at_its_generation() {
    let mut f = fixture(true);
    f.ide.take_invalidations();
    let id = approve(&mut f.ide, &["debug.observe"], None);
    assert!(
        f.ide
            .take_invalidations()
            .contains(&Invalidation::AgentSessions)
    );
    let view = f.ide.agent_session(id).unwrap();
    assert_eq!(view.state, AgentSessionState::Active);
    assert_eq!(view.generation, 1);
    assert_eq!(view.charter.run(), 7);
    assert_ne!(view.charter.fingerprint(), 0);

    admit(&mut f.ide, id, OperationClass::DebugObserve).unwrap();
    assert_eq!(
        admit(&mut f.ide, id, OperationClass::DebugExecution),
        Err(AgentRefusal::NotChartered(OperationClass::DebugExecution))
    );
    assert_eq!(
        f.ide
            .agent_admit_for_test(id, 0, OperationClass::DebugObserve, &route(), "old"),
        Err(AgentRefusal::Stale {
            seen: 0,
            current: 1
        })
    );

    // Interrupt keeping reads: queries go on, nothing else does, and the
    // generation moved.
    f.ide.interrupt_agent_session(id, true).unwrap();
    assert_eq!(generation(&f.ide, id), 2);
    admit(&mut f.ide, id, OperationClass::DebugObserve).unwrap();
    f.ide.interrupt_agent_session(id, false).unwrap_err();
    f.ide.resume_agent_session(id).unwrap();
    f.ide.interrupt_agent_session(id, false).unwrap();
    assert!(matches!(
        admit(&mut f.ide, id, OperationClass::DebugObserve),
        Err(AgentRefusal::NotActive(_))
    ));

    // Every refusal and admission is in the audit, metadata only.
    let audit = f.ide.agent_session(id).unwrap().audit;
    assert!(audit.iter().all(|r| r.value_bytes.is_none()));
    assert!(audit.len() >= 6);
}

#[test]
fn losing_trust_revokes_the_session() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    f.ide.set_workspace_trust(false).unwrap();
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::Revoked(Revocation::PermissionEpoch))
    );
    // The person trusting again does not bring it back.
    f.ide.set_workspace_trust(true).unwrap();
    assert!(state(&f.ide, id).is_closed());
}

#[test]
fn closing_the_folder_revokes_the_session() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    let root = f.ide.roots()[0].id();
    f.ide.remove_root(root).unwrap();
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::Revoked(Revocation::RootClosed))
    );
}

#[test]
fn a_changed_configuration_withdraws_only_that_entry() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    let before = generation(&f.ide, id);
    let mut web = f.ide.run_configuration("web").unwrap().config.clone();
    web.program = Some("pnpm".into());
    f.ide
        .save_run_configuration(web, Scope::Shared, Some("web"))
        .unwrap();
    f.ide.poll(Instant::now());
    let view = f.ide.agent_session(id).unwrap();
    assert_eq!(view.state, AgentSessionState::Active);
    assert_eq!(
        view.charter
            .configurations()
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["api"]
    );
    assert_eq!(view.generation, before + 1);

    // A new configuration that only shares nothing with the charter
    // changes nothing.
    let mut extra = RunConfiguration::new("extra", "Extra", RunKind::Custom);
    extra.program = Some("make".into());
    f.ide
        .save_run_configuration(extra, Scope::Shared, None)
        .unwrap();
    f.ide.poll(Instant::now());
    assert_eq!(generation(&f.ide, id), before + 1);

    // A draft made before an edit is refused at approval.
    let stale = draft(&f.ide, OBSERVE, None);
    let mut api = f.ide.run_configuration("api").unwrap().config.clone();
    api.args.push("--release".into());
    f.ide
        .save_run_configuration(api, Scope::Shared, Some("api"))
        .unwrap();
    let err = f.ide.approve_agent_charter(stale).unwrap_err();
    assert!(err.contains("`api` changed"), "{err}");
}

#[test]
fn a_route_change_revokes_the_session() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    let other = RouteBinding {
        model: "bigger".into(),
        ..route()
    };
    let g = generation(&f.ide, id);
    assert!(
        f.ide
            .agent_admit_for_test(id, g, OperationClass::DebugObserve, &other, "op")
            .is_err()
    );
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::Revoked(Revocation::RouteChanged))
    );
}

#[test]
fn switching_ai_off_revokes_every_session() {
    let mut f = fixture(true);
    let a = approve(&mut f.ide, OBSERVE, None);
    let b = approve(&mut f.ide, OBSERVE, None);
    f.ide.set_ai_enabled(false);
    for id in [a, b] {
        assert_eq!(
            state(&f.ide, id),
            AgentSessionState::Closed(EndReason::Revoked(Revocation::AiDisabled))
        );
    }
    f.ide.resume_agent_session(a).unwrap_err();
    let d = draft(&f.ide, OBSERVE, None);
    f.ide.approve_agent_charter(d).unwrap_err();
}

#[test]
fn per_session_budgets_end_or_refuse() {
    let mut f = fixture(true);
    let budgets = CharterBudgets {
        operations: 3,
        state_changing: 1,
        breakpoints: 2,
        launches: 1,
        stops: 1,
        output_bytes: 100,
        output_bytes_per_call: 60,
        ..CharterBudgets::default()
    };
    let id = approve(&mut f.ide, OBSERVE, Some(budgets));

    // Counted acquisitions refuse that acquisition only.
    for what in [Acquire::Breakpoint, Acquire::Breakpoint] {
        f.ide.agent_acquire_for_test(id, what).unwrap();
    }
    assert_eq!(
        f.ide.agent_acquire_for_test(id, Acquire::Breakpoint),
        Err(AgentRefusal::Budget(BudgetKind::Breakpoints))
    );
    f.ide.agent_release_for_test(id, Acquire::Breakpoint);
    f.ide
        .agent_acquire_for_test(id, Acquire::Breakpoint)
        .unwrap();
    f.ide.agent_acquire_for_test(id, Acquire::Launch).unwrap();
    assert_eq!(
        f.ide.agent_acquire_for_test(id, Acquire::Launch),
        Err(AgentRefusal::Budget(BudgetKind::Launches))
    );
    f.ide.agent_acquire_for_test(id, Acquire::Stop).unwrap();
    assert_eq!(
        f.ide.agent_acquire_for_test(id, Acquire::Stop),
        Err(AgentRefusal::Budget(BudgetKind::Stops))
    );
    assert_eq!(
        f.ide.agent_acquire_for_test(id, Acquire::Output(61)),
        Err(AgentRefusal::Budget(BudgetKind::OutputPerCall))
    );
    f.ide
        .agent_acquire_for_test(id, Acquire::Output(60))
        .unwrap();
    assert_eq!(
        f.ide.agent_acquire_for_test(id, Acquire::Output(41)),
        Err(AgentRefusal::Budget(BudgetKind::Output))
    );
    assert_eq!(state(&f.ide, id), AgentSessionState::Active);

    // Running out of state-changing or total operations ends the session.
    admit(&mut f.ide, id, OperationClass::DebugExecution).unwrap();
    assert_eq!(
        admit(&mut f.ide, id, OperationClass::DebugExecution),
        Err(AgentRefusal::Budget(BudgetKind::StateChanging))
    );
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::BudgetExhausted(BudgetKind::StateChanging))
    );

    let id = approve(&mut f.ide, OBSERVE, Some(budgets));
    for _ in 0..3 {
        admit(&mut f.ide, id, OperationClass::DebugObserve).unwrap();
    }
    assert_eq!(
        admit(&mut f.ide, id, OperationClass::DebugObserve),
        Err(AgentRefusal::Budget(BudgetKind::Operations))
    );
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::BudgetExhausted(BudgetKind::Operations))
    );
}

#[test]
fn aggregate_limits_hold_across_sessions() {
    let mut f = fixture(true);
    let big = Some(CharterBudgets::MAX);
    let a = approve(&mut f.ide, OBSERVE, big);
    let b = approve(&mut f.ide, OBSERVE, big);

    // One agent debug session across every agent session.
    f.ide
        .agent_acquire_for_test(a, Acquire::DebugSession)
        .unwrap();
    assert_eq!(
        f.ide.agent_acquire_for_test(b, Acquire::DebugSession),
        Err(AgentRefusal::Aggregate(BudgetKind::DebugSessions))
    );
    f.ide.agent_release_for_test(a, Acquire::DebugSession);
    f.ide
        .agent_acquire_for_test(b, Acquire::DebugSession)
        .unwrap();

    // Eight supervised processes across sessions.
    for i in 0..8 {
        let id = if i % 2 == 0 { a } else { b };
        f.ide.agent_acquire_for_test(id, Acquire::Process).unwrap();
    }
    assert_eq!(
        f.ide.agent_acquire_for_test(a, Acquire::Process),
        Err(AgentRefusal::Aggregate(BudgetKind::Processes))
    );

    // Output: 16 MiB across sessions, each within its own 16 MiB.
    let chunk = 256 * 1024;
    let mut total = 0u64;
    while total + chunk <= 16 * 1024 * 1024 {
        let id = if (total / chunk).is_multiple_of(2) {
            a
        } else {
            b
        };
        f.ide
            .agent_acquire_for_test(id, Acquire::Output(chunk))
            .unwrap();
        total += chunk;
    }
    assert_eq!(
        f.ide.agent_acquire_for_test(a, Acquire::Output(1)),
        Err(AgentRefusal::Aggregate(BudgetKind::Output))
    );

    // At most four live sessions.
    for _ in 2..MAX_LIVE_AGENT_SESSIONS {
        approve(&mut f.ide, OBSERVE, None);
    }
    let d = draft(&f.ide, OBSERVE, None);
    f.ide.approve_agent_charter(d).unwrap_err();
    f.ide.end_agent_session(a);
    approve(&mut f.ide, OBSERVE, None);
}

#[test]
fn in_flight_work_is_bounded_and_keeps_an_ended_session_draining() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    let step = f
        .ide
        .agent_dispatched_for_test(id, OperationClass::DebugExecution, "next")
        .unwrap();
    assert_eq!(
        f.ide
            .agent_dispatched_for_test(id, OperationClass::DebugExecution, "next"),
        Err(AgentRefusal::Budget(BudgetKind::StateChangingInFlight))
    );
    for _ in 0..7 {
        f.ide
            .agent_dispatched_for_test(id, OperationClass::DebugObserve, "stack")
            .unwrap();
    }
    assert_eq!(
        f.ide
            .agent_dispatched_for_test(id, OperationClass::DebugObserve, "stack"),
        Err(AgentRefusal::Budget(BudgetKind::InFlight))
    );
    f.ide
        .agent_own_for_test(id, OwnedResource::Breakpoint(3))
        .unwrap();
    f.ide.end_agent_session(id);
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Draining(EndReason::EndedByPerson)
    );
    // Cleanup removed what it owned at once; the session drains until
    // what is in flight settles (AG-005 settles the rest at its deadline).
    let view = f.ide.agent_session(id).unwrap();
    assert_eq!(view.in_flight.len(), 8);
    assert!(view.ledger.is_empty());
    f.ide.agent_settled_for_test(id, step);
    assert_eq!(f.ide.agent_session(id).unwrap().in_flight.len(), 7);
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Draining(EndReason::EndedByPerson)
    );
}

#[test]
fn expiry_follows_the_monotonic_clock() {
    let mut f = fixture(true);
    let budgets = CharterBudgets {
        expiry_minutes: 1,
        ..CharterBudgets::default()
    };
    let id = approve(&mut f.ide, OBSERVE, Some(budgets));
    let remaining = f.ide.agent_session(id).unwrap().remaining;
    assert!(remaining <= Duration::from_secs(60) && remaining > Duration::from_secs(50));
    f.ide
        .agent_sessions_poll_at(Instant::now() + Duration::from_secs(30));
    assert_eq!(state(&f.ide, id), AgentSessionState::Active);
    f.ide
        .agent_sessions_poll_at(Instant::now() + Duration::from_secs(61));
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::Expired)
    );
}

#[test]
fn a_refusal_flood_ends_the_session() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, &["debug.observe"], None);
    for _ in 0..10 {
        let _ = admit(&mut f.ide, id, OperationClass::DebugExecution);
        assert_eq!(state(&f.ide, id), AgentSessionState::Active);
    }
    let _ = admit(&mut f.ide, id, OperationClass::DebugExecution);
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::RefusalFlood)
    );
}

#[test]
fn a_full_audit_pauses_the_session_where_the_person_sees_it() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    f.ide.set_agent_audit_limits_for_test(2_000, 1 << 20);
    f.ide.take_invalidations();
    let mut admitted = 0;
    let refusal = loop {
        match admit(&mut f.ide, id, OperationClass::DebugObserve) {
            Ok(()) => admitted += 1,
            Err(r) => break r,
        }
        assert!(admitted < 100, "the audit never filled");
    };
    assert_eq!(refusal, AgentRefusal::AuditFull);
    assert!(matches!(
        state(&f.ide, id),
        AgentSessionState::Paused { keep_reading: false, ref why } if why.contains("audit")
    ));
    assert!(
        f.ide
            .take_invalidations()
            .contains(&Invalidation::AgentSessions)
    );
}

#[test]
fn a_closed_session_is_sealed_into_private_storage() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    admit(&mut f.ide, id, OperationClass::DebugObserve).unwrap();
    f.ide.end_agent_session(id);
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::EndedByPerson)
    );
    let dir = f.config.join("agent-audit");
    let files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let text = fs::read_to_string(&files[0]).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["format"], 1);
    // Approval, the admitted call, the end, the sealed cleanup report and
    // the close.
    let records = json["records"].as_array().unwrap();
    assert_eq!(records.len(), 5, "{records:?}");
    assert!(records.iter().any(|r| r["operation"] == "cleanup report"));
    assert!(text.contains("find why the total is wrong"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&files[0]).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "audit readable by others: {mode:o}");
    }
    assert!(f.ide.agent_audit_problems().is_empty());

    // Shutdown ends live sessions and seals them too.
    let id = approve(&mut f.ide, OBSERVE, None);
    f.ide.shutdown();
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::Shutdown)
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn taking_over_ends_the_agents_part() {
    let mut f = fixture(true);
    let id = approve(&mut f.ide, OBSERVE, None);
    f.ide.take_over_agent_session(id).unwrap();
    assert_eq!(
        state(&f.ide, id),
        AgentSessionState::Closed(EndReason::TakenOver)
    );
    assert!(admit(&mut f.ide, id, OperationClass::DebugObserve).is_err());
}

#[test]
fn an_audit_that_cannot_be_saved_is_reported_to_the_person() {
    let mut f = fixture(true);
    // A file where the audit folder should be: the write fails.
    fs::write(f.config.join("agent-audit"), "not a folder").unwrap();
    let id = approve(&mut f.ide, OBSERVE, None);
    f.ide.end_agent_session(id);
    assert!(f.ide.agent_session(id).unwrap().state.is_closed());
    let problems = f.ide.agent_audit_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("could not be saved"), "{problems:?}");
}
