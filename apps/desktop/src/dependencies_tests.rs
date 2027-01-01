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

/// P4E-041: the note at the end of a manifest's line, the popup with what
/// is known, and a question that is only planned.
#[test]
fn the_version_lens_says_what_is_used_and_asks_only_through_a_plan() {
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"sums\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .file(
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.203\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"sums\"\nversion = \"0.1.0\"\ndependencies = [\n \"serde\",\n]\n",
        )
        .file("src/lib.rs", "");
    let mut h = ws.open_file("Cargo.toml");
    let ctx = h.ctx.clone();
    h.state_mut().run_command("dependencies.atCaret", &ctx);
    frames(&mut h, 2);
    assert!(h.state().requirement.is_none(), "off: only a notice");
    h.state_mut()
        .ide
        .set_extension_enabled("sorite.dependency-version-lens", true)
        .unwrap();
    wait_until(&mut h, "a project with a dependencies provider", |app| {
        !app.ide.dependency_projects().is_empty()
    });
    let doc = h.state().active().unwrap();
    let caret = |h: &mut egui_kittest::Harness<'static, super::SoriteApp>, needle: &str| {
        let app = h.state_mut();
        let text = app.ide.document(doc).unwrap().text.text();
        let at = text[..text.find(needle).unwrap()].chars().count();
        app.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
        app.views.entry(doc).or_default().request_focus = true;
    };
    caret(&mut h, "serde");
    wait_until(&mut h, "the requirement", |app| {
        !app.ide.requirements_on(doc, 6..7).is_empty()
    });
    h.state_mut().run_command("dependencies.atCaret", &ctx);
    frames(&mut h, 4);
    h.get_by_label("In use: 1.0.203, from the lockfile.");
    h.get_by_label("Newer versions have not been asked for.");
    assert!(h.get_by_label("Check for Newer Versions…").is_focused());
    assert_every_control_named(h.root().accesskit_node());

    // The entry in the lockfile, and back.
    h.get_by_label("Show in Lockfile").click();
    wait_until(&mut h, "the lockfile", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with("Cargo.lock"))
    });
    h.state_mut().show_document(doc);
    caret(&mut h, "serde");
    frames(&mut h, 3);
    h.state_mut().run_command("dependencies.atCaret", &ctx);
    frames(&mut h, 4);
    h.get_by_label("Check for Newer Versions…").click();
    wait_until(&mut h, "a plan", |app| {
        !app.dependencies.plans.is_empty() || app.dependencies.error.is_some()
    });
    let d = &h.state().dependencies;
    assert_eq!(d.error, None);
    assert!(d.plans[0].network && d.runs.is_empty(), "nothing ran yet");
    assert!(h.state().requirement.is_none());

    // A line without a dependency has none.
    h.state_mut().show_document(doc);
    caret(&mut h, "edition");
    h.state_mut().run_command("dependencies.atCaret", &ctx);
    frames(&mut h, 2);
    assert!(h.state().requirement.is_none());
}
