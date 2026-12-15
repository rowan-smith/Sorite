//! The Dependencies tool window (Phase 3 028 and 029): offered where a
//! project has a dependencies provider; shown, it reads the graph from the
//! files (no process runs), unfolds it on request, and an operation is a
//! plan that runs nothing until the person gives the consent it asks for.

use egui_kittest::kittest::{NodeT, Queryable};

use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

#[test]
fn the_dependencies_window_reads_the_graph_and_plans_before_running() {
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .file("src/lib.rs", "pub fn add(a: i32, b: i32) -> i32 { a + b }\n");
    let mut h = ws.open();
    wait_until(&mut h, "a project with a dependencies provider", |app| {
        !app.ide.dependency_projects().is_empty()
    });
    frames(&mut h, 3);
    assert!(
        !h.state().shell_view_shown("dependencies"),
        "hidden by default"
    );
    assert_eq!(
        h.state().dependencies.reads,
        0,
        "a hidden window reads nothing"
    );

    h.state_mut().show_view("dependencies");
    wait_until(&mut h, "the graph read from the files", |app| {
        app.dependencies.graph.is_some()
    });
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("sums 0.1.0").is_some());
    h.state_mut().dependencies.toggle(vec![0]);
    frames(&mut h, 3);
    let serde = h
        .state()
        .dependencies
        .rows()
        .into_iter()
        .find(|r| r.path.len() == 2)
        .expect("serde under the project");
    assert!(h.query_by_label_contains("serde").is_some());
    h.state_mut().dependencies.selected = Some(serde.path);
    frames(&mut h, 3);
    assert!(h.query_by_label("Update").is_some());
    assert!(h.query_by_label("Remove").is_some());
    assert_every_control_named(h.root().accesskit_node());

    h.query_by_label("Restore Packages").unwrap().click();
    wait_until(&mut h, "a restore plan", |app| {
        !app.dependencies.plans.is_empty() || app.dependencies.error.is_some()
    });
    frames(&mut h, 3);
    let d = &h.state().dependencies;
    assert_eq!(d.error, None);
    let plan = d.plans[0].clone();
    assert!(plan.network, "a restore reaches the registry");
    assert!(d.runs.is_empty(), "planning runs nothing");
    assert!(
        h.query_by_label(&format!("Run {}", plan.label))
            .unwrap()
            .accesskit_node()
            .is_disabled(),
        "Run waits for consent to reach the network"
    );
    h.query_by_label("Discard").unwrap().click();
    wait_until(&mut h, "the plan discarded", |app| {
        app.dependencies.plans.is_empty()
    });
}
