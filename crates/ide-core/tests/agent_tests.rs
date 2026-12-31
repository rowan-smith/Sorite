//! AG-013: an agent session runs the tests its charter names, with or
//! without coverage, reads results as observed evidence and cancels its
//! own runs. The selector names only discovered tests (no arguments), the
//! person's runs are never touched, and cleanup ends the session's runs.
//! Against the synthetic tests providers of Phase 3 026 (`tests_support`).

mod tests_support;

use tests_support::*;

use std::fs;
use std::time::{Duration, Instant};

use ide_contracts::wire::{AgentSessionId, CharterRequest, ContractError, EvidenceKind};
use ide_contracts::{AgentBinding, CallContext, Caller, CancelToken, Deadline};
use ide_core::agent_evidence::ClaimRequest;
use ide_core::agent_sessions::{OwnedResource, RouteBinding};
use ide_core::debug::Holder;
use ide_core::languages::testing::TestSelection;
use ide_core::test_explorer::{TestRunId, TestRunState};

const RUN: u64 = 7;

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

/// The shared fixture, trusted, with AI on.
fn agent_fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        ("app/shop/spec.proj", ""),
        ("app/shop/cart.spect", CART),
        ("app/shop/nested/more.spect", "test deep\n"),
        ("tools/spek.proj", ""),
        ("tools/lint.spekt", "test lints\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let ide = open_ide(dir.path(), &root, true);
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn approve(f: &mut Fixture, tests: &[&str]) -> CallContext {
    approve_for(f, tests, RUN)
}

/// A session approved for agent run `run`.
fn approve_for(f: &mut Fixture, tests: &[&str], run: u64) -> CallContext {
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: Vec::new(),
        tests: tests.iter().map(|t| (*t).to_owned()).collect(),
        classes: vec!["tests.run".into()],
        budgets: None,
        purpose: "verify the fix".into(),
    };
    let draft = f.ide.agent_charter_draft(run, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    CallContext::new(
        Caller::Agent {
            run,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: f.ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn session_of(cx: &CallContext) -> AgentSessionId {
    cx.agent_session().unwrap().session
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn running(f: &Fixture, run: u64) -> bool {
    f.ide
        .test_run(TestRunId(run))
        .is_some_and(|r| r.state == TestRunState::Running)
}

#[test]
fn chartered_tests_run_and_their_results_become_observed_evidence() {
    let mut f = agent_fixture();
    results(
        &f,
        &[
            "PASS cart.spect::adds",
            "FAIL cart.spect::wrong two and two",
        ],
    );
    // The suite `cart.spect` is chartered; the project and `more` are not.
    let cx = approve(&mut f, &["cart.spect", "no-such-test"]);
    let session = session_of(&cx);
    let charter = f.ide.agent_session(session).unwrap().charter;
    assert_eq!(charter.tests(), ["cart.spect"], "unknown entries dropped");

    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds"), id("wrong")], false)
        .unwrap();
    let held = f.ide.test_run(TestRunId(run)).unwrap();
    assert_eq!(held.holder, Holder::AgentSession(session.0));
    assert!(
        f.ide
            .agent_session(session)
            .unwrap()
            .ledger
            .contains(&OwnedResource::TestRun(run))
    );
    finish(&mut f.ide, TestRunId(run));
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!(report.state, "finished");
    assert_eq!((report.passed, report.failed), (1, 1), "{report:?}");
    assert_eq!(report.failing, [id("wrong")]);
    assert_eq!(report.failing_total, 1);
    let evidence = report.evidence.expect("recorded once finished");
    let (records, _) = f.ide.agent_evidence(session);
    let record = records.iter().find(|r| r.id == evidence).unwrap();
    match &record.kind {
        EvidenceKind::Observed(o) => {
            assert_eq!(o.subsystem, "tests");
            assert_eq!(o.resource, format!("test run {run}"));
            assert!(o.summary.contains("1 passed, 1 failed"), "{}", o.summary);
        }
        other => panic!("{other:?}"),
    }
    // Read again: the same record, not a second one.
    let again = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!(again.evidence, Some(evidence));
    assert_eq!(f.ide.agent_evidence(session).0.len(), records.len());
    // Reading results is a query: polling them never uses the
    // state-changing budget (only the run did), so a waiting agent is not
    // ended by its own polling.
    let changing = f
        .ide
        .agent_session(session)
        .unwrap()
        .counters
        .state_changing;
    assert_eq!(changing, 1, "only the run changed state");
    let budget = charter.budgets().state_changing;
    for _ in 0..=budget {
        f.ide.agent_test_results(&cx, run).unwrap();
    }
    assert_eq!(
        f.ide
            .agent_session(session)
            .unwrap()
            .counters
            .state_changing,
        changing
    );

    // Outside the charter: a test of another suite, the whole project.
    let why = reason(
        f.ide
            .agent_tests_run(&cx, SHOP, &["nested/more.spect::deep".into()], false),
    );
    assert!(why.contains("not in the charter"), "{why}");
    let why = reason(f.ide.agent_tests_run(&cx, SHOP, &[], false));
    assert!(why.contains("does not name all tests"), "{why}");
}

#[test]
fn the_selector_cannot_add_arguments() {
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    let cx = approve(&mut f, &[SHOP]);
    // Only ids discovery found: anything shaped like an option, a filter
    // or a second id in one string is refused before anything runs.
    for bad in [
        "--collect-only",
        "-k adds",
        "cart.spect::adds --pdb",
        "cart.spect::adds cart.spect::wrong",
        "cart.spect::adds\n--x",
        "../outside",
    ] {
        let why = reason(f.ide.agent_tests_run(&cx, SHOP, &[bad.to_owned()], false));
        assert!(why.contains("not a test discovered"), "{bad}: {why}");
    }
    assert!(f.ide.test_runs().is_empty(), "nothing started");
    let too_many: Vec<String> = (0..65).map(|_| id("adds")).collect();
    let why = reason(f.ide.agent_tests_run(&cx, SHOP, &too_many, false));
    assert!(why.contains("at most 64"), "{why}");
    // A project the charter does not name, and one that does not exist.
    let why = reason(f.ide.agent_tests_run(&cx, "test.spek/p#tools", &[], false));
    assert!(why.contains("does not name all tests"), "{why}");
    let why = reason(f.ide.agent_tests_run(&cx, "nowhere", &[], false));
    assert!(why.contains("no project"), "{why}");
    // The tool's schema and input type take nothing but these fields.
    let entry = f.ide.capability_registry().get("sorite.tests_run").unwrap();
    let schema = &entry.descriptor.input_schema;
    assert_eq!(schema["additionalProperties"], false);
    let fields: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["coverage", "project", "tests"]);
}

#[test]
fn the_persons_runs_are_never_touched() {
    let mut f = agent_fixture();
    results(&f, &["SLEEP 5000", "PASS cart.spect::adds"]);
    let person = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    let cx = approve(&mut f, &[SHOP]);
    // Not the session's: no results, no cancel.
    let why = reason(f.ide.agent_test_results(&cx, person.0));
    assert!(why.contains("does not own"), "{why}");
    let why = reason(f.ide.agent_tests_cancel(&cx, person.0));
    assert!(why.contains("does not own"), "{why}");
    assert!(running(&f, person.0));
    assert_eq!(
        f.ide.test_run(person).unwrap().holder,
        Holder::Person,
        "the person's run stays theirs"
    );
    // The session's own run, cancelled, leaves the person's running.
    let own = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    f.ide.agent_tests_cancel(&cx, own).unwrap();
    let done = finish(&mut f.ide, TestRunId(own));
    assert_eq!(done.state, TestRunState::Cancelled);
    assert!(running(&f, person.0));
    // One agent test run at a time; the person's runs do not count.
    let a = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    let why = reason(f.ide.agent_tests_run(&cx, SHOP, &[id("adds")], false));
    assert!(why.contains("already running"), "{why}");
    f.ide.agent_tests_cancel(&cx, a).unwrap();
    finish(&mut f.ide, TestRunId(a));
    // The session ends: cleanup leaves the person's run alone.
    f.ide.end_agent_session(session_of(&cx));
    f.ide
        .agent_cleanup_at(Instant::now() + Duration::from_secs(600));
    f.ide.poll(Instant::now());
    assert!(running(&f, person.0));
    f.ide.cancel_test_run(person);
    finish(&mut f.ide, person);
}

/// P4H-010: with two agents at work, one tests at a time, and what each
/// agent's programs used is counted for that agent alone, over the whole
/// tree, also once they ended.
#[test]
fn two_agents_test_in_turn_and_each_is_counted_for_itself() {
    let mut f = agent_fixture();
    results(&f, &["SLEEP 5000", "PASS cart.spect::adds"]);
    f.ide
        .set_setting(
            "ai.agent.limits.processes",
            &ide_core::settings_catalogue::SettingScope::Application,
            7.into(),
        )
        .unwrap();
    let first = approve_for(&mut f, &[SHOP], RUN);
    let second = approve_for(&mut f, &[SHOP], RUN + 1);
    let (a, b) = (session_of(&first), session_of(&second));
    let run = f
        .ide
        .agent_tests_run(&first, SHOP, &[id("adds")], false)
        .unwrap();
    let why = reason(f.ide.agent_tests_run(&second, SHOP, &[id("adds")], false));
    assert!(why.contains("already running"), "{why}");
    wait(&mut f.ide, "a sample of the first agent", |ide| {
        ide.agent_program_use(a)
            .is_some_and(|u| u.trees == 1 && u.now.memory_bytes.is_some())
    });
    // Held to what the person set, not to the built-in limits.
    let share = f.ide.agent_program_use(a).unwrap().budget;
    assert_eq!(share.limits.processes, Some(7));
    assert_eq!(f.ide.agent_program_use(b), None);
    f.ide.agent_tests_cancel(&first, run).unwrap();
    finish(&mut f.ide, TestRunId(run));

    let run = f
        .ide
        .agent_tests_run(&second, SHOP, &[id("adds")], false)
        .unwrap();
    wait(&mut f.ide, "a sample of the second agent", |ide| {
        ide.agent_program_use(b).is_some_and(|u| u.trees == 1)
    });
    let ended = f.ide.agent_program_use(a).expect("remembered");
    assert_eq!(ended.trees, 0);
    assert!(ended.peak_memory_bytes.is_some_and(|m| m > 0), "{ended:?}");
    f.ide.agent_tests_cancel(&second, run).unwrap();
    finish(&mut f.ide, TestRunId(run));
}

#[test]
fn cleanup_ends_the_sessions_own_runs() {
    let mut f = agent_fixture();
    results(&f, &["SLEEP 10000", "PASS cart.spect::adds"]);
    let cx = approve(&mut f, &[SHOP]);
    let session = session_of(&cx);
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    assert!(running(&f, run));
    f.ide.end_agent_session(session);
    f.ide.agent_cleanup_at(Instant::now());
    let started = Instant::now();
    let done = finish(&mut f.ide, TestRunId(run));
    assert_eq!(done.state, TestRunState::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "stopped, not run to its end"
    );
    assert_eq!(done.holder, Holder::Person, "no agent holds it any more");
    wait(&mut f.ide, "the cleanup report", |ide| {
        ide.agent_session(session)
            .is_some_and(|s| s.state.is_closed())
    });
    let report = f.ide.agent_session(session).unwrap().cleanup_report;
    assert!(
        report
            .iter()
            .any(|l| l == &format!("test run {run}: stopped")),
        "{report:?}"
    );
}

#[test]
fn coverage_runs_and_verifies_an_applied_proposal() {
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    f.write(
        "app/shop/.coverage.src",
        &format!(
            "SF:{}\nDA:1,3\nDA:2,0\nend_of_record\n",
            f.root.join("app/shop/cart.spect").display()
        ),
    );
    let cx = approve(&mut f, &[SHOP]);
    let session = session_of(&cx);
    // A diagnosis, proposed as a fix the person applies.
    let diagnosis = f
        .ide
        .agent_diagnose(
            &cx,
            vec![ClaimRequest {
                claim: "adds needs a folder".into(),
                cites: Vec::new(),
            }],
        )
        .unwrap();
    let root = ide_contracts::wire::RootId(f.ide.roots()[0].id().0);
    let proposal = ide_contracts::wire::Proposal {
        title: "Add a folder".into(),
        source: ide_contracts::wire::CallerRecord::User,
        explanation: "a fix".into(),
        evidence: Vec::new(),
        changes: vec![ide_contracts::wire::Change::CreateFolder {
            path: ide_contracts::wire::WorkspacePath {
                root,
                path: ide_contracts::wire::RelPath::parse("fix").unwrap(),
            },
        }],
    };
    let pid = f
        .ide
        .agent_propose(&cx, proposal, diagnosis.id, Instant::now())
        .unwrap();
    // Before the person applies it, a run verifies nothing.
    let before = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    finish(&mut f.ide, TestRunId(before));
    assert!(
        f.ide
            .agent_test_results(&cx, before)
            .unwrap()
            .verifies
            .is_empty()
    );
    let (files, ops) = f.ide.review_proposal(pid).unwrap();
    f.ide
        .approve_proposal(
            &ide_core::access::user(),
            pid,
            &|_, _| true,
            &files,
            &ops,
            Instant::now(),
        )
        .unwrap();

    // The folder is made in the background. Regression (CI run 52987672888):
    // tests started before it was there, passed, and verified nothing.
    let early = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], true)
        .unwrap_err();
    assert!(
        early.to_string().contains("still being put in place"),
        "{early}"
    );
    wait(&mut f.ide, "the proposal's folder", |ide| {
        ide.resource_transactions().iter().all(|r| !r.running)
    });
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], true)
        .unwrap();
    assert_eq!(
        f.ide.test_run(TestRunId(run)).unwrap().holder,
        Holder::AgentSession(session.0)
    );
    // Wait on the session's own state (no agent calls), then read the
    // results once: waiting never spends the operations budget.
    let used = f.ide.agent_session(session).unwrap().counters.operations;
    settle_agent_tests(&mut f.ide, session, run);
    assert_eq!(
        f.ide.agent_session(session).unwrap().counters.operations,
        used,
        "waiting spent no operations"
    );
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert!(report.evidence.is_some(), "{report:?}");
    assert_eq!(report.passed, 1);
    assert_eq!(report.verifies, [pid.0], "{report:?}");
    let coverage = report.coverage.expect("coverage totals");
    assert_eq!(coverage.state, "ready");
    assert_eq!(coverage.lines, (1, 2));
    let (records, _) = f.ide.agent_evidence(session);
    let record = records
        .iter()
        .find(|r| Some(r.id) == report.evidence)
        .unwrap();
    let EvidenceKind::Observed(o) = &record.kind else {
        panic!("{record:?}");
    };
    assert!(
        o.summary
            .contains(&format!("verifies applied proposal {}", pid.0)),
        "{}",
        o.summary
    );

    // Tests that start programs built earlier say nothing about it.
    f.write("app/shop/.built-before", "");
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    settle_agent_tests(&mut f.ide, session, run);
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!((report.passed, report.verifies.len()), (1, 0));
    assert!(
        report
            .note
            .as_deref()
            .is_some_and(|n| n.contains("built earlier")),
        "{report:?}"
    );
}

/// Propose `text` in place of the first `lines` lines of `rel` and apply
/// it as the person; the file is not saved.
fn apply_fix(f: &mut Fixture, cx: &CallContext, rel: &str, lines: u32, text: &str) -> u64 {
    use ide_contracts::wire;
    let diagnosis = f
        .ide
        .agent_diagnose(
            cx,
            vec![ClaimRequest {
                claim: "a fix is needed".into(),
                cites: Vec::new(),
            }],
        )
        .unwrap();
    let at = |line| wire::Position { line, character: 0 };
    let proposal = wire::Proposal {
        title: "A fix".into(),
        source: wire::CallerRecord::User,
        explanation: "a fix".into(),
        evidence: Vec::new(),
        changes: vec![wire::Change::Text {
            target: wire::TextTarget::File {
                path: wire::WorkspacePath {
                    root: wire::RootId(f.ide.roots()[0].id().0),
                    path: wire::RelPath::parse(rel).unwrap(),
                },
            },
            expect: wire::Expect::File {
                version: ide_core::proposals::file_version(&f.root.join(rel)).unwrap(),
            },
            edits: vec![wire::TextEdit {
                start: at(0),
                end: at(lines),
                text: text.into(),
            }],
        }],
    };
    let id = f
        .ide
        .agent_propose(cx, proposal, diagnosis.id, Instant::now())
        .unwrap();
    let (files, ops) = f.ide.review_proposal(id).unwrap();
    f.ide
        .approve_proposal(
            &ide_core::access::user(),
            id,
            &|_, _| true,
            &files,
            &ops,
            Instant::now(),
        )
        .unwrap();
    id.0
}

fn save_all(f: &mut Fixture) {
    let docs: Vec<_> = f.ide.documents().map(|d| d.id).collect();
    for doc in docs {
        f.ide.save(doc).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while f.ide.documents().any(|d| d.is_dirty()) {
        assert!(Instant::now() < deadline);
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
}

/// "It did not help, take it back": the tests no longer ran the first fix.
#[test]
fn a_fix_that_a_later_proposal_takes_back_is_not_verified() {
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    let cx = approve(&mut f, &[SHOP]);
    let session = session_of(&cx);
    let rel = "app/shop/cart.spect";
    let before = fs::read_to_string(f.root.join(rel)).unwrap();
    let first = apply_fix(&mut f, &cx, rel, 0, "FIXED\n");
    save_all(&mut f);
    let second = apply_fix(&mut f, &cx, rel, 1, "");
    save_all(&mut f);
    assert_eq!(fs::read_to_string(f.root.join(rel)).unwrap(), before);
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    settle_agent_tests(&mut f.ide, session, run);
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!(report.verifies, [second], "{report:?}");
    let note = report.note.unwrap();
    assert!(note.contains(&format!("proposal {first} ")), "{note}");
}

/// An applied change that was not saved, or that was undone, is not in what
/// the tests ran.
#[test]
fn a_run_verifies_only_proposals_whose_change_is_on_disk() {
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    let cx = approve(&mut f, &[SHOP]);
    let session = session_of(&cx);
    let rel = "app/shop/cart.spect";
    let path = f.root.join(rel);
    let before = fs::read_to_string(&path).unwrap();
    let id_of_it = apply_fix(&mut f, &cx, rel, 0, "FIXED\n");
    let report = |f: &mut Fixture| {
        let run = f
            .ide
            .agent_tests_run(&cx, SHOP, &[id("adds")], false)
            .unwrap();
        settle_agent_tests(&mut f.ide, session, run);
        f.ide.agent_test_results(&cx, run).unwrap()
    };
    // Applied to the open file, and not saved.
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    let unsaved = report(&mut f);
    assert_eq!((unsaved.passed, unsaved.verifies.len()), (1, 0));
    assert!(
        unsaved
            .note
            .as_deref()
            .is_some_and(|n| n.contains("not saved")),
        "{unsaved:?}"
    );
    // Saved: it is what the tests ran.
    save_all(&mut f);
    assert_eq!(report(&mut f).verifies, [id_of_it]);
    // Undone on disk.
    fs::write(&path, &before).unwrap();
    assert!(report(&mut f).verifies.is_empty());
}

#[test]
fn a_changed_build_definition_needs_the_persons_approval_before_tests_run() {
    use ide_core::agent_builds::{BuildApprovalState, BuildSubject};
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    let cx = approve(&mut f, &[SHOP]);
    let session = session_of(&cx);
    let tests = [id("adds")];
    let run = f.ide.agent_tests_run(&cx, SHOP, &tests, false).unwrap();
    settle_agent_tests(&mut f.ide, session, run);
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!((report.passed, report.approval), (1, None), "{report:?}");

    // What decides which code the build runs is another now.
    f.write("app/shop/spec.proj", "changed");
    let run = f.ide.agent_tests_run(&cx, SHOP, &tests, false).unwrap();
    settle_agent_tests(&mut f.ide, session, run);
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!(report.passed, 0, "nothing ran: {report:?}");
    let asked = report.approval.expect("the person is asked");
    let view = f.ide.agent_session(session).unwrap();
    let approval = view.build_approvals.iter().find(|a| a.id == asked).unwrap();
    assert_eq!(approval.state, BuildApprovalState::Waiting);
    assert_eq!(
        approval.subject,
        BuildSubject::Tests {
            project: SHOP.into()
        }
    );
    assert!(
        approval.changed.iter().any(|c| c.contains("spec.proj")),
        "{approval:?}"
    );
    // The person's own runs are not held to it.
    let own = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    finish(&mut f.ide, own);
    assert_eq!(f.ide.test_run(own).unwrap().passed, 1);

    assert!(f.ide.approve_agent_build(session, asked, 1, 1));
    let run = f.ide.agent_tests_run(&cx, SHOP, &tests, false).unwrap();
    settle_agent_tests(&mut f.ide, session, run);
    let report = f.ide.agent_test_results(&cx, run).unwrap();
    assert_eq!((report.passed, report.approval), (1, None), "{report:?}");
}

/// The moments an agent's build is held to apply to its test runs too
/// (P4H-019): changed while the start is prepared, nothing runs; changed
/// right before the process exists, what runs is stopped and verifies
/// nothing.
#[test]
fn tests_whose_build_definition_changes_at_the_start_verify_nothing() {
    use ide_core::tasks::{StartStep, at_agent_start_for_test};
    for step in [StartStep::Compared, StartStep::Creating] {
        let mut f = agent_fixture();
        results(&f, &["PASS cart.spect::adds"]);
        let cx = approve(&mut f, &[SHOP]);
        let session = session_of(&cx);
        apply_fix(&mut f, &cx, "app/shop/cart.spect", 0, "FIXED\n");
        save_all(&mut f);
        let definition = f.root.join("app/shop/spec.proj");
        at_agent_start_for_test(&f.root, step, move || {
            fs::write(definition, "changed").unwrap();
        });
        let run = f
            .ide
            .agent_tests_run(&cx, SHOP, &[id("adds")], false)
            .unwrap();
        settle_agent_tests(&mut f.ide, session, run);
        let report = f.ide.agent_test_results(&cx, run).unwrap();
        assert!(report.verifies.is_empty(), "{step:?}: {report:?}");
        assert!(
            report
                .note
                .as_ref()
                .is_some_and(|n| n.contains("spec.proj")),
            "{step:?}: {report:?}"
        );
        // Also when the tests were quicker than the look that stops them.
        assert_eq!(report.state, "changed", "{step:?}: {report:?}");
        if step == StartStep::Compared {
            assert_eq!(report.passed, 0, "nothing ran: {report:?}");
        }
    }
}

#[test]
fn tests_can_be_approved_while_the_projects_are_found_again() {
    // Regression (CI run 51910540461): the run before wrote a lock file, so
    // discovery ran again while the person approved. What was approved
    // could not be read then, and every test run of that session failed
    // with "the project is no longer available".
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    std::fs::write(f.root.join("Cargo.lock"), "# written by a build\n").unwrap();
    wait(&mut f.ide, "the manifest change", |ide| {
        !matches!(ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    let cx = approve(&mut f, &[SHOP]);
    let run = f.ide.agent_tests_run(&cx, SHOP, &[], false).unwrap();
    let ended = finish(&mut f.ide, TestRunId(run));
    assert_eq!(ended.state, TestRunState::Finished, "{ended:?}");
    assert_eq!(ended.passed, 1);
}

#[test]
fn test_runs_need_the_class_and_a_session() {
    let mut f = agent_fixture();
    // A charter without tests.run.
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: Vec::new(),
        tests: vec![SHOP.into()],
        classes: vec!["debug.launch".into()],
        budgets: None,
        purpose: "p".into(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    let cx = CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: f.ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1");
    let why = reason(f.ide.agent_tests_run(&cx, SHOP, &[], false));
    assert!(why.contains("tests.run"), "{why}");
    // No session at all.
    let bare = CallContext::new(
        Caller::Agent {
            run: 99,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    );
    let why = reason(f.ide.agent_tests_run(&bare, SHOP, &[], false));
    assert!(why.contains("only in an agent session"), "{why}");
    assert!(f.ide.test_runs().is_empty());
}

/// AW-011: references to Sorite results in an answer resolve only to what
/// exists and, for evidence, only within the conversation's own sessions;
/// each carries its provenance, and a hypothesis whose citations resolve
/// to nothing is uncited. Hostile and ambiguous references stay text.
#[test]
fn answer_references_resolve_only_existing_results_of_the_conversation() {
    use ide_core::ai_references::{MAX_REFERENCES, Provenance, ReferenceTarget};
    let mut f = agent_fixture();
    results(&f, &["PASS cart.spect::adds"]);
    let cx = approve(&mut f, &["cart.spect"]);
    let session = session_of(&cx);
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], false)
        .unwrap();
    finish(&mut f.ide, TestRunId(run));
    let observed = f
        .ide
        .agent_test_results(&cx, run)
        .unwrap()
        .evidence
        .unwrap();
    let report = f
        .ide
        .agent_diagnose(
            &cx,
            vec![
                ClaimRequest {
                    claim: "adds passes".into(),
                    cites: vec![observed],
                },
                ClaimRequest {
                    claim: "the cart is fine".into(),
                    cites: vec![ide_contracts::wire::EvidenceId(999)],
                },
            ],
        )
        .unwrap();
    let (cited, uncited) = (report.claims[0].hypothesis.0, report.claims[1].hypothesis.0);
    let answer = format!(
        "Ran `test-run:{run}` (`evidence:{}`); `evidence:{cited}` and `evidence:{uncited}`. \
         Not: `evidence:999`, `test-run:99999`, `test-run:-1`, `test-run:{run}9999999999999`, \
         `profile:1`, `change:../x`, `change:/etc/passwd`, `view:nope`, `evidence:`, \
         `Evidence:{cited}`, `test-run::{run}`. See `view:inspections`.\n```\n`test-run:{run}`\n```",
        observed.0
    );
    let refs = f.ide.ai_answer_references(&answer, &[session]);
    let shown: Vec<(&str, Provenance, bool)> = refs
        .iter()
        .map(|r| (r.text.as_str(), r.provenance, r.uncited))
        .collect();
    let run_text = format!("test-run:{run}");
    let observed_text = format!("evidence:{}", observed.0);
    let cited_text = format!("evidence:{cited}");
    let uncited_text = format!("evidence:{uncited}");
    assert_eq!(
        shown,
        [
            (run_text.as_str(), Provenance::Observed, false),
            (observed_text.as_str(), Provenance::Observed, false),
            (cited_text.as_str(), Provenance::Hypothesis, false),
            (uncited_text.as_str(), Provenance::Hypothesis, true),
            ("view:inspections", Provenance::Derived, false),
        ]
    );
    assert_eq!(refs[0].target, ReferenceTarget::TestRun(run));
    assert_eq!(
        refs[1].target,
        ReferenceTarget::Evidence {
            session,
            id: observed.0
        }
    );
    // Evidence belongs to the conversation's sessions only.
    let none = f.ide.ai_answer_references(&answer, &[]);
    assert!(
        none.iter()
            .all(|r| !matches!(r.target, ReferenceTarget::Evidence { .. }))
    );
    assert_eq!(none.len(), 2);
    // Bounded.
    let many: String = (0..11)
        .map(|i| {
            format!(
                "`test-run:{0}{run}` `evidence:{0}{1}` ",
                "0".repeat(i),
                observed.0
            )
        })
        .collect();
    assert_eq!(
        f.ide.ai_answer_references(&many, &[session]).len(),
        MAX_REFERENCES
    );
    // The same number in two of the conversation's sessions is a choice
    // Sorite does not make: plain text.
    f.ide.end_agent_session(session);
    let request = CharterRequest {
        roots: vec![ide_contracts::wire::RootId(f.ide.roots()[0].id().0)],
        configurations: Vec::new(),
        tests: vec!["cart.spect".into()],
        classes: vec!["tests.run".into()],
        budgets: None,
        purpose: "again".into(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let other = f.ide.approve_agent_charter(draft).unwrap();
    let cx2 = CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session: other,
        generation: f.ide.agent_session(other).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1");
    let mine = f
        .ide
        .agent_diagnose(
            &cx2,
            vec![ClaimRequest {
                claim: "again".into(),
                cites: Vec::new(),
            }],
        )
        .unwrap()
        .claims[0]
        .hypothesis
        .0;
    let both = format!("`evidence:{mine}`");
    let in_first = f
        .ide
        .agent_evidence(session)
        .0
        .iter()
        .any(|r| r.id.0 == mine);
    let refs = f.ide.ai_answer_references(&both, &[session, other]);
    if in_first {
        assert!(refs.is_empty(), "ambiguous: {refs:?}");
    } else {
        assert_eq!(refs.len(), 1);
    }
    let refs = f.ide.ai_answer_references(&both, &[other]);
    assert_eq!(
        refs[0].target,
        ReferenceTarget::Evidence {
            session: other,
            id: mine
        }
    );
    assert!(refs[0].uncited, "a claim citing nothing is uncited");
}

/// `sorite.tests_results` with `wait` answers once the run and its
/// coverage step have settled, as one admitted operation however long
/// the run takes; a cancelled call is dropped.
#[test]
fn waiting_for_results_is_one_operation_answered_when_the_run_settles() {
    use ide_ai::tools::{ToolHost, ToolStart, check_call};
    use ide_core::ai_tools::{AgentTools, ToolSession};
    let mut f = agent_fixture();
    results(&f, &["SLEEP 2000", "PASS cart.spect::adds"]);
    f.write(
        "app/shop/.coverage.src",
        &format!(
            "SF:{}\nDA:1,3\nDA:2,0\nend_of_record\n",
            f.root.join("app/shop/cart.spect").display()
        ),
    );
    let mut tools = AgentTools::new("p/m");
    let cx = approve_for(&mut f, &[SHOP], tools.run());
    let session = session_of(&cx);
    tools.bind_agent_session(cx.agent_session());
    tools.set_endpoint(&route().endpoint);
    let registry = f.ide.tool_registry();
    let def = registry
        .tools()
        .iter()
        .find(|d| d.id == "sorite.tests_results")
        .unwrap()
        .clone();
    let run = f
        .ide
        .agent_tests_run(&cx, SHOP, &[id("adds")], true)
        .unwrap();
    let start = |ide: &mut ide_core::Ide, tools: &mut AgentTools, call: u64| {
        let input = check_call(&def, &serde_json::json!({"run": run, "wait": true})).unwrap();
        let mut s = ToolSession { ide, tools };
        s.start_tool(call, &input, &def.limits, None).unwrap()
    };

    // A cancelled wait is dropped and never answered.
    assert!(matches!(
        start(&mut f.ide, &mut tools, 1),
        ToolStart::Pending
    ));
    ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    }
    .cancel_tool(1);

    let used = f.ide.agent_session(session).unwrap().counters.operations;
    assert!(matches!(
        start(&mut f.ide, &mut tools, 2),
        ToolStart::Pending
    ));
    // Polling a pending call reads state only (no agent call).
    let mut answer = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while answer.is_none() {
        assert!(
            Instant::now() < deadline,
            "the waiting call was never answered"
        );
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
        let mut s = ToolSession {
            ide: &mut f.ide,
            tools: &mut tools,
        };
        assert!(
            s.poll_tool(1).is_none(),
            "a cancelled call stays unanswered"
        );
        answer = s.poll_tool(2);
    }
    assert!(f.ide.agent_test_settled(session, run));
    assert_eq!(
        f.ide.agent_session(session).unwrap().counters.operations,
        used + 1,
        "the whole wait was one operation"
    );
    let report: serde_json::Value =
        serde_json::from_str(&answer.unwrap().unwrap().content).unwrap();
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(report["coverage"]["state"], "ready", "{report}");
    assert!(report["evidence"].is_u64(), "{report}");
}
