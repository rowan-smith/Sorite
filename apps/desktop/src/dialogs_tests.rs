//! NF-024: one dialog at a time. A question raised by an event (here a
//! save that found the file changed on disk) does not replace the dialog
//! the person is using: it waits and shows when that one closes.

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::Dialog;
use super::kit::{Workspace, assert_every_control_named, frames, press, type_text, wait_until};

#[test]
fn a_save_conflict_waits_for_the_open_dialog() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    type_text(&mut h, "// edited\n");
    frames(&mut h, 2);
    // Another program changes the file.
    std::fs::write(ws.path("src/main.rs"), "fn main() { changed(); }\n").unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.settings", &ctx);
    frames(&mut h, 3);
    h.state_mut().run_command("file.save", &ctx);
    wait_until(&mut h, "the conflict to wait", |app| app.waiting.len() == 1);
    assert!(
        matches!(h.state().dialog, Some(Dialog::Settings(_))),
        "the open dialog is kept"
    );
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 3);
    assert!(
        matches!(h.state().dialog, Some(Dialog::SaveConflict { .. })),
        "the conflict shows once the dialog closed"
    );
    assert!(h.state().waiting.is_empty());
    assert!(h.query_by_label("Reload (discard mine)").is_some());
}

/// Compare with Saved (palette and tab menu) opens a comparison tab with
/// the core's hunks, file on disk against the editor's text, also outside
/// any repository (NF-028: both frontends use the core's diff).
#[test]
fn compare_with_saved_shows_the_cores_hunks_against_the_file_on_disk() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    type_text(&mut h, "// mine\n");
    frames(&mut h, 2);
    let ctx = h.ctx.clone();
    h.state_mut().run_command("file.compareWithSaved", &ctx);
    wait_until(&mut h, "the comparison", |app| {
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some_and(|id| {
                matches!(
                    app.ide.vcs_comparison(id),
                    Some(ide_core::vcs::diff::ComparisonState::Ready(v))
                        if v.diff.as_ref().is_some_and(|d| d.hunks.len() == 1)
                            && matches!(v.left.side, ide_core::vcs::diff::DiffSide::Disk)
                            && matches!(v.right.side, ide_core::vcs::diff::DiffSide::Buffer)
                )
            })
    });
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none(), "a tab, not the old dialog");
    assert_every_control_named(h.root().accesskit_node());
}

/// Compare with Clipboard (P4-023): the clipboard's text against the
/// editor's, with Ignore Whitespace on the comparison bar; with nothing on
/// the clipboard it says so and opens nothing.
#[test]
fn compare_with_clipboard_and_ignore_whitespace() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {\n    run();\n}\n");
    let mut h = ws.open_file("src/main.rs");
    frames(&mut h, 2);
    let doc = h.state().active().unwrap();
    h.state_mut()
        .open_clipboard_comparison(doc, Some(String::new()));
    frames(&mut h, 2);
    assert!(super::kit::notices(h.state()).contains("holds no text"));
    assert!(
        h.state()
            .shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_none()
    );

    let copied = "fn main() {\n\trun( );\n}\n".to_owned();
    h.state_mut().open_clipboard_comparison(doc, Some(copied));
    let hunks = |app: &super::super::SoriteApp| {
        let id = app.shell.active_tab().and_then(|t| t.comparison())?;
        match app.ide.vcs_comparison(id) {
            Some(ide_core::vcs::diff::ComparisonState::Ready(v))
                if matches!(v.left.side, ide_core::vcs::diff::DiffSide::Clipboard(_)) =>
            {
                Some((v.diff.as_ref()?.hunks.len(), v.ignore_whitespace))
            }
            _ => None,
        }
    };
    wait_until(&mut h, "the clipboard comparison", |app| {
        hunks(app) == Some((1, false))
    });
    frames(&mut h, 2);
    h.get_by_label("Ignore Whitespace").click();
    wait_until(&mut h, "whitespace ignored", |app| {
        hunks(app) == Some((0, true))
    });
    assert_every_control_named(h.root().accesskit_node());
}

/// A confirmation answers Cancel by default: Enter on a fresh dialog
/// takes the safe answer, here "Stay restricted".
#[test]
fn enter_on_a_fresh_confirmation_takes_the_safe_answer() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().ide.set_workspace_trust(false).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("workspace.trust", &ctx);
    frames(&mut h, 3);
    assert!(matches!(h.state().dialog, Some(Dialog::ConfirmTrust)));
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none(), "Enter answered the dialog");
    assert!(
        !h.state()
            .ide
            .workspace()
            .is_some_and(|w| w.trust().is_trusted()),
        "and the answer was the safe one"
    );
}

/// A file changed on disk under unsaved changes: the banner offers
/// Reload, which asks first (Enter keeps the buffer), then reloads.
#[test]
fn an_external_change_is_shown_and_reloading_asks_first() {
    use ide_core::documents::DiskState;
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    type_text(&mut h, "// mine\n");
    frames(&mut h, 2);
    std::fs::write(ws.path("src/main.rs"), "fn other() {}\n").unwrap();
    h.state_mut().ide.check_external_changes_async();
    wait_until(&mut h, "the change to be seen", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.disk_state == DiskState::ModifiedOnDisk)
    });
    frames(&mut h, 2);
    assert!(
        h.query_by_label("This file changed on disk and you have unsaved changes.")
            .is_some()
    );
    h.get_by_label("Reload from disk…").click();
    frames(&mut h, 3);
    assert!(matches!(h.state().dialog, Some(Dialog::ConfirmReload(_))));
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 3);
    let text = |h: &egui_kittest::Harness<'static, super::super::SoriteApp>| {
        let app = h.state();
        app.active()
            .and_then(|d| app.ide.document(d))
            .map(|d| d.text.text())
            .unwrap_or_default()
    };
    assert!(h.state().dialog.is_none());
    assert!(text(&h).contains("// mine"), "Cancel kept the buffer");
    h.get_by_label("Reload from disk…").click();
    frames(&mut h, 3);
    h.get_by_label("Reload and discard mine").click();
    // The reload reads the disk in the background.
    wait_until(&mut h, "the reload", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.text.text() == "fn other() {}\n")
    });
}

/// Closing a tab with unsaved changes asks; Enter keeps it open.
#[test]
fn closing_an_unsaved_tab_asks_and_cancel_keeps_it() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    type_text(&mut h, "// mine\n");
    frames(&mut h, 2);
    press(&mut h, Modifiers::COMMAND, Key::W);
    frames(&mut h, 3);
    assert!(matches!(h.state().dialog, Some(Dialog::ConfirmClose(_))));
    assert!(h.query_by_label("Discard changes").is_some());
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(h.state().active().is_some(), "the tab stays open");
    press(&mut h, Modifiers::COMMAND, Key::W);
    frames(&mut h, 3);
    h.get_by_label("Discard changes").click();
    frames(&mut h, 3);
    assert!(h.state().active().is_none(), "discarded and closed");
}

/// Invalidate Caches (P4-003): asks first; Cancel keeps the index store,
/// the confirming button deletes it and reports in a notification.
#[test]
fn invalidate_caches_asks_then_clears_the_index_store() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().ide.request_index_store();
    wait_until(&mut h, "the store to open", |app| {
        app.ide.index_store().is_some()
    });
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.invalidateCaches", &ctx);
    frames(&mut h, 3);
    assert!(matches!(
        h.state().dialog,
        Some(Dialog::ConfirmInvalidateCaches)
    ));
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Cancel").click();
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(h.state().ide.index_store_exists(), "Cancel keeps it");

    h.state_mut().run_command("app.invalidateCaches", &ctx);
    frames(&mut h, 3);
    h.get_by_label("Invalidate and Rebuild").click();
    frames(&mut h, 2);
    // The symbol index (on by default) opens a fresh store as soon as the
    // clear finishes, so the notification is what tells it was cleared.
    wait_until(&mut h, "the store to be cleared", |app| {
        app.ide
            .notifications_since(0)
            .changed
            .iter()
            .any(|n| n.title == "Invalidate caches" && n.text.starts_with("Cleared "))
    });
}

/// Evaluate Project Model (P4-008): the provider's consent text first;
/// Cancel runs nothing, Evaluate starts the evaluation in the trusted
/// folder and the project view shows its state.
#[test]
fn evaluate_project_model_asks_with_the_consent_text_first() {
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open_file("src/main.rs");
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().ide.request_projects().unwrap();
    wait_until(&mut h, "the project", |app| {
        !app.ide.project_model().projects.is_empty()
    });
    let id = h.state().ide.project_model().projects[0].id().to_owned();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("project.evaluateModel", &ctx);
    frames(&mut h, 3);
    assert!(matches!(
        &h.state().dialog,
        Some(Dialog::ConfirmEvaluateProject { consent, .. }) if consent.contains("cargo metadata")
    ));
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Cancel").click();
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert_eq!(
        h.state().ide.project_evaluation(&id),
        ide_core::project_model::EvaluationStatus::None,
        "Cancel runs nothing"
    );
    h.state_mut().run_command("project.evaluateModel", &ctx);
    frames(&mut h, 3);
    h.get_by_label("Evaluate").click();
    frames(&mut h, 3);
    assert_ne!(
        h.state().ide.project_evaluation(&id),
        ide_core::project_model::EvaluationStatus::None
    );
}

/// P4-040: the report opens as a text to read and copy. Nothing is unsaved
/// by it, so closing it asks nothing.
#[test]
fn a_problem_report_opens_to_be_read_and_closes_without_a_question() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    let ctx = h.ctx.clone();
    h.state_mut().run_command("app.createProblemReport", &ctx);
    frames(&mut h, 3);
    let id = h.state().active().expect("the report is shown");
    let text = h.state().ide.document(id).unwrap().text.text();
    assert!(text.starts_with("# Sorite problem report"), "{text}");
    assert!(!text.contains(ws.root.to_str().unwrap()), "{text}");
    h.state_mut()
        .run_command(ide_core::commands::ids::CLOSE, &ctx);
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(h.state().ide.document(id).is_none());
}
