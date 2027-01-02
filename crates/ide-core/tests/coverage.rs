//! Phase 3 027: coverage against synthetic tests providers (two
//! registrants: one writes its report with the tests, one in a report
//! step). Runs and their test results, editor marks, stale files (edited,
//! unsaved, changed on disk), report
//! paths outside the workspace, comparison, imports (good, malformed and
//! too large), trust and provider refusals, cancellation, the bound on
//! kept results, and a run that leaves no report.

mod tests_support;

use std::fs;

use ide_core::coverage::{
    CoverageRunId, CoverageRunState, CoverageSource, LineState, MAX_COVERAGE_RUNS,
};
use ide_core::extensions::{SettingData, SettingLayer};
use ide_core::languages::testing::TestSelection;
use ide_core::test_explorer::TestStatus;
use ide_core::text::EditCommand;
use tests_support::*;

fn finish_coverage(f: &mut Fixture, run: CoverageRunId) -> ide_core::coverage::CoverageRun {
    wait(&mut f.ide, "the coverage run", |ide| {
        ide.coverage_run(run).is_some_and(|r| {
            !matches!(
                r.state,
                CoverageRunState::Running | CoverageRunState::Reading
            )
        })
    });
    f.ide.coverage_run(run).unwrap()
}

/// An LCOV report for `cart.spect`: line 1 ran, line 4 ran with one of two
/// branches, line 5 never ran; plus a file outside the workspace and one
/// that does not exist.
fn lcov(f: &Fixture, line5: u32) -> String {
    format!(
        "TN:\nSF:{cart}\nFN:1,adds\nFNDA:1,adds\nFN:5,quiet\nFNDA:{line5},quiet\nDA:1,3\nDA:4,2\nBRDA:4,0,0,1\nBRDA:4,0,1,0\nDA:5,{line5}\nDA:99,1\nend_of_record\nSF:/etc/hosts\nDA:1,1\nend_of_record\nSF:gone.spect\nDA:1,1\nend_of_record\n",
        cart = f.root.join("app/shop/cart.spect").display()
    )
}

fn coverage_of(f: &mut Fixture, report: &str) -> ide_core::coverage::CoverageRun {
    f.write("app/shop/.coverage.src", report);
    let run = f
        .ide
        .run_tests_with_coverage(SHOP, TestSelection::All)
        .unwrap();
    finish_coverage(f, run)
}

#[test]
fn a_coverage_run_reports_tests_and_marks_lines() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "FAIL cart.spect::wrong no"]);
    let report = lcov(&f, 0);
    let run = coverage_of(&mut f, &report);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert!(matches!(&run.source, CoverageSource::Run { project, .. } if project == SHOP));
    assert_eq!(run.files, 1, "{run:?}");
    assert_eq!(run.unresolved, 2, "outside the workspace, and missing");
    assert_eq!((run.totals.lines.covered, run.totals.lines.total), (3, 4));
    assert_eq!(
        (run.totals.branches.covered, run.totals.branches.total),
        (1, 2)
    );
    assert_eq!(
        (run.totals.functions.covered, run.totals.functions.total),
        (1, 2)
    );
    assert!(run.exact_counts);

    // The tests ran as in a plain run.
    let node = f.ide.test_node(SHOP, &id("adds"));
    assert_eq!(status(&f.ide, "adds"), TestStatus::Passed, "{node:?}");
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);

    // Marks: zero-based lines; lines past the end are not shown.
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    let marks = f.ide.coverage_marks(doc).expect("marks");
    assert!(!marks.stale);
    let lines: Vec<(u32, LineState, u64)> = marks
        .lines
        .iter()
        .map(|l| (l.line, l.state, l.hits))
        .collect();
    assert_eq!(
        lines,
        [
            (0, LineState::Covered, 3),
            (3, LineState::Partial, 2),
            (4, LineState::Uncovered, 0)
        ]
    );
    let files = f.ide.coverage_files(run.id);
    assert_eq!(files.len(), 1);
    assert!(files[0].path.ends_with("app/shop/cart.spect"));

    // An edit makes the coverage stale; the marks stay, flagged.
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    let marks = f.ide.coverage_marks(doc).unwrap();
    assert!(marks.stale);
    assert_eq!(f.ide.coverage_run(run.id).unwrap().stale_files, 1);
    assert!(f.ide.coverage_files(run.id)[0].stale);
}

#[test]
fn a_file_changed_outside_the_editor_or_unsaved_is_stale() {
    // Changed on disk after the run: the watcher marks it stale.
    let mut f = fixture(true);
    let report = lcov(&f, 0);
    let run = coverage_of(&mut f, &report);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert!(!f.ide.coverage_files(run.id)[0].stale);
    f.write("app/shop/cart.spect", &format!("{CART}test more\n"));
    wait(&mut f.ide, "stale coverage", |ide| {
        ide.coverage_files(run.id)[0].stale
    });

    // Unsaved when the result arrives: stale from the start.
    let mut f = fixture(true);
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    let report = lcov(&f, 0);
    let run = coverage_of(&mut f, &report);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert!(f.ide.coverage_marks(doc).unwrap().stale);
}

#[test]
fn a_report_step_runs_after_the_tests_and_reads_the_folder() {
    let mut f = fixture(true);
    f.write(
        "tools/.coverage.src",
        &format!(
            "SF:{}\nDA:1,0\nend_of_record\n",
            f.root.join("tools/lint.spekt").display()
        ),
    );
    f.write("tools/.results.txt", "PASS lint.spekt::lints\n");
    let run = f
        .ide
        .run_tests_with_coverage("test.spek/p#tools", TestSelection::All)
        .unwrap();
    let run = finish_coverage(&mut f, run);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert_eq!((run.totals.lines.covered, run.totals.lines.total), (0, 1));
    assert_eq!(run.reports, 1);
}

#[test]
fn two_results_compare_line_by_line() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    let first = lcov(&f, 0);
    let before = coverage_of(&mut f, &first);
    let second = lcov(&f, 4).replace("DA:1,3", "DA:1,0");
    let after = coverage_of(&mut f, &second);
    let cmp = f.ide.compare_coverage(before.id, after.id).unwrap();
    assert_eq!(cmp.files.len(), 1);
    assert_eq!(cmp.files[0].newly_uncovered, [1]);
    assert_eq!(cmp.files[0].newly_covered, [5]);
    assert_eq!(cmp.totals_before.lines.covered, 3);
    assert_eq!(cmp.totals_after.lines.covered, 3);
    // The newest result marks the editor.
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    assert_eq!(f.ide.coverage_marks(doc).unwrap().run, after.id);
    assert!(
        f.ide
            .compare_coverage(before.id, CoverageRunId(999))
            .is_err()
    );
}

#[test]
fn imports_read_standard_reports_and_refuse_bad_ones() {
    let mut f = fixture(false);
    // No trust is needed: an import runs nothing.
    let outside = tempfile::tempdir().unwrap();
    let report = outside.path().join("coverage.xml");
    fs::write(
        &report,
        format!(
            r#"<?xml version="1.0"?><coverage><sources><source>{}</source></sources><packages><package><classes><class filename="cart.spect"><lines><line number="1" hits="1"/><line number="2" hits="0"/></lines></class></classes></package></packages></coverage>"#,
            f.root.join("app/shop").display()
        ),
    )
    .unwrap();
    let run = f.ide.import_coverage(&report).unwrap();
    let run = finish_coverage(&mut f, run);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert_eq!(run.format, Some(ide_coverage::Format::Cobertura));
    assert_eq!((run.totals.lines.covered, run.totals.lines.total), (1, 2));

    let broken = outside.path().join("broken.info");
    fs::write(&broken, "SF:a\nDA:1,1\nSF:b\n").unwrap();
    let run = f.ide.import_coverage(&broken).unwrap();
    let run = finish_coverage(&mut f, run);
    assert!(
        matches!(&run.state, CoverageRunState::Failed(why) if why.contains("end_of_record")),
        "{run:?}"
    );

    let huge = outside.path().join("huge.info");
    let file = fs::File::create(&huge).unwrap();
    file.set_len(ide_coverage::MAX_REPORT_BYTES as u64 + 1)
        .unwrap();
    let run = f.ide.import_coverage(&huge).unwrap();
    let run = finish_coverage(&mut f, run);
    assert!(
        matches!(&run.state, CoverageRunState::Failed(why) if why.contains("MiB")),
        "{run:?}"
    );
}

#[test]
fn runs_need_trust_and_a_willing_provider() {
    let mut f = fixture(false);
    assert!(
        f.ide
            .run_tests_with_coverage(SHOP, TestSelection::All)
            .is_err()
    );
    assert!(f.ide.coverage_runs().is_empty());
    f.ide.set_workspace_trust(true).unwrap();
    f.write("app/shop/no-coverage", "");
    let err = f
        .ide
        .run_tests_with_coverage(SHOP, TestSelection::All)
        .unwrap_err();
    assert!(err.contains("no coverage tool"), "{err}");
    assert!(
        f.ide
            .run_tests_with_coverage(SHOP, TestSelection::Items(Vec::new()))
            .is_err()
    );
}

#[test]
fn no_report_says_what_coverage_needs() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    // `.coverage.src` missing: the tool writes nothing.
    let run = f
        .ide
        .run_tests_with_coverage(SHOP, TestSelection::All)
        .unwrap();
    let run = finish_coverage(&mut f, run);
    assert!(
        matches!(&run.state, CoverageRunState::Failed(why) if why.contains("no report") && why.contains("the spec coverage tool")),
        "{run:?}"
    );
}

#[test]
fn a_cancelled_run_reads_nothing() {
    let mut f = fixture(true);
    results(&f, &["SLEEP 5000", "PASS cart.spect::adds"]);
    let report = lcov(&f, 0);
    f.write("app/shop/.coverage.src", &report);
    let run = f
        .ide
        .run_tests_with_coverage(SHOP, TestSelection::All)
        .unwrap();
    let CoverageSource::Run { test_run, .. } = f.ide.coverage_run(run).unwrap().source else {
        panic!("a run");
    };
    wait(&mut f.ide, "the run to start", |ide| {
        ide.test_run(test_run).is_some()
    });
    f.ide.cancel_test_run(test_run);
    let run = finish_coverage(&mut f, run);
    assert_eq!(run.state, CoverageRunState::Cancelled);
}

#[test]
fn only_the_newest_results_are_kept() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    let report = lcov(&f, 0);
    let mut ids = Vec::new();
    for _ in 0..MAX_COVERAGE_RUNS + 2 {
        ids.push(coverage_of(&mut f, &report).id);
    }
    let kept: Vec<CoverageRunId> = f.ide.coverage_runs().iter().map(|r| r.id).collect();
    assert_eq!(kept, ids[2..]);
    f.ide.clear_coverage();
    assert!(f.ide.coverage_runs().is_empty());
}

// ---- P4E-049: the marks follow their lines, and what is known of a line -----

const LENS: &str = "sorite.coverage-lens";
const LINE_TESTS: &str = r#"{"version":1,"whole":true,"tests":["cart.spect::adds","cart.spect::wrong"],"files":{"CART":{"1":[0,1],"4":[1]}}}"#;

fn states(f: &Fixture, doc: ide_core::documents::DocumentId) -> Vec<(u32, LineState)> {
    let marks = f.ide.coverage_marks(doc).unwrap();
    marks.lines.iter().map(|l| (l.line, l.state)).collect()
}

/// After an edit, marks once stayed on their old line numbers, beside other
/// code.
#[test]
fn marks_follow_their_lines_and_changed_lines_have_none() {
    use LineState::{Covered, Partial, Uncovered};
    let mut f = fixture(true);
    let report = lcov(&f, 0);
    coverage_of(&mut f, &report);
    let cart = f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(&cart).unwrap();
    f.ide.go_to_line(doc, 2, None);
    f.ide.edit(doc, EditCommand::Insert("one\ntwo\n".into()));
    assert_eq!(
        states(&f, doc),
        [(0, Covered), (5, Partial), (6, Uncovered)]
    );
    f.ide.go_to_line(doc, 6, None);
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    assert_eq!(states(&f, doc), [(0, Covered), (6, Uncovered)]);
    assert!(f.ide.coverage_line(doc, 5).is_none());
    let line = f.ide.coverage_line(doc, 6).unwrap();
    assert!(line.stale && !line.uncertain);
    assert_eq!(f.ide.next_uncovered(doc, 0, true), Some(6));
    assert_eq!(f.ide.next_uncovered(doc, 6, true), Some(6), "round the end");

    // Written by someone else while the file is closed: the same.
    f.ide.close_document(doc, true).unwrap();
    f.write("app/shop/cart.spect", &format!("new\n{CART}"));
    wait(&mut f.ide, "stale coverage", |ide| {
        let run = ide.coverage_runs().pop().unwrap();
        ide.coverage_files(run.id)[0].stale
    });
    let doc = f.ide.open_file(&cart).unwrap();
    assert_eq!(
        states(&f, doc),
        [(1, Covered), (4, Partial), (5, Uncovered)]
    );
}

#[test]
fn a_report_older_than_its_file_is_uncertain() {
    let mut f = fixture(false);
    let outside = tempfile::tempdir().unwrap();
    let report = outside.path().join("lcov.info");
    fs::write(&report, lcov(&f, 0)).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
    let file = fs::File::options().write(true).open(&report).unwrap();
    file.set_modified(old).unwrap();
    let run = f.ide.import_coverage(&report).unwrap();
    let run = finish_coverage(&mut f, run);
    assert!(run.at > 0 && !run.by_test);
    let doc = f.ide.open_file(&f.root.join("app/shop/cart.spect"));
    let marks = f.ide.coverage_marks(doc.unwrap()).unwrap();
    assert!(marks.stale && marks.uncertain && marks.lines.len() == 3);
}

/// Comparing by line number alone once took moved lines for lost ones.
#[test]
fn two_results_compare_the_lines_that_both_have() {
    let mut f = fixture(true);
    let first = lcov(&f, 0);
    let before = coverage_of(&mut f, &first);
    f.write("app/shop/cart.spect", &format!("new\n{CART}"));
    let cart = f.root.join("app/shop/cart.spect");
    // The same lines, one further down; the last one runs now.
    let second = format!(
        "SF:{}\nDA:1,0\nDA:2,3\nDA:5,2\nDA:6,2\nend_of_record\n",
        cart.display()
    );
    let after = coverage_of(&mut f, &second);
    let cmp = f.ide.compare_coverage(before.id, after.id).unwrap();
    assert_eq!(cmp.files[0].newly_covered, [6]);
    assert!(cmp.files[0].newly_uncovered.is_empty());

    // At the line, in the editor.
    let doc = f.ide.open_file(&cart).unwrap();
    f.ide.set_coverage_baseline(Some(before.id));
    let then =
        |ide: &ide_core::Ide, line| ide.coverage_line(doc, line).unwrap().baseline.unwrap().1;
    assert_eq!(then(&f.ide, 5), Some(LineState::Uncovered));
    assert_eq!(then(&f.ide, 0), None);
    // The older result can be shown, until a new one arrives.
    f.ide.choose_coverage(Some(before.id));
    assert_eq!(f.ide.coverage_marks(doc).unwrap().run, before.id);
    assert!(
        f.ide.coverage_line(doc, 5).unwrap().baseline.is_none(),
        "itself"
    );
    let third = coverage_of(&mut f, &second);
    assert_eq!(f.ide.coverage_marks(doc).unwrap().run, third.id);
    f.ide.clear_coverage();
    assert!(f.ide.coverage_baseline().is_none());
}

#[test]
fn the_lens_shows_what_ran_and_by_which_tests_only_while_it_is_on() {
    use ide_core::contracts::decorations::LineForm;
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "PASS cart.spect::wrong"]);
    let cart = f.root.join("app/shop/cart.spect");
    let tests = LINE_TESTS.replace("CART", &cart.display().to_string().replace('\\', "\\\\"));
    f.write("app/shop/.line-tests.src", &tests);
    let report = lcov(&f, 0);
    let run = coverage_of(&mut f, &report);
    assert!(!run.by_test, "nobody asked for it");
    let doc = f.ide.open_file(&cart).unwrap();
    let shown = |ide: &mut ide_core::Ide| {
        ide.follow_coverage(doc);
        let all = ide.line_decorations(doc, 0..100).into_iter();
        all.map(|d| match d.form {
            LineForm::Note { text, .. } => (d.line, text),
            other => (d.line, format!("{other:?}")),
        })
        .collect::<Vec<_>>()
    };
    assert!(shown(&mut f.ide).is_empty());

    f.ide.set_extension_enabled(LENS, true).unwrap();
    let run = coverage_of(&mut f, &report);
    assert!(run.by_test, "{run:?}");
    let say = |l: usize, t: &str| (l, t.to_owned());
    assert_eq!(
        shown(&mut f.ide),
        [
            say(0, "ran 3 times \u{b7} 2 tests"),
            say(3, "Tint(Warning)"),
            say(4, "Tint(Error)")
        ]
    );
    let of = |ide: &ide_core::Ide, line| ide.coverage_line(doc, line).unwrap().tests.unwrap();
    assert_eq!(of(&f.ide, 0), ["cart.spect::adds", "cart.spect::wrong"]);
    assert_eq!(of(&f.ide, 3), ["cart.spect::wrong"]);
    assert!(of(&f.ide, 4).is_empty());
    // They move with their line.
    f.ide.edit(doc, EditCommand::Insert("new\n".into()));
    assert_eq!(of(&f.ide, 4), ["cart.spect::wrong"]);
    assert_eq!(shown(&mut f.ide)[0].0, 1, "the caret is on that line now");

    f.ide.set_extension_enabled(LENS, false).unwrap();
    assert!(shown(&mut f.ide).is_empty());
    assert!(f.ide.coverage_marks(doc).is_some(), "the results stay");

    // Without the names of the tests, where they take too long.
    f.ide.set_extension_enabled(LENS, true).unwrap();
    let name_tests = |f: &mut Fixture, on: bool| {
        let (layer, value) = (SettingLayer::User, SettingData::Bool(on));
        f.ide.set_extension_setting(LENS, "tests", layer, value)
    };
    name_tests(&mut f, false).unwrap();
    assert!(!coverage_of(&mut f, &report).by_test);
    name_tests(&mut f, true).unwrap();
    assert!(coverage_of(&mut f, &report).by_test);

    // A file that does not fit is left alone; the coverage counts.
    f.write("app/shop/.line-tests.src", "{}");
    let run = coverage_of(&mut f, &report);
    assert_eq!(run.state, CoverageRunState::Ready);
    assert!(!run.by_test);
}
