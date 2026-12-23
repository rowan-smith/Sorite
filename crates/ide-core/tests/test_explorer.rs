//! Phase 3 026: the test explorer against synthetic tests providers (two
//! registrants, so nothing depends on one language). Static discovery,
//! gutter marks and filters; trust refusal; how results land (the worst of
//! several, filtered-out skips ignored, no result means unknown, unexpected
//! ids added); bounded history; cancel; stale marking and rescans of
//! edited files; listings; results kept across a new discovery; and the
//! `test.*` commands.

mod tests_support;

use tests_support::*;

use std::path::Path;

use ide_core::ProjectsState;
use ide_core::languages::testing::{TestKind, TestRef, TestSelection};
use ide_core::test_explorer::{
    CONTINUOUS_QUIET, ContinuousState, MAX_TEST_HISTORY, TestFilter, TestRunState, TestStatus,
};
use ide_core::text::{EditCommand, Selection};
use std::time::{Duration, Instant};

#[test]
fn static_discovery_marks_and_filters_need_no_trust_and_runs_do() {
    let mut f = fixture(false);
    let projects = f.ide.test_projects();
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, [SHOP, "test.spek/p#tools"], "both registrants");
    assert_eq!(projects[0].tests, 8, "{projects:?}");
    assert!(projects.iter().all(|p| !p.listed));

    // The tree: file suites, tests below them, nested folders included.
    let nested = f
        .ide
        .test_node(SHOP, "nested/more.spect::deep")
        .expect("a test in a nested folder");
    // Six levels down, deeper than project discovery lists.
    assert!(
        f.ide
            .test_node(SHOP, "nested/a/b/c/d/far.spect::far")
            .is_some()
    );
    assert_eq!(nested.item.parent.as_deref(), Some("nested/more.spect"));
    assert_eq!(nested.status, TestStatus::Unknown);

    // Gutter marks: zero-based lines of the declarations.
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    let marks = f.ide.test_marks(doc);
    let lines: Vec<(u32, &str)> = marks
        .iter()
        .filter(|m| m.kind == TestKind::Test)
        .map(|m| (m.line, m.id.as_str()))
        .collect();
    assert_eq!(lines[0], (0, "cart.spect::adds"));
    assert_eq!(lines[2], (3, "cart.spect::cases"));

    // Filters search labels and ids across projects.
    let found = f.ide.find_tests(&TestFilter {
        text: "LINT".into(),
        status: None,
    });
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1.item.id, "lint.spekt::lints");

    // Listing and running execute workspace code: refused here, and so
    // are the commands.
    let refused = f.ide.run_tests(SHOP, TestSelection::All).unwrap_err();
    assert!(refused.contains("trust"), "{refused}");
    assert!(f.ide.list_tests(SHOP).unwrap_err().contains("trust"));
    assert!(f.ide.execute_command("test.runAll", None).is_err());
    assert!(f.ide.test_runs().is_empty());
}

#[test]
fn results_take_the_worst_ignore_filtered_skips_and_never_guess() {
    let mut f = fixture(true);
    results(
        &f,
        &[
            "PASS cart.spect::adds",
            "FAIL cart.spect::wrong two and two",
            // Two parametrised cases: the failure stands.
            "PASS cart.spect::cases",
            "FAIL cart.spect::cases case 2",
            "PASS cart.spect::cases",
            "SKIP cart.spect::later",
            "ERR cart.spect::broken setup failed",
            "PASS cart.spect::generated",
        ],
    );
    let all = run_all(&mut f);
    assert_eq!(all.state, TestRunState::Finished);
    assert_eq!(
        (
            all.passed,
            all.failed,
            all.errored,
            all.skipped,
            all.without_result,
            all.unexpected
        ),
        // Counted per test: `cases` once, as failed. Without a result:
        // `quiet`, `deep` and `far`.
        (2, 2, 1, 1, 3, 1),
        "{all:?}"
    );
    assert_eq!(status(&f.ide, "adds"), TestStatus::Passed);
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_eq!(wrong.message.as_deref(), Some("two and two"));
    let cases = f.ide.test_node(SHOP, &id("cases")).unwrap();
    assert_eq!(cases.status, TestStatus::Failed);
    assert_eq!(cases.message.as_deref(), Some("case 2"));
    // History holds earlier runs' statuses: three results in one first
    // run leave none.
    assert!(cases.history.is_empty(), "{cases:?}");
    assert_eq!(status(&f.ide, "later"), TestStatus::Skipped);
    assert_eq!(status(&f.ide, "broken"), TestStatus::Errored);
    // A test the tool said nothing about is unknown, though it exited 0.
    let quiet = f.ide.test_node(SHOP, &id("quiet")).unwrap();
    assert_eq!(quiet.status, TestStatus::Unknown);
    assert!(
        quiet.message.as_deref().unwrap().contains("no result"),
        "{quiet:?}"
    );
    // A result for an id discovery did not know is kept.
    assert_eq!(status(&f.ide, "generated"), TestStatus::Passed);

    // One test: the runner reports the others as skipped; they keep
    // their own results and history.
    let before = f.ide.test_node(SHOP, &id("wrong")).unwrap().history.len();
    let run = f
        .ide
        .run_tests(SHOP, TestSelection::Items(vec![TestRef::test(id("adds"))]))
        .unwrap();
    let one = finish(&mut f.ide, run);
    assert_eq!((one.passed, one.skipped), (1, 0), "{one:?}");
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
    assert_eq!(
        f.ide.test_node(SHOP, &id("wrong")).unwrap().history.len(),
        before
    );

    // Rerun failures: the failed and the errored ones, nothing else.
    let run = f.ide.rerun_failed_tests(SHOP).unwrap();
    let rerun = finish(&mut f.ide, run);
    assert_eq!((rerun.failed, rerun.errored, rerun.passed), (2, 1, 0));

    // A suite selects the tests below it.
    let run = f
        .ide
        .run_tests(
            SHOP,
            TestSelection::Items(vec![TestRef::suite("cart.spect")]),
        )
        .unwrap();
    let suite = finish(&mut f.ide, run);
    assert_eq!(suite.without_result, 2, "quiet and the scan-only ones");

    // History is bounded.
    for _ in 0..MAX_TEST_HISTORY + 2 {
        run_all(&mut f);
    }
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert_eq!(adds.history.len(), MAX_TEST_HISTORY);
    assert!(f.ide.test_runs().len() <= ide_core::test_explorer::MAX_TEST_RUNS);

    // A new discovery keeps the results of projects that remain.
    f.ide.request_projects().unwrap();
    wait(&mut f.ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    wait(&mut f.ide, "static test discovery", |ide| {
        ide.test_projects().iter().all(|p| p.scanned)
    });
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
}

#[test]
fn a_cancelled_run_leaves_its_tests_unknown() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "SLEEP 30000"]);
    let run = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    wait(&mut f.ide, "the run to start", |ide| {
        ide.test_node(SHOP, &id("wrong")).is_some_and(|n| n.running)
    });
    assert!(f.ide.execute_command("test.cancel", None).is_ok());
    let cancelled = finish(&mut f.ide, run);
    assert_eq!(cancelled.state, TestRunState::Cancelled);
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_eq!(wrong.status, TestStatus::Unknown);
    assert!(wrong.message.as_deref().unwrap().contains("cancelled"));
    assert!(!wrong.running);
    // Nothing left to cancel.
    assert!(f.ide.execute_command("test.cancel", None).is_err());
}

#[test]
fn editing_marks_results_stale_and_rescans_the_file() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    run_all(&mut f);
    let path = f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.edit(doc, EditCommand::Insert("test fresh\n".into()));
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert!(adds.stale, "{adds:?}");
    assert_eq!(adds.status, TestStatus::Passed, "kept, but marked");
    // The edited text (not the file on disk) is scanned again.
    wait(&mut f.ide, "the rescan", |ide| {
        ide.test_node(SHOP, &id("fresh")).is_some()
    });
    let marks = f.ide.test_marks(doc);
    assert!(
        marks
            .iter()
            .any(|m| m.id == id("adds") && m.line == 1 && m.stale),
        "{marks:?}"
    );
    // Tests in other files are not stale.
    assert!(
        !f.ide
            .test_node(SHOP, "nested/more.spect::deep")
            .unwrap()
            .stale
    );
}

#[test]
fn a_listing_adds_what_the_tool_knows() {
    let mut f = fixture(true);
    f.write(
        "app/shop/.found.txt",
        "cart.spect::adds\ncart.spect::generated\n",
    );
    assert!(f.ide.execute_command("test.discover", None).is_ok());
    wait(&mut f.ide, "the listings", |ide| {
        ide.test_runs()
            .iter()
            .all(|r| r.state != TestRunState::Running)
            && ide.test_projects().iter().all(|p| p.listed)
    });
    let generated = f.ide.test_node(SHOP, &id("generated")).unwrap();
    assert!(generated.from_listing);
    assert!(f.ide.test_node(SHOP, &id("adds")).unwrap().from_listing);
    // Statically found tests stay.
    assert!(f.ide.test_node(SHOP, &id("wrong")).is_some());
}

#[test]
fn the_commands_run_all_projects_and_the_test_at_the_cursor() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "FAIL cart.spect::wrong no"]);
    f.write("tools/.results.txt", "PASS lint.spekt::lints\n");
    assert!(
        f.ide
            .execute_command("test.rerunFailed", None)
            .unwrap_err()
            .contains("no test failed")
    );
    f.ide.execute_command("test.runAll", None).unwrap();
    wait(&mut f.ide, "both runs", |ide| {
        let runs = ide.test_runs();
        runs.len() == 2 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    assert_eq!(
        f.ide
            .test_node("test.spek/p#tools", "lint.spekt::lints")
            .unwrap()
            .status,
        TestStatus::Passed
    );
    f.ide.execute_command("test.rerunFailed", None).unwrap();
    wait(&mut f.ide, "the rerun", |ide| {
        let runs = ide.test_runs();
        runs.len() == 3 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    let rerun = f.ide.test_runs().last().cloned().unwrap();
    assert_eq!((rerun.failed, rerun.passed), (1, 0), "{rerun:?}");

    // At the cursor: inside `wrong`'s block (on the blank line after it),
    // only that test runs.
    let path: &Path = &f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(path).unwrap();
    let blank = CART.find("\n\n").unwrap() + 1;
    f.ide.set_selection(doc, Selection::caret(blank));
    f.ide
        .execute_command("test.runAtCursor", Some(doc))
        .unwrap();
    wait(&mut f.ide, "the cursor run", |ide| {
        let runs = ide.test_runs();
        runs.len() == 4 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    let at = f.ide.test_runs().last().cloned().unwrap();
    assert_eq!((at.failed, at.passed, at.skipped), (1, 0, 0), "{at:?}");
}

// ---- continuous testing (Phase 3 027, P2) -------------------------------------

fn save_edit(f: &mut Fixture, rel: &str, text: &str) {
    let doc = f.ide.open_file(&f.root.join(rel)).unwrap();
    f.ide.edit(doc, EditCommand::Insert(text.into()));
    f.ide.save(doc).unwrap();
}

/// The next continuous run (one not seen before), once it has finished.
fn continuous_run(f: &mut Fixture) -> ide_core::test_explorer::TestRun {
    let seen: Vec<_> = f.ide.test_runs().iter().map(|r| r.id).collect();
    let mut run = None;
    wait(&mut f.ide, "a continuous run", |ide| {
        if let ContinuousState::Running { run: r, .. } = ide.continuous_tests().state
            && !seen.contains(&r)
        {
            run = Some(r);
        }
        run.is_some()
    });
    finish(&mut f.ide, run.unwrap())
}

#[test]
fn continuous_testing_is_off_until_turned_on() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    assert_eq!(f.ide.continuous_tests().state, ContinuousState::Off);
    save_edit(&mut f, "app/shop/cart.spect", "test more\n");
    let deadline = Instant::now() + CONTINUOUS_QUIET * 2;
    while Instant::now() < deadline {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(50));
    }
    assert!(f.ide.test_runs().is_empty(), "nothing runs by default");
    assert_eq!(f.ide.continuous_tests().runs, 0);
}

#[test]
fn continuous_testing_runs_the_changed_test_file_or_everything() {
    let mut f = fixture(true);
    results(
        &f,
        &["PASS cart.spect::adds", "PASS nested/more.spect::deep"],
    );
    f.ide.set_continuous_tests(true);
    assert!(f.ide.settings().tests.continuous, "saved as a setting");
    assert_eq!(f.ide.continuous_tests().state, ContinuousState::Idle);

    // A test file: only its tests run, once the changes settle.
    save_edit(&mut f, "app/shop/cart.spect", "test more\n");
    assert_eq!(
        f.ide.continuous_tests().state,
        ContinuousState::Waiting { projects: 1 }
    );
    let run = continuous_run(&mut f);
    assert_eq!(
        run.kind,
        ide_core::test_explorer::TestRunKind::Run(TestSelection::Items(vec![TestRef::suite(
            "cart.spect"
        )]))
    );
    assert_eq!(status(&f.ide, "adds"), TestStatus::Passed);

    f.ide
        .set_setting(
            "tests.continuous_selection",
            &ide_core::settings_catalogue::SettingScope::Application,
            serde_json::json!("all"),
        )
        .unwrap();
    // Another file of the project, with every test chosen for source
    // changes (the affected tests are in `test_history.rs`): every test
    // runs. (The file watcher
    // may still report the earlier save, which starts a run of the test
    // file first.)
    f.write("app/shop/lib.src", "code\n");
    save_edit(&mut f, "app/shop/lib.src", "more ");
    let mut kinds = Vec::new();
    while kinds.len() < 3 {
        let run = continuous_run(&mut f);
        kinds.push(run.kind);
        if kinds.last()
            == Some(&ide_core::test_explorer::TestRunKind::Run(
                TestSelection::All,
            ))
        {
            break;
        }
    }
    assert_eq!(
        kinds.last(),
        Some(&ide_core::test_explorer::TestRunKind::Run(
            TestSelection::All
        )),
        "{kinds:?}"
    );
    assert!(f.ide.continuous_tests().runs >= 2);
}

#[test]
fn a_newer_change_cancels_the_continuous_run_and_pausing_stops_it() {
    let mut f = fixture(true);
    results(&f, &["SLEEP 20000", "PASS cart.spect::adds"]);
    f.ide.set_continuous_tests(true);
    save_edit(&mut f, "app/shop/cart.spect", "test more\n");
    let mut first = None;
    wait(&mut f.ide, "the first continuous run", |ide| {
        if let ContinuousState::Running { run, .. } = ide.continuous_tests().state {
            first = Some(run);
        }
        first.is_some()
    });
    let first = first.unwrap();
    save_edit(&mut f, "app/shop/cart.spect", "test again\n");
    wait(
        &mut f.ide,
        "the replacement run",
        |ide| matches!(ide.continuous_tests().state, ContinuousState::Running { run, .. } if run != first),
    );
    assert_eq!(
        f.ide.test_run(first).unwrap().state,
        TestRunState::Cancelled
    );
    assert_eq!(f.ide.continuous_tests().cancelled, 1);
    let ContinuousState::Running { run: second, .. } = f.ide.continuous_tests().state else {
        unreachable!()
    };

    // Pausing cancels the run and ignores changes until resumed.
    f.ide.set_continuous_tests_paused(true);
    assert_eq!(f.ide.continuous_tests().state, ContinuousState::Paused);
    finish(&mut f.ide, second);
    assert_eq!(
        f.ide.test_run(second).unwrap().state,
        TestRunState::Cancelled
    );
    save_edit(&mut f, "app/shop/cart.spect", "test paused\n");
    assert_eq!(f.ide.continuous_tests().state, ContinuousState::Paused);
    f.ide.set_continuous_tests_paused(false);
    assert_eq!(f.ide.continuous_tests().state, ContinuousState::Idle);
}

#[test]
fn continuous_testing_needs_trust() {
    let mut f = fixture(false);
    f.ide.set_continuous_tests(true);
    save_edit(&mut f, "app/shop/cart.spect", "test more\n");
    wait(&mut f.ide, "the refusal", |ide| {
        matches!(ide.continuous_tests().state, ContinuousState::Blocked(_))
    });
    assert!(f.ide.test_runs().is_empty());
}

/// Phase 3 036: the newest run's results as AI context, failures with
/// their messages and the run they came from.
#[test]
fn test_results_are_shared_as_context_with_their_run() {
    use ide_core::ai::host::{AiHost, ContextRequest};
    let mut f = fixture(true);
    let none = f
        .ide
        .ai_context(&ContextRequest::TestResults { project: None });
    assert!(none.is_err(), "{none:?}");
    results(
        &f,
        &[
            "PASS cart.spect::adds",
            "FAIL cart.spect::wrong two and two",
        ],
    );
    let run = run_all(&mut f);
    let text = f
        .ide
        .ai_context(&ContextRequest::TestResults { project: None })
        .unwrap()
        .text;
    assert!(
        text.contains(&format!("(run {}, Finished): 1 passed, 1 failed", run.id.0)),
        "{text}"
    );
    assert!(text.contains(&format!("failed {}", id("wrong"))), "{text}");
    assert!(text.contains("    two and two"), "{text}");
    assert!(!text.contains(&id("adds")), "{text}");
}

// ---- test subjects (AW-003, ADR 0080 decision 4) ------------------------------

#[test]
fn a_test_menu_runs_on_a_subject_the_core_resolved_and_refuses_forged_ones() {
    use ide_core::commands::{Availability, CommandState, MenuLocation};
    use ide_core::subjects::{SubjectId, SubjectKind};
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "FAIL cart.spect::wrong no"]);
    let project = SHOP;
    assert!(f.ide.test_projects().iter().any(|p| p.id == project));

    // The menu lists the test commands, available in a trusted folder.
    let subject = f.ide.subject_test(project, "cart.spect::adds").unwrap();
    let menu = f.ide.subject_menu(subject);
    let ids: Vec<&str> = menu.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["test.run", "test.debug", "test.runOneWithCoverage"]);
    assert!(
        menu.iter()
            .all(|i| i.availability == Availability::Available)
    );
    assert_eq!(
        f.ide
            .context_menu(MenuLocation::TestContext, None, CommandState::default()),
        menu
    );
    // Not in the palette: they need a subject.
    let run = f.ide.commands().get("test.run").unwrap();
    assert_eq!(run.meta.subject, Some(SubjectKind::Test));
    assert_eq!(run.meta.menus, [MenuLocation::TestContext]);

    // Running it runs that one test.
    f.ide.execute_command_on("test.run", subject).unwrap();
    wait(&mut f.ide, "the run", |ide| {
        let runs = ide.test_runs();
        runs.len() == 1 && runs[0].state == TestRunState::Finished
    });
    let only = f.ide.test_runs()[0].clone();
    assert_eq!((only.passed, only.failed), (1, 0), "{only:?}");

    // Forged: an id the core never handed out, a test that does not
    // exist, a project that does not exist.
    assert!(
        f.ide
            .execute_command_on("test.run", SubjectId(9_999))
            .unwrap_err()
            .contains("gone")
    );
    assert!(f.ide.subject_test(project, "cart.spect::nope").is_err());
    assert!(f.ide.subject_test("no.such/project", "").is_err());
    // Without a subject, through the ordinary path: refused.
    assert!(
        f.ide
            .execute_command("test.run", None)
            .unwrap_err()
            .contains("menu of a test")
    );
    // A command that takes no subject is not run on one.
    assert!(
        f.ide
            .execute_command_on("test.runAll", subject)
            .unwrap_err()
            .contains("does not run on a test")
    );
    // A subject of another kind is refused by a test command.
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    let symbol = f.ide.subject_symbol(doc, 0).unwrap();
    assert!(f.ide.subject_menu(symbol).is_empty());
    assert!(
        f.ide
            .execute_command_on("test.run", symbol)
            .unwrap_err()
            .contains("runs on a test")
    );
    // A position past the document's end is not a symbol.
    assert!(f.ide.subject_symbol(doc, usize::MAX).is_err());
    let whole = f.ide.subject_test(project, "").unwrap();
    f.ide.execute_command_on("test.run", whole).unwrap();
    wait(&mut f.ide, "the project run", |ide| {
        let runs = ide.test_runs();
        runs.len() == 2 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    let all = f.ide.test_runs()[1].clone();
    assert_eq!((all.passed, all.failed), (1, 1), "{all:?}");
}

#[test]
fn subjects_of_every_kind_exist_in_the_core_or_are_refused() {
    let mut f = fixture(true);
    let path = f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(&path).unwrap();
    // A symbol inside the document; past its end is refused.
    assert!(f.ide.subject_symbol(doc, 1).is_ok());
    assert!(f.ide.subject_symbol(doc, CART.chars().count() + 1).is_err());
    // A problem that is not listed.
    assert!(f.ide.subject_diagnostic(&path, 0, 0, "invented").is_err());
    // A change in a folder with no repository.
    assert!(f.ide.subject_change(&f.root, &path).is_err());
    // A frame of a debug session that does not exist.
    assert!(f.ide.subject_stack_frame(42, 1).is_err());
    // A reference inside the folder, and outside it.
    assert!(f.ide.subject_reference(&path, 1, 1).is_ok());
    let outside = std::env::temp_dir().join("sorite-not-in-the-folder.txt");
    assert!(f.ide.subject_reference(&outside, 1, 1).is_err());
    assert!(f.ide.subject_reference(&path, 0, 1).is_err());
}
