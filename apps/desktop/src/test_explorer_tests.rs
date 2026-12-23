//! The Tests tool window (Phase 3 026 and 027): offered where a project
//! has a tests provider, reading nothing while hidden; shown, it lists the
//! tests static discovery found (no trust needed), with statuses that say
//! unknown until a run reports, a filter, and named controls.

use egui_kittest::kittest::{NodeT, Queryable};

use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

const LIB: &str = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds_two_numbers() {\n        assert_eq!(super::add(1, 2), 3);\n    }\n\n    #[test]\n    fn adds_negative_numbers() {\n        assert_eq!(super::add(-1, -2), -3);\n    }\n}\n";

#[test]
fn the_tests_window_lists_discovered_tests_without_running_them() {
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .file("src/lib.rs", LIB);
    let mut h = ws.open();
    wait_until(&mut h, "a project with a tests provider", |app| {
        !app.ide.test_projects().is_empty()
    });
    frames(&mut h, 3);
    assert!(!h.state().shell_view_shown("tests"), "hidden by default");
    assert_eq!(h.state().tests.reads, 0, "a hidden window reads nothing");
    assert!(h.state().available_views().contains("tests"));

    h.state_mut().show_view("tests");
    wait_until(&mut h, "the discovered tests", |app| {
        app.tests
            .projects
            .iter()
            .any(|p| p.nodes.iter().any(|n| n.item.label == "adds_two_numbers"))
    });
    frames(&mut h, 3);
    assert!(
        h.query_by_label_contains("adds_two_numbers, unknown")
            .is_some()
    );
    assert!(h.query_by_label_contains("adds_negative_numbers").is_some());
    assert!(h.query_by_label("Run All Tests").is_some());
    assert!(h.query_by_label("Continuous testing").is_some());
    assert!(h.query_by_label("Filter tests").is_some());
    assert!(
        h.state().ide.test_runs().is_empty(),
        "showing the window runs nothing"
    );
    assert_every_control_named(h.root().accesskit_node());

    h.state_mut().tests.filter = "negative".into();
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("adds_two_numbers").is_none());
    assert!(h.query_by_label_contains("adds_negative_numbers").is_some());
}

/// Run marks in the editor's gutter (NF-027): one per declared test, read
/// from the core's test registry; the mark's menu runs the test through
/// the core's at-cursor command after moving the caret to it.
#[test]
fn the_gutter_marks_tests_and_runs_one_from_its_menu() {
    use super::super::editor_host::RunMark;
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .file("src/lib.rs", LIB);
    let mut h = ws.open();
    wait_until(&mut h, "a project with a tests provider", |app| {
        !app.ide.test_projects().is_empty()
    });
    let doc = h
        .state_mut()
        .ide
        .open_file(&ws.root.join("src/lib.rs"))
        .unwrap();
    h.state_mut().show_document(doc);
    wait_until(&mut h, "the run marks", |app| {
        app.views
            .get(&doc)
            .is_some_and(|v| v.run_marks().len() >= 2)
    });
    let marks = h.state().views[&doc].run_marks();
    // `fn adds_two_numbers` is on line 8 (index 7), the other on 13 (12).
    let lines: Vec<usize> = marks.iter().map(|(l, _)| *l).collect();
    assert!(lines.contains(&7) && lines.contains(&12), "{marks:?}");
    assert!(
        marks.iter().all(|(_, m)| *m == RunMark::Run),
        "nothing has run: {marks:?}"
    );

    // The mark's menu: Run Test puts the caret on the test and runs it
    // through test.runAtCursor (refused until the folder is trusted).
    h.state_mut().test_menu = Some((
        super::super::ChangePopup {
            doc,
            line: 12,
            at: eframe::egui::pos2(40.0, 200.0),
        },
        0,
    ));
    frames(&mut h, 4);
    assert!(h.query_by_label("Debug Test").is_some());
    h.get_by_label("Run Test").click();
    frames(&mut h, 3);
    assert!(h.state().test_menu.is_none());
    let line = h
        .state()
        .ide
        .document(doc)
        .map(|d| d.text.char_to_line(d.selection.head));
    assert_eq!(line, Some(12), "the caret is on the test");
    let ran = !h.state().ide.test_runs().is_empty();
    let notices = super::kit::notices(h.state());
    let refused = notices.to_lowercase().contains("trust");
    assert!(
        ran || refused,
        "the command ran or was refused for trust:{notices}"
    );
}

/// P4-024: Find Affected Tests and the answer, each test with the basis
/// it was found on and a summary that says the list is not complete.
#[test]
fn the_tests_window_shows_affected_tests_with_their_basis() {
    use ide_core::test_explorer::AffectedState;
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .file("src/lib.rs", LIB);
    let mut h = ws.open();
    wait_until(&mut h, "the discovered tests", |app| {
        app.ide
            .test_projects()
            .iter()
            .any(|p| p.scanned && p.tests > 0)
    });
    h.state_mut().show_view("tests");
    frames(&mut h, 3);
    assert!(h.query_by_label("Find Affected Tests").is_some());
    let lib = ws.root.join("src/lib.rs");
    h.state_mut().ide.request_affected_tests(vec![lib]).unwrap();
    wait_until(&mut h, "the affected tests in the window", |app| {
        matches!(app.tests.affected, Some(AffectedState::Ready(_)))
    });
    frames(&mut h, 3);
    assert!(
        h.query_by_label_contains("likely affected by 1 changed file")
            .is_some()
    );
    assert!(h.query_by_label_contains("Not a complete list").is_some());
    assert!(h.query_by_label("Run Affected Tests").is_some());
    assert_every_control_named(h.root().accesskit_node());
}
