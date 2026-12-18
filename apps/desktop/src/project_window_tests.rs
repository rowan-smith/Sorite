//! UI-007: the project tool window through the real application: its
//! header toolbar, the three views, the choice kept per workspace, Follow
//! Active File and Open Files from the tabs.

use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_workbench::model::explorer::View;

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

fn workspace() -> Workspace {
    Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .file("src/main.rs", "fn main() {}\n")
        .file("src/util/mod.rs", "\n")
        .file("notes.md", "# Notes\n")
}

fn opened(ws: &Workspace) -> Harness<'static, SoriteApp> {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    wait_for_row(&mut h, "Cargo.toml");
    h
}

fn wait_for_row(h: &mut Harness<'static, SoriteApp>, name: &str) {
    let deadline = std::time::Instant::now() + super::kit::WAIT;
    while h.query_by_role_and_label(Role::TreeItem, name).is_none() {
        assert!(std::time::Instant::now() < deadline, "no row {name}");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn pressed(h: &Harness<'static, SoriteApp>, name: &str) -> bool {
    h.get_by_role_and_label(Role::Button, name)
        .accesskit_node()
        .data()
        .toggled()
        == Some(Toggled::True)
        || h.get_by_role_and_label(Role::Button, name)
            .accesskit_node()
            .is_selected()
            == Some(true)
}

/// The focused view is the default: the project the Rust provider found,
/// named with its language, then its files; the toolbar's buttons are
/// named and show which view and whether following is on.
#[test]
fn the_focused_view_shows_the_project_and_the_toolbar_its_state() {
    let ws = workspace();
    let mut h = opened(&ws);
    assert_every_control_named(h.root().accesskit_node());
    // The files are listed before project discovery names the project:
    // wait for the project row (it raced on a loaded CI runner).
    let is_project = |l: &str| l.starts_with("project, rust · ");
    let deadline = std::time::Instant::now() + super::kit::WAIT;
    while !h
        .query_all_by_role(Role::TreeItem)
        .any(|n| n.accesskit_node().label().is_some_and(|l| is_project(&l)))
    {
        assert!(std::time::Instant::now() < deadline, "the project row");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let project = h
        .query_all_by_role(Role::TreeItem)
        .find(|n| n.accesskit_node().label().is_some_and(|l| is_project(&l)))
        .expect("the project row");
    assert_eq!(project.accesskit_node().data().is_expanded(), Some(true));
    assert!(pressed(&h, "Project View"));
    assert!(!pressed(&h, "All Files View"));
    assert!(
        pressed(&h, "Follow Active File"),
        "following is on by default"
    );
    // Collapse the project from its row; the files go.
    h.query_all_by_role(Role::TreeItem)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with("project, rust · "))
        })
        .unwrap()
        .click();
    frames(&mut h, 2);
    assert!(
        h.query_by_role_and_label(Role::TreeItem, "Cargo.toml")
            .is_none()
    );
}

/// The view and Follow Active File are stored in the workspace's layout
/// and come back when it opens again.
#[test]
fn the_view_choice_is_kept_per_workspace() {
    let ws = workspace();
    {
        let mut h = opened(&ws);
        h.get_by_role_and_label(Role::Button, "Open Files View")
            .click();
        frames(&mut h, 2);
        h.get_by_role_and_label(Role::Button, "Follow Active File")
            .click();
        frames(&mut h, 3);
        assert_eq!(h.state().explorer.view(), View::Open);
        assert!(!h.state().explorer.follow);
    }
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 2);
    assert_eq!(h.state().explorer.view(), View::Open);
    assert!(!h.state().explorer.follow);
    assert!(pressed(&h, "Open Files View"));
    assert!(!pressed(&h, "Follow Active File"));
}

/// Opening a file selects it in the tree, opening only the folders above
/// it; Open Files lists the tab and closes it from its row.
#[test]
fn follow_selects_the_active_file_and_open_files_lists_the_tabs() {
    let ws = workspace();
    let mut h = opened(&ws);
    let file = ws.path("src/util/mod.rs");
    h.state_mut().open_file(&file);
    wait_for_row(&mut h, "mod.rs");
    let row = h.get_by_role_and_label(Role::TreeItem, "mod.rs");
    assert_eq!(row.accesskit_node().is_selected(), Some(true));
    assert_eq!(
        h.get_by_role_and_label(Role::TreeItem, "src")
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(true)
    );
    // Keyboard focus stayed with the editor.
    assert!(!row.is_focused());
    // Open Files: the tab, by project.
    h.get_by_role_and_label(Role::Button, "Open Files View")
        .click();
    frames(&mut h, 3);
    h.get_by_role_and_label(Role::TreeItem, "project, project");
    h.get_by_role_and_label(Role::TreeItem, "mod.rs, src/util");
    // The row's close button (the tab has one of the same name).
    h.query_all_by_role_and_label(Role::Button, "Close mod.rs")
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap()
        .click();
    frames(&mut h, 3);
    assert!(
        h.state()
            .shell
            .groups
            .groups
            .iter()
            .all(|g| g.tabs.is_empty())
    );
    assert!(
        h.query_by_role_and_label(Role::TreeItem, "mod.rs, src/util")
            .is_none()
    );
}

/// The editor's breadcrumbs name the file's places; choosing a folder
/// shows it in the Project tool window. Tabs are the strip's height and
/// mark unsaved changes in their name.
#[test]
fn breadcrumbs_reveal_places_and_tabs_mark_changes() {
    let ws = workspace();
    let mut h = opened(&ws);
    let file = ws.path("src/util/mod.rs");
    h.state_mut().open_file(&file);
    let deadline = std::time::Instant::now() + super::kit::WAIT;
    while h.query_by_role_and_label(Role::Link, "mod.rs").is_none() {
        assert!(std::time::Instant::now() < deadline, "no breadcrumbs");
        h.step();
    }
    for place in ["project", "src", "util", "mod.rs"] {
        h.get_by_role_and_label(Role::Link, place);
    }
    // Collapse everything, then choose `util` in the breadcrumbs.
    h.state_mut().explorer.collapse_all();
    frames(&mut h, 2);
    assert!(h.query_by_role_and_label(Role::TreeItem, "util").is_none());
    h.get_by_role_and_label(Role::Link, "util").click();
    wait_for_row(&mut h, "util");
    assert!(h.get_by_role_and_label(Role::TreeItem, "util").is_focused());
    let tab = h.get_by_role_and_label(Role::Tab, "mod.rs");
    assert_eq!(
        tab.rect().height(),
        ide_workbench::model::tokens::sorite_dark()
            .sizes
            .editor_tabs
    );
    // An unsaved change is in the tab's name.
    h.get_by_label("Editor: mod.rs").click();
    frames(&mut h, 2);
    h.get_by_label("Editor: mod.rs").type_text("x");
    frames(&mut h, 3);
    assert!(
        h.state().ide.documents().any(|d| d.is_dirty()),
        "the text reached the editor"
    );
    h.get_by_role_and_label(Role::Tab, "mod.rs, modified");
}
