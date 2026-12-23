//! P4-024: the persisted test index and history, flaky marks from results
//! on the same code, coverage totals, and affected tests with their basis
//! (requested and in continuous testing), against the synthetic tests
//! providers.

mod tests_support;

use tests_support::*;

use ide_core::languages::testing::{TestRef, TestSelection};
use ide_core::settings_catalogue::SettingScope;
use ide_core::test_explorer::{AffectedState, ContinuousState, ImpactBasis, TestStatus};
use ide_core::text::EditCommand;

fn shop(
    projects: &[ide_core::test_explorer::TestProject],
) -> &ide_core::test_explorer::TestProject {
    projects.iter().find(|p| p.id == SHOP).unwrap()
}

/// Wait until the latest result of `name` has its code stamp settled
/// (both stamps of the run arrived).
fn stamped(f: &mut Fixture, name: &str, results: usize) {
    wait(&mut f.ide, "the run's code stamps", |ide| {
        ide.test_node(SHOP, &id(name))
            .is_some_and(|n| n.records.len() == results && n.records.last().unwrap().code.is_some())
    });
}

#[test]
fn the_index_and_results_survive_a_restart_and_unchanged_files_are_not_read() {
    let mut f = fixture(true);
    let first = f.ide.test_projects();
    assert_eq!(
        shop(&first).files_read,
        3,
        "a first scan reads every test file"
    );
    results(
        &f,
        &["PASS cart.spect::adds", "FAIL cart.spect::wrong boom"],
    );
    run_all(&mut f);
    stamped(&mut f, "wrong", 1);

    f.restart(true);
    let projects = f.ide.test_projects();
    let p = shop(&projects);
    assert_eq!(
        (p.files_read, p.files_reused),
        (0, 3),
        "unchanged files reused"
    );
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert_eq!(adds.status, TestStatus::Passed);
    assert!(
        adds.restored && adds.stale,
        "an earlier session's result is marked"
    );
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_eq!(wrong.status, TestStatus::Failed);
    assert_eq!(wrong.message.as_deref(), Some("boom"));
    assert_eq!(wrong.records.len(), 1);
    assert!(wrong.records[0].code.is_some());

    // A test file that changed is read again; the others are reused.
    f.write("app/shop/nested/more.spect", "test deep\ntest deeper\n");
    f.restart(true);
    let projects = f.ide.test_projects();
    let p = shop(&projects);
    assert_eq!((p.files_read, p.files_reused), (1, 2));
    assert!(f.ide.test_node(SHOP, "nested/more.spect::deeper").is_some());

    // A new run replaces the restored state.
    run_all(&mut f);
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert!(!adds.restored && !adds.stale);
    assert_eq!(adds.records.len(), 2);

    // Clearing the history keeps the tests and forgets the results, also
    // after a restart.
    f.ide.clear_test_history();
    assert!(
        f.ide
            .test_node(SHOP, &id("adds"))
            .unwrap()
            .records
            .is_empty()
    );
    f.restart(true);
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert!(adds.records.is_empty());
    assert_eq!(adds.status, TestStatus::Unknown);
}

#[test]
fn no_results_are_kept_with_a_history_of_zero_days() {
    let mut f = fixture(true);
    f.ide
        .set_setting(
            "tests.history_days",
            &SettingScope::Application,
            serde_json::json!(0),
        )
        .unwrap();
    results(&f, &["PASS cart.spect::adds"]);
    run_all(&mut f);
    f.restart(true);
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert!(adds.records.is_empty(), "{adds:?}");
    assert_eq!(adds.status, TestStatus::Unknown);
    // The index is still kept: nothing was read again.
    assert_eq!(shop(&f.ide.test_projects()).files_reused, 3);
}

#[test]
fn flaky_marks_need_a_pass_and_a_fail_on_the_same_code() {
    let mut f = fixture(true);
    f.write("app/shop/main.rs", "fn main() {}\n");
    results(&f, &["PASS cart.spect::adds", "PASS cart.spect::wrong"]);
    run_all(&mut f);
    stamped(&mut f, "adds", 1);
    // Only the results changed (a hidden file, not code): same stamp.
    results(
        &f,
        &["FAIL cart.spect::adds flaked", "PASS cart.spect::wrong"],
    );
    run_all(&mut f);
    stamped(&mut f, "adds", 2);
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    let flaky = adds
        .flaky
        .clone()
        .expect("passed and failed on the same code");
    assert_eq!((flaky.flips, flaky.runs), (1, 2));
    assert_eq!(adds.records[0].code, adds.records[1].code);
    assert!(f.ide.test_node(SHOP, &id("wrong")).unwrap().flaky.is_none());

    // The code changed, then `wrong` failed: a regression, not flaky.
    f.write("app/shop/main.rs", "fn main() { panic!() }\n");
    results(
        &f,
        &["PASS cart.spect::adds", "FAIL cart.spect::wrong broke"],
    );
    run_all(&mut f);
    stamped(&mut f, "wrong", 3);
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_ne!(wrong.records[1].code, wrong.records[2].code);
    assert!(wrong.flaky.is_none(), "{wrong:?}");
    // The evidence for `adds` stays: two results on the earlier code.
    assert_eq!(
        f.ide
            .test_node(SHOP, &id("adds"))
            .unwrap()
            .flaky
            .unwrap()
            .runs,
        2
    );
    assert!(
        f.ide.test_node(SHOP, &id("adds")).unwrap().records[1]
            .duration_ms
            .is_none(),
        "the fake tool reports no durations"
    );
}

#[test]
fn coverage_totals_are_kept_across_sessions() {
    let mut f = fixture(true);
    f.write("app/shop/lib.src", "one\ntwo\n");
    let report = format!(
        "SF:{}\nDA:1,3\nDA:2,0\nend_of_record\n",
        f.root.join("app/shop/lib.src").display()
    );
    f.write("app/shop/.coverage.src", &report);
    results(&f, &["PASS cart.spect::adds"]);
    f.ide
        .run_tests_with_coverage(SHOP, TestSelection::All)
        .unwrap();
    wait(&mut f.ide, "the coverage history", |ide| {
        !ide.test_coverage_history(SHOP).is_empty()
    });
    let h = f.ide.test_coverage_history(SHOP);
    assert_eq!(h[0].lines, (1, 2));
    f.restart(true);
    assert_eq!(f.ide.test_coverage_history(SHOP), h);
}

#[test]
fn affected_tests_name_their_basis_and_continuous_testing_runs_them() {
    let mut f = fixture(true);
    f.write("app/shop/pricing.src", "price\n");
    f.write("app/shop/pricing_test.spect", "test totals\n");
    f.write("app/shop/nested/more.spect", "uses pricing\ntest deep\n");
    f.restart(true);
    let changed = f.root.join("app/shop/pricing.src");
    f.ide.request_affected_tests(vec![changed.clone()]).unwrap();
    assert_eq!(f.ide.affected_tests(), Some(AffectedState::Computing));
    wait(&mut f.ide, "the affected tests", |ide| {
        matches!(ide.affected_tests(), Some(AffectedState::Ready(_)))
    });
    let Some(AffectedState::Ready(answer)) = f.ide.affected_tests() else {
        unreachable!()
    };
    let got: Vec<(&str, ImpactBasis, &str)> = answer
        .tests
        .iter()
        .map(|t| (t.id.as_str(), t.basis, t.reason.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "nested/more.spect",
                ImpactBasis::Reference,
                "mentions `pricing`"
            ),
            (
                "pricing_test.spect",
                ImpactBasis::Naming,
                "named after `pricing.src`"
            ),
        ]
    );
    assert!(answer.unmatched.is_empty());
    let runs = f.ide.run_affected_tests().unwrap();
    assert_eq!(runs.len(), 1);
    let run = finish(&mut f.ide, runs[0]);
    assert_eq!(
        run.kind,
        ide_core::test_explorer::TestRunKind::Run(TestSelection::Items(vec![
            TestRef::suite("nested/more.spect"),
            TestRef::suite("pricing_test.spect"),
        ]))
    );

    // Continuous testing runs the affected tests of a saved source file.
    results(&f, &["PASS pricing_test.spect::totals"]);
    f.ide.set_continuous_tests(true);
    let doc = f.ide.open_file(&changed).unwrap();
    f.ide.edit(doc, EditCommand::Insert("cheap ".into()));
    f.ide.save(doc).unwrap();
    let seen: Vec<_> = f.ide.test_runs().iter().map(|r| r.id).collect();
    let mut started = None;
    wait(&mut f.ide, "a continuous run", |ide| {
        if let ContinuousState::Running { run, .. } = ide.continuous_tests().state
            && !seen.contains(&run)
        {
            started = Some(run);
        }
        started.is_some()
    });
    let run = finish(&mut f.ide, started.unwrap());
    let ide_core::test_explorer::TestRunKind::Run(TestSelection::Items(items)) = run.kind else {
        panic!("{:?}", run.kind)
    };
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(
        f.ide.continuous_tests().last_selection.as_deref(),
        Some("2 affected tests")
    );
}
