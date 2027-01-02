//! What the Test Lab window lists and says of a test, over results that the
//! core recorded from real runs of a synthetic test tool (P4E-014). No
//! window.

#[path = "../../ide-core/tests/tests_support/mod.rs"]
mod tests_support;

use tests_support::*;

use ide_core::test_explorer::RepeatState;
use ide_core::test_lab::EXTENSION;
use ide_workbench::model::test_lab::{Row, TIMES, TestLabModel, nothing};

fn said(m: &TestLabModel) -> Vec<String> {
    m.rows().iter().map(Row::said).collect()
}

fn read(f: &Fixture, m: &mut TestLabModel) {
    m.stale();
    m.follow(&f.ide, true);
}

/// Wait until the results of every run have the stamp of their code.
fn stamped(f: &mut Fixture, name: &str) {
    wait(&mut f.ide, "the code stamps", |ide| {
        let node = ide.test_node(SHOP, &id(name)).unwrap();
        !node.records.is_empty() && node.records.iter().all(|r| r.code.is_some())
    });
}

fn repeat(f: &mut Fixture, m: &mut TestLabModel, others: bool) {
    m.repeat(&mut f.ide, others);
    assert_eq!(m.error, None);
    wait(&mut f.ide, "the repeated runs", |ide| {
        ide.repeated_tests()
            .is_some_and(|r| r.state != RepeatState::Running)
    });
}

#[test]
fn a_test_that_fails_in_company_is_found_and_explained() {
    let mut f = fixture(true);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    let mut m = TestLabModel::default();
    m.follow(&f.ide, false);
    assert_eq!(m.reads, 0, "nothing is read while it is hidden");
    read(&f, &mut m);
    assert!(m.rows().is_empty());
    assert!(nothing(m.tests, &m.filter).starts_with("No results"));

    // Alone it passes, five times.
    m.show((SHOP.to_owned(), id("wrong")));
    read(&f, &mut m);
    let d = m.detail().unwrap().clone();
    assert_eq!(d.findings, ["No results are kept of this test yet."]);
    assert_eq!(d.company.as_ref().unwrap().1, "with cart.spect");
    results(&f, &["PASS cart.spect::wrong"]);
    repeat(&mut f, &mut m, false);
    assert_eq!(
        f.ide.repeated_tests().unwrap().text(),
        "Ran 5 times: no failure"
    );
    read(&f, &mut m);
    assert!(nothing(m.tests, &m.filter).starts_with("Nothing stands out"));

    // With its suite it fails, each time.
    results(
        &f,
        &[
            "PASS cart.spect::adds",
            "FAIL cart.spect::wrong the cart is not empty",
            "PASS cart.spect::cases[1]",
            "FAIL cart.spect::cases[2] off by one",
        ],
    );
    repeat(&mut f, &mut m, true);
    assert_eq!(
        f.ide.repeated_tests().unwrap().text(),
        "Ran 5 times: 5 runs with a failure"
    );
    stamped(&mut f, "wrong");
    read(&f, &mut m);
    assert_eq!(
        said(&m),
        [
            "Pass and fail on the same code, 1",
            "wrong, failed 5 of 10 runs",
            "With cases, 1",
            "cases, 2 cases, 1 failing",
        ]
    );
    let d = m.detail().unwrap();
    assert_eq!(
        d.findings[..2],
        [
            "Passed 5 times and failed 5 times on the same code, the last time just now.",
            "It failed only when other tests ran too. This points to something that they share, or to their order. Alone: 5 passed, 0 failed. With others: 0 passed, 5 failed.",
        ]
    );
    assert_eq!(d.ran.len(), 10);
    assert_eq!(d.ran[0].text, "passed, just now, alone");
    assert_eq!(d.ran[9].text, "failed, just now, with 2 others");
    assert_eq!(d.ran[9].message.as_deref(), Some("the cart is not empty"));
    assert!(d.ran.iter().all(|r| !r.other_code));

    // Another test is chosen, and a group closed.
    let row = m.rows().iter().find(|r| r.text == "cases").unwrap().clone();
    m.choose(&row);
    read(&f, &mut m);
    let cases = &m.detail().unwrap().cases;
    assert_eq!(cases[0], ("1".into(), "passed 5 times".into()));
    assert!(
        cases[1].1.ends_with("failed 5 times; off by one"),
        "{cases:?}"
    );
    let group = m.rows()[0].clone();
    m.toggle(&group);
    read(&f, &mut m);
    assert!(!said(&m).iter().any(|r| r.contains("of 10 runs")));
    m.filter = "nobody".into();
    read(&f, &mut m);
    assert_eq!(nothing(m.tests, &m.filter), "No test fits.");

    // The code changed, and then it always fails: it broke.
    m.filter.clear();
    f.write("app/shop/main.rs", "fn main() {}\n");
    results(&f, &["PASS cart.spect::adds"]);
    run_all(&mut f);
    // The code is looked at once more after a run. An edit before that
    // leaves the results without a mark of their code, rightly.
    stamped(&mut f, "adds");
    f.write("app/shop/main.rs", "fn main() { panic!() }\n");
    results(&f, &["FAIL cart.spect::adds boom"]);
    run_all(&mut f);
    stamped(&mut f, "adds");
    m.show((SHOP.to_owned(), id("adds")));
    read(&f, &mut m);
    assert!(
        said(&m).contains(&"adds, fails since just now".to_owned()),
        "{:?}",
        said(&m)
    );
    let d = m.detail().unwrap();
    assert!(d.ran.last().unwrap().other_code);
    assert_eq!(
        d.findings,
        ["Failed in the last run, after it had passed. It began just now."]
    );

    // Without trust nothing runs, and the window says why.
    f.ide.set_workspace_trust(false).unwrap();
    m.repeat(&mut f.ide, false);
    assert!(m.error.as_ref().unwrap().contains("trust"), "{:?}", m.error);
    assert_eq!(TIMES[m.times], 5);
}

#[test]
fn off_nothing_of_it_is_there_and_the_results_stay() {
    let mut f = fixture(true);
    assert!(!f.ide.test_lab_on(), "off until it is switched on");
    let shown = |f: &Fixture| {
        let commands = f.ide.commands();
        commands.iter().any(|c| c.id == ide_core::test_lab::SHOW)
    };
    assert!(!shown(&f));
    results(&f, &["PASS cart.spect::adds"]);
    run_all(&mut f);
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(shown(&f));
    assert_eq!(f.ide.tests_with_results().count(), 1);
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!shown(&f) && !f.ide.test_lab_on());
    assert_eq!(f.ide.test_node(SHOP, &id("adds")).unwrap().records.len(), 1);
}
