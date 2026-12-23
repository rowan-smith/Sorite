//! The Profiler tool window (Phase 3 031): reads nothing while hidden;
//! shown, an imported capture lists with its summary, its hotspots and
//! flame graph show, and every control is named.

use egui_kittest::kittest::{NodeT, Queryable};

use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

#[test]
fn the_profiler_window_shows_an_imported_capture() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n").file(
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

/// P4-025: an allocation profile shows its bytes, its threads and its
/// timeline, and a profile is kept under a typed name.
#[test]
fn the_profiler_window_shows_threads_the_timeline_and_keeps_a_profile() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n").file(
        "alloc.json",
        r#"{"recording": {"events": [
          {"type": "jdk.ObjectAllocationSample", "values": {"startTime": "2026-12-23T08:00:00Z",
            "eventThread": {"javaName": "main"}, "objectClass": {"name": "[B"}, "weight": 3145728,
            "stackTrace": {"truncated": false, "frames": [{"method": {"type": {"name": "Alloc"}, "name": "fill"}, "lineNumber": 5}]}}},
          {"type": "jdk.ObjectAllocationSample", "values": {"startTime": "2026-12-23T08:00:00.5Z",
            "eventThread": {"javaName": "worker"}, "objectClass": {"name": "java/lang/String"}, "weight": 1048576,
            "stackTrace": {"truncated": false, "frames": [{"method": {"type": {"name": "Alloc"}, "name": "names"}, "lineNumber": 9}]}}},
          {"type": "jdk.GarbageCollection", "values": {"startTime": "2026-12-23T08:00:01Z", "duration": "PT0.004S",
            "eventThread": {"osName": "VM Thread"}, "name": "G1New", "cause": "G1 Evacuation Pause"}}
        ]}}"#,
    );
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    let capture = ws.path("alloc.json");
    h.state_mut().ide.import_profile(&capture).unwrap();
    h.state_mut().show_view("profiler");
    wait_until(&mut h, "the capture read and selected", |app| {
        app.profiler.selected.is_some()
    });
    frames(&mut h, 3);
    // Bytes, not samples.
    assert!(h.query_all_by_label_contains("4.0 MiB").next().is_some());
    assert!(
        h.query_by_label_contains("new byte[], self 75.0%")
            .is_some()
    );

    // The list is a column beside the tabs, so the last tab fits.
    let list = h.query_by_label("Keep…").unwrap().rect();
    let last_tab = h.query_by_label("Benchmarks").unwrap().rect();
    assert!(list.right() < h.query_by_label("Hotspots").unwrap().rect().left());
    assert!(last_tab.right() < h.ctx.content_rect().right());

    h.query_by_label("Threads and Timeline").unwrap().click();
    frames(&mut h, 3);
    assert!(h.query_by_label_contains("main: 75.0% (3.0 MiB)").is_some());
    assert!(h.query_by_label_contains("1 GC pauses (4.00 ms)").is_some());
    assert!(
        h.query_by_label_contains("GC pause at 1.00 s: G1New: G1 Evacuation Pause")
            .is_some()
    );
    assert_every_control_named(h.root().accesskit_node());

    h.query_by_label("Keep…").unwrap().click();
    frames(&mut h, 3);
    let field = h.query_by_label("Profile name").unwrap();
    field.click();
    frames(&mut h, 1);
    h.key_press(eframe::egui::Key::End);
    frames(&mut h, 1);
    h.query_by_label("Profile name")
        .unwrap()
        .type_text(" baseline");
    frames(&mut h, 2);
    h.query_by_label("Save").unwrap().click();
    wait_until(&mut h, "the profile kept", |app| {
        app.ide
            .performance_profiles()
            .iter()
            .any(|p| p.kept.as_ref().is_some_and(|k| k.saved))
    });
    let kept = h
        .state()
        .ide
        .performance_profiles()
        .into_iter()
        .find_map(|p| p.kept)
        .unwrap();
    assert_eq!(kept.name, "alloc.json baseline");
    frames(&mut h, 3);
    assert!(h.query_by_label("Rename…").is_some());
}
