//! The Profiler tool window (Phase 3 031): reads nothing while hidden;
//! shown, an imported capture lists with its summary, its hotspots and
//! flame graph show, and every control is named.

use egui_kittest::kittest::{NodeT, Queryable};

use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

#[test]
fn the_profiler_window_shows_an_imported_capture() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .file(
            "capture.folded",
            "main;parse;lex 30\nmain;parse 10\nmain;render 60\n",
        );
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 3);
    assert!(!h.state().shell_view_shown("profiler"), "hidden by default");
    assert_eq!(h.state().profiler.reads, 0, "a hidden window reads nothing");

    let capture = ws.path("capture.folded");
    h.state_mut().ide.import_profile(&capture).unwrap();
    h.state_mut().show_view("profiler");
    wait_until(&mut h, "the capture read and selected", |app| {
        app.profiler.selected.is_some()
    });
    frames(&mut h, 3);
    assert!(h.query_by_label("Profile Selected Configuration").is_some());
    assert!(h.query_by_label_contains("render, self 60.0%").is_some());
    assert!(h.query_by_label_contains("lex, self 30.0%").is_some());
    assert_every_control_named(h.root().accesskit_node());

    h.query_by_label("Flame Graph").unwrap().click();
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("Flame graph").is_some());
    let s = h.state().profiler.selected.clone().unwrap();
    assert_eq!(s.profile.total(), 100);
    assert!(!s.flame.is_empty());
    assert_every_control_named(h.root().accesskit_node());
}
