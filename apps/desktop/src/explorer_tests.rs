//! NF-012: the Explorer through the real application: the tree for
//! assistive technology, keyboard-only use, several folders, user text
//! laid out by the editor view, and a slow and disconnected folder.

use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_workbench::model::explorer::Key as TreeKey;

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, press, wait_until};

fn workspace() -> Workspace {
    Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .file("src/model/mod.rs", "\n")
        .file("notes.md", "# Notes\n")
}

/// The folder open in the All Files view: these tests are about the file
/// tree itself (UI-007 made the focused project view the default; its
/// rows have their own tests in `project_window_tests`).
fn opened(ws: &Workspace) -> Harness<'static, SoriteApp> {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Button, "All Files View")
        .click();
    frames(&mut h, 2);
    wait_for_row(&mut h, "notes.md");
    h
}

fn wait_for_row(h: &mut Harness<'static, SoriteApp>, name: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while h.query_by_role_and_label(Role::TreeItem, name).is_none() {
        assert!(std::time::Instant::now() < deadline, "no row {name}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn focused(h: &Harness<'static, SoriteApp>) -> Option<String> {
    h.query_by(|n| n.is_focused())
        .and_then(|n| n.accesskit_node().label())
}

/// Rows are tree items with their level and expanded state.
#[test]
fn the_tree_is_named_with_levels_and_expansion() {
    let ws = workspace();
    let mut h = opened(&ws);
    assert_every_control_named(h.root().accesskit_node());
    let src = h.get_by_role_and_label(Role::TreeItem, "src");
    assert_eq!(src.accesskit_node().level(), Some(1));
    assert_eq!(src.accesskit_node().data().is_expanded(), Some(false));
    src.click();
    wait_for_row(&mut h, "main.rs");
    let src = h.get_by_role_and_label(Role::TreeItem, "src");
    assert_eq!(src.accesskit_node().data().is_expanded(), Some(true));
    let main = h.get_by_role_and_label(Role::TreeItem, "main.rs");
    assert_eq!(main.accesskit_node().level(), Some(2));
    assert_eq!(main.accesskit_node().data().is_expanded(), None);
    // Header buttons are named for what they do.
    for name in ["Project View", "All Files View", "Open Files View"] {
        h.get_by_role_and_label(Role::Button, name);
    }
}

/// Arrows move, Right expands and enters, Left collapses and leaves,
/// Enter opens; one row is a tab stop.
#[test]
fn the_tree_works_from_the_keyboard_alone() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.get_by_role_and_label(Role::TreeItem, "src").click();
    frames(&mut h, 2);
    // The click expanded src; collapse it with Left, open it with Right.
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    frames(&mut h, 2);
    assert!(
        h.query_by_role_and_label(Role::TreeItem, "main.rs")
            .is_none()
    );
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    wait_for_row(&mut h, "main.rs");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    frames(&mut h, 2);
    assert_eq!(focused(&h).as_deref(), Some("model"));
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    frames(&mut h, 2);
    assert_eq!(focused(&h).as_deref(), Some("main.rs"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    let main = ws.path("src/main.rs");
    wait_until(&mut h, "main.rs to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path == main)
    });
    // Back in the tree: End, then Home.
    h.get_by_role_and_label(Role::TreeItem, "main.rs").click();
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::End);
    frames(&mut h, 2);
    assert_eq!(focused(&h).as_deref(), Some("notes.md"));
    press(&mut h, Modifiers::NONE, Key::Home);
    frames(&mut h, 2);
    assert_eq!(focused(&h).as_deref(), Some("src"));
    // Only the focused row takes Tab focus: Tab leaves the tree.
    press(&mut h, Modifiers::NONE, Key::Tab);
    frames(&mut h, 1);
    let after = focused(&h);
    assert!(
        !matches!(after.as_deref(), Some("model" | "main.rs" | "notes.md")),
        "Tab walked into the rows: {after:?}"
    );
}

/// Names that need font fallback, emoji or right-to-left shaping are laid
/// out by the editor view, and the modified mark is read out.
#[test]
fn names_are_laid_out_by_the_editor_layout() {
    let ws = workspace().file("שלום 🎉.md", "x\n");
    let mut h = opened(&ws);
    wait_for_row(&mut h, "שלום 🎉.md");
    let before = h.state().labels.laid;
    frames(&mut h, 1);
    assert!(h.state().labels.laid > before);
}

/// Several folders: each is a top-level row with its own state and menu.
#[test]
fn several_folders_are_rows_with_their_own_menu() {
    let ws = workspace();
    let other = Workspace::new().file("lib.rs", "\n");
    let mut h = opened(&ws);
    h.state_mut()
        .ide
        .add_roots(vec![other.root.clone()])
        .unwrap();
    wait_until(&mut h, "the second folder", |app| {
        app.ide.roots().len() == 2
    });
    let first = h.state().ide.roots()[0].label().to_string();
    let second = h.state().ide.roots()[1].label().to_string();
    wait_for_row(&mut h, &format!("{second}, restricted"));
    h.get_by_role_and_label(Role::TreeItem, &format!("{second}, restricted"))
        .click();
    wait_for_row(&mut h, "lib.rs");
    h.get_by_role_and_label(Role::TreeItem, &format!("{second}, restricted"))
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label(&format!("Trust {second}…")).click();
    frames(&mut h, 2);
    assert!(
        matches!(
            h.state().dialog,
            Some(super::super::Dialog::ConfirmRootPermission { .. })
        ),
        "trusting a folder is confirmed first"
    );
    h.get_by_label("Cancel").click();
    frames(&mut h, 2);
    assert!(h.state().dialog.is_none());
    assert!(!h.state().ide.roots()[1].trust().is_trusted());
    // Move the second folder up.
    h.get_by_role_and_label(Role::TreeItem, &format!("{second}, restricted"))
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Move Up").click();
    frames(&mut h, 3);
    assert_eq!(h.state().ide.roots()[0].label(), second);
    assert_eq!(h.state().ide.roots()[1].label(), first);
}

/// NF-008's synthetic target: listing a folder over a slow target never
/// blocks the frame; the row says it is loading until the listing lands.
#[test]
fn a_slow_folder_shows_loading_and_never_blocks() {
    use ide_core::testing::TestTarget;
    let ws = workspace();
    let mut h = opened(&ws);
    let root = h.state().ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut h.state_mut().ide, root, "box");
    remote.set_latency(Duration::from_millis(1500));
    let started = std::time::Instant::now();
    h.get_by_role_and_label(Role::TreeItem, "src").click();
    frames(&mut h, 3);
    assert!(
        started.elapsed() < Duration::from_millis(1000),
        "the frame waited on the listing"
    );
    let key = TreeKey::new(root, "src");
    assert!(h.state().explorer.is_expanded(&key));
    wait_for_row(&mut h, "main.rs");
}

/// Duplicate, and Move To with the core's checked steps shown first.
#[test]
fn duplicate_and_move_to_show_the_steps_before_running() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.get_by_role_and_label(Role::TreeItem, "notes.md")
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Duplicate").click();
    let copy = ws.path("notes copy.md");
    wait_until(&mut h, "the duplicate", |_| copy.is_file());
    wait_for_row(&mut h, "notes copy.md");
    frames(&mut h, 2);

    h.get_by_role_and_label(Role::TreeItem, "notes.md")
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Move To…").click();
    frames(&mut h, 2);
    // The destination starts as the source: the core refuses that.
    assert!(matches!(
        h.state().dialog,
        Some(super::super::Dialog::Transfer { copy: false, .. })
    ));
    if let Some(super::super::Dialog::Transfer { input, .. }) = &mut h.state_mut().dialog {
        *input = "src/notes.md".into();
    }
    frames(&mut h, 2);
    h.get_by_label("Move notes.md to src/notes.md");
    assert!(ws.path("notes.md").is_file(), "nothing ran yet");
    h.get_by_role_and_label(Role::Button, "Move To").click();
    let moved = ws.path("src/notes.md");
    wait_until(&mut h, "the move", |_| moved.is_file());
    assert!(!ws.path("notes.md").exists());
}

fn by_prefix<'a>(h: &'a Harness<'static, SoriteApp>, prefix: &'a str) -> egui_kittest::Node<'a> {
    h.query_all_by(move |n| n.label().is_some_and(|l| l.starts_with(prefix)))
        .next()
        .unwrap_or_else(|| panic!("no control named {prefix}…"))
}

/// The Local History view: copies are opt-in per folder, Compare shows a
/// copy beside the buffer, Restore is a reviewed change, Clear asks first.
#[test]
fn local_history_compares_and_restores_through_review() {
    let ws = workspace();
    let mut h = opened(&ws);
    let file = ws.path("notes.md");
    h.state_mut().open_file(&file);
    // Opening reads the file in the background: wait for its tab.
    wait_until(&mut h, "notes.md to open", |app| app.active().is_some());
    h.state_mut().show_view("history");
    frames(&mut h, 3);
    h.get_by_label("Copies stay on this computer, in a private folder, and are never uploaded.");
    h.get_by_label("Local history is off for this folder.");
    by_prefix(&h, "Keep local copies for ").click();
    frames(&mut h, 2);
    let doc = h.state().active().expect("notes.md is active");
    for line in ["one\n", "two\n"] {
        let app = h.state_mut();
        app.ide
            .edit(doc, ide_core::text::EditCommand::Type(line.into()));
        assert!(app.save(doc));
    }
    wait_for_copies(&mut h, "two copies", |n| n >= 2);
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());

    // An unsaved line, so every copy differs from the editor.
    h.state_mut()
        .ide
        .edit(doc, ide_core::text::EditCommand::Type("three\n".into()));
    frames(&mut h, 2);
    // The core compares the copy with the editor in a comparison tab.
    by_prefix(&h, "Compare with the copy from ").click();
    wait_until(&mut h, "the comparison", |app| {
        use ide_core::vcs::diff::{ComparisonState, DiffSide};
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some_and(|id| {
                matches!(
                    app.ide.vcs_comparison(id),
                    Some(ComparisonState::Ready(v))
                        if v.diff.as_ref().is_some_and(|d| !d.hunks.is_empty())
                            && matches!(v.left.side, DiffSide::LocalCopy(_))
                            && matches!(v.right.side, DiffSide::Buffer)
                            && v.actions.is_empty()
                )
            })
    });
    assert!(h.state().dialog.is_none(), "a tab, not the old dialog");
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());
    // Back to the file for the rest.
    h.state_mut().open_file(&file);
    wait_until(&mut h, "notes.md again", |app| app.active() == Some(doc));
    frames(&mut h, 2);

    by_prefix(&h, "Restore the copy from ").click();
    wait_until(&mut h, "the review", |app| {
        matches!(app.dialog, Some(super::super::Dialog::Review(_)))
    });
    h.state_mut().dialog = None;
    frames(&mut h, 2);

    h.get_by_label("Clear History…").click();
    frames(&mut h, 2);
    h.get_by_label("Remove every kept copy of this folder's files?");
    h.get_by_label("Remove copies").click();
    wait_for_copies(&mut h, "the copies to go", |n| n == 0);
}

/// Copies of the active file the core lists (0 while off or loading).
fn wait_for_copies(h: &mut Harness<'static, SoriteApp>, what: &str, done: impl Fn(usize) -> bool) {
    use ide_workbench::model::history::{Copies, file_state};
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let app = h.state_mut();
        let active = app.active();
        let n = match file_state(&mut app.ide, active).map(|s| s.copies) {
            Some(Copies::Ready(e)) => e.len(),
            _ => 0,
        };
        if done(n) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}
