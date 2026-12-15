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
