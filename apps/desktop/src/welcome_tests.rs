//! The welcome page (Phase 3 035): shown with no folder open; lists the
//! recent projects every window shares and opens one; New Project makes a
//! project from a file template at once, and from a tool template
//! (`cargo new`) only after the person accepts the exact preview; making
//! a project opens nothing by itself. Every control is named.

use egui_kittest::kittest::{NodeT, Queryable};
use ide_workbench::model::welcome::{Step, TemplateKind};

use super::super::Dialog;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

#[test]
fn the_welcome_page_lists_recent_projects_and_opens_one() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_empty();
    frames(&mut h, 3);
    assert!(h.state().ide.workspace().is_none());
    h.get_by_label("New Project…");
    h.get_by_label("Clone…");
    h.get_by_label("Open Folder…");
    h.get_by_label("Open Workspace…");
    assert!(
        h.query_by_label_contains("Projects you open are listed here")
            .is_some()
    );
    assert_every_control_named(h.root().accesskit_node());

    // Another window opened the project: the list is shared.
    h.state_mut().ide.remember_recent_project(&ws.root).unwrap();
    frames(&mut h, 3);
    h.get_by_label("Open project").click();
    wait_until(&mut h, "the project to open", |app| {
        app.ide.workspace().is_some_and(|w| w.root() == ws.root)
    });
}

/// The template whose kind is `kind` and whose provider is Rust's.
fn rust_template(
    h: &egui_kittest::Harness<'static, super::super::SoriteApp>,
    kind: TemplateKind,
) -> String {
    h.state()
        .ide
        .project_templates()
        .into_iter()
        .find(|t| t.template.kind == kind && t.id.contains("rust") && t.template.id == "binary")
        .map(|t| t.id)
        .expect("a Rust binary template")
}

fn form<'a>(
    h: &'a mut egui_kittest::Harness<'static, super::super::SoriteApp>,
) -> &'a mut ide_workbench::model::welcome::NewProject {
    match h.state_mut().dialog.as_mut() {
        Some(Dialog::NewProject(f)) => f,
        _ => panic!("the New Project dialog is not open"),
    }
}

#[test]
fn new_project_makes_a_file_template_at_once_and_opens_nothing() {
    let ws = Workspace::new();
    let parent = ws.root.clone();
    let mut h = ws.open_empty();
    frames(&mut h, 2);
    h.get_by_label("New Project…").click();
    frames(&mut h, 2);
    let id = rust_template(&h, TemplateKind::Files);
    {
        let f = form(&mut h);
        f.template = Some(id);
        f.name = "demo".into();
        f.parent = parent.display().to_string();
    }
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Create").click();
    wait_until(
        &mut h,
        "the project to be made",
        |app| matches!(&app.dialog, Some(Dialog::NewProject(f)) if matches!(f.step, Step::Created(_))),
    );
    assert!(parent.join("demo").join("Cargo.toml").is_file());
    assert!(
        h.state().ide.workspace().is_none(),
        "nothing opens by itself"
    );
    h.get_by_label("Open").click_accesskit();
    wait_until(&mut h, "the new project to open", |app| {
        app.ide
            .workspace()
            .is_some_and(|w| w.root().ends_with("demo"))
    });
    assert!(
        !h.state().ide.workspace().unwrap().trust().is_trusted(),
        "it opens untrusted"
    );
}

#[test]
fn a_tool_template_runs_only_the_previewed_command() {
    let ws = Workspace::new();
    let parent = ws.root.clone();
    let mut h = ws.open_empty();
    frames(&mut h, 2);
    h.state_mut().open_new_project();
    frames(&mut h, 2);
    let id = rust_template(&h, TemplateKind::Tool);
    {
        let f = form(&mut h);
        f.template = Some(id);
        f.name = "tooled".into();
        f.parent = parent.display().to_string();
    }
    frames(&mut h, 2);
    h.get_by_label("Review…").click();
    frames(&mut h, 8);
    // The review: the program, its arguments and where it runs; nothing
    // has run yet.
    assert!(
        matches!(form(&mut h).step, Step::Review(_)),
        "{:?}",
        form(&mut h).error
    );
    h.get_by_label("Program");
    h.get_by_label("Arguments");
    h.get_by_label("Creates");
    assert!(!parent.join("tooled").exists());
    assert!(h.state().ide.project_generator_runs().is_empty());
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Run").click();
    wait_until(
        &mut h,
        "the tool to finish",
        |app| matches!(&app.dialog, Some(Dialog::NewProject(f)) if matches!(f.step, Step::Created(_)) || f.error.is_some()),
    );
    let f = form(&mut h);
    assert_eq!(f.error, None, "{}", f.output);
    assert!(parent.join("tooled").join("Cargo.toml").is_file());
    assert!(
        h.state().ide.workspace().is_none(),
        "nothing opens by itself"
    );
}
