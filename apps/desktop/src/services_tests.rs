//! The Services tool window (DS-002): offered only once an extension
//! declares a service, reads nothing while hidden, shows a tree with
//! statuses in words, asks with Cancel focused before something is
//! removed, and hides sensitive values until asked. Every control is
//! named.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::contracts::{NodeId, ServiceChange, ServiceClass, ServiceConnectionId};
use ide_core::services::synthetic::{Control, KIND};
use ide_workbench::model::services::{SERVICES_VIEW, labels};

use super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

pub(super) fn connect(h: &mut Harness<'static, SoriteApp>) -> (Arc<Control>, ServiceConnectionId) {
    let ide = &mut h.state_mut().ide;
    let control = ide.register_synthetic_service();
    let id = ide
        .add_service_connection(KIND, "local", "Build farm", BTreeMap::new())
        .unwrap();
    (control, id)
}

fn shows(app: &SoriteApp, label: &str) -> bool {
    // The rows as last built for drawing.
    app.services.view.built().iter().any(|r| r.label == label)
}

fn row(h: &Harness<'static, SoriteApp>, starts: &str) -> egui::Rect {
    h.get_all_by_role(egui::accesskit::Role::TreeItem)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with(starts))
        })
        .unwrap_or_else(|| panic!("no row {starts}"))
        .rect()
}

fn click(h: &mut Harness<'static, SoriteApp>, at: egui::Pos2, button: egui::PointerButton) {
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    frames(h, 2);
}

/// Remove, in the context menu: the toolbar's button has the same name.
fn menu_remove(h: &mut Harness<'static, SoriteApp>) {
    let at = h
        .get_all_by_label("Remove")
        .map(|n| n.rect())
        .next_back()
        .unwrap()
        .center();
    click(h, at, egui::PointerButton::Primary);
}

/// Open the window, then the workers.
fn open_workers(h: &mut Harness<'static, SoriteApp>) {
    // Tall enough that nothing the tests press is scrolled away.
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    wait_until(h, "the groups", |app| shows(app, "Workers"));
    frames(h, 2);
    let at = row(h, "Workers").center();
    click(h, at, egui::PointerButton::Primary);
    h.key_press(egui::Key::ArrowRight);
    wait_until(h, "the workers", |app| shows(app, "mailer"));
    frames(h, 2);
}

#[test]
fn the_services_window_reads_only_while_it_is_shown() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    frames(&mut h, 3);
    assert!(!h.state().ide.services_offered());
    h.state_mut().show_view(SERVICES_VIEW);
    frames(&mut h, 2);
    assert!(
        !h.state().shell_view_shown(SERVICES_VIEW),
        "nothing declares a service"
    );

    let (control, _) = connect(&mut h);
    frames(&mut h, 5);
    assert_eq!(control.children_calls.load(Ordering::SeqCst), 0);

    open_workers(&mut h);
    assert_every_control_named(h.root().accesskit_node());
    let names: Vec<String> = h
        .get_all_by_role(egui::accesskit::Role::TreeItem)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert!(
        names.contains(&"mailer, Running, queue-1, 7 jobs".to_owned()),
        "{names:?}"
    );

    // Hidden again: a change is not read.
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 2);
    assert!(!h.state().shell_view_shown(SERVICES_VIEW));
    let before = control.children_calls.load(Ordering::SeqCst);
    control.set_stopped("workers/0", true);
    frames(&mut h, 10);
    assert_eq!(control.children_calls.load(Ordering::SeqCst), before);
}

#[test]
fn keys_walk_the_tree_and_details_hide_what_is_sensitive() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (_control, _) = connect(&mut h);
    open_workers(&mut h);
    h.key_press(egui::Key::ArrowRight);
    frames(&mut h, 3);
    let chosen = h.state().services.view.detail_of().cloned().unwrap();
    assert_eq!(chosen.path.len(), 2, "the first worker");
    wait_until(&mut h, "its details", |app| {
        matches!(
            app.ide
                .service_detail(chosen.connection, chosen.node().unwrap()),
            Some(ide_core::services::DetailView::Ready(_))
        )
    });
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    assert!(h.query_by_label("example-only-key").is_none());
    let masked = h.get_all_by_label(ide_core::services::MASK).count();
    assert_eq!(masked, 1);
    h.get_by_label("Show Access key").click();
    frames(&mut h, 4);
    assert!(h.query_by_label(ide_core::services::MASK).is_none());
    h.get_by_label("Hide Access key").click();
    frames(&mut h, 3);
    assert_eq!(h.get_all_by_label(ide_core::services::MASK).count(), 1);
}

#[test]
fn removing_asks_first_and_cancel_has_the_focus() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Destroy);
    open_workers(&mut h);
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 4);
    let q = h.state().ide.service_confirmation().cloned().unwrap();
    assert_eq!(q.targets, ["mailer (workers/0)"]);
    assert!(h.query_by_label("Remove on Build farm?").is_some());
    assert!(h.get_by_label("Cancel").is_focused(), "the safe answer");
    h.key_press(egui::Key::Enter);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_none());
    assert!(control.invocations.lock().unwrap().is_empty());

    // Asked again and agreed to.
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 4);
    menu_remove(&mut h);
    wait_until(&mut h, "it to be gone", |app| !shows(app, "mailer"));
    assert_eq!(control.invocations.lock().unwrap().len(), 1);

    // A question is taken back when the window goes.
    let at = row(&h, "indexer").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    menu_remove(&mut h);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_some());
    h.state_mut().shell.toggle_view(SERVICES_VIEW, &|_| true);
    frames(&mut h, 3);
    assert!(h.state().ide.service_confirmation().is_none());
}

#[test]
fn an_action_the_connection_may_not_do_says_why() {
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    open_workers(&mut h);
    let at = row(&h, "mailer").center();
    click(&mut h, at, egui::PointerButton::Primary);
    let tools: Vec<_> = h
        .get_all_by_label("Build farm may not be used to operate")
        .map(|n| n.accesskit_node().is_disabled())
        .collect();
    assert_eq!(tools, [true, true]);
    let beside = h.get_by_label("Stop mailer");
    assert!(beside.accesskit_node().is_disabled());

    // Allowed: the button beside the row stops it.
    h.state_mut()
        .ide
        .service_allow_for_test(id, ServiceClass::Operate);
    frames(&mut h, 3);
    h.get_by_label("Stop mailer").click();
    wait_until(&mut h, "it to stop", |app| {
        app.services
            .view
            .built()
            .iter()
            .any(|r| r.name().starts_with("mailer, Stopped"))
    });
    assert_eq!(
        control.invocations.lock().unwrap().as_slice(),
        [("stop".to_owned(), vec!["workers/0".to_owned()])]
    );
}

/// The window with details in both themes as a scene summary (roles, names
/// and fills; text runs left out). After an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop services::the_services_scene`.
#[test]
fn the_services_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        let ws = Workspace::new()
            .file("a.txt", "a\n")
            .settings(&format!("theme = \"builtin.{theme}\"\n"));
        let mut h = ws.open();
        connect(&mut h);
        open_workers(&mut h);
        let at = row(&h, "mailer").center();
        click(&mut h, at, egui::PointerButton::Primary);
        let key = h.state().services.view.detail_of().cloned().unwrap();
        wait_until(&mut h, "its details", |app| {
            matches!(
                app.ide.service_detail(key.connection, key.node().unwrap()),
                Some(ide_core::services::DetailView::Ready(_))
            )
        });
        h.event(egui::Event::PointerGone);
        frames(&mut h, 4);
        let scene: String = super::shell::scene_summary(&h, &ws)
            .lines()
            .filter(|l| !l.trim_start().starts_with("TextRun "))
            .map(|l| format!("{l}\n"))
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("services-{theme}.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!(
                "the {theme} Services window differs from {}:\n{diff}",
                path.display()
            );
        }
    }
}

/// How long a frame takes with a full tree that keeps changing (advisory;
/// the figures are in the DS-002 ledger). Run with
/// `--ignored --nocapture`, in a release build for figures.
#[test]
#[ignore = "a measurement"]
fn frame_time_with_a_large_changing_tree() {
    use std::time::{Duration, Instant};
    let ws = Workspace::new().file("a.txt", "a\n");
    let mut h = ws.open();
    let (control, id) = connect(&mut h);
    control.jobs.store(100_000, Ordering::SeqCst);
    h.state_mut().show_view(SERVICES_VIEW);
    wait_until(&mut h, "the groups", |app| shows(app, "Jobs"));
    let jobs = h
        .state()
        .services
        .view
        .built()
        .iter()
        .find(|r| r.label == "Jobs")
        .map(|r| r.key.clone())
        .unwrap();
    h.state_mut().services.view.toggle(&jobs);
    let start = Instant::now();
    loop {
        h.step();
        let list = h.state().ide.service_children(id, jobs.node()).cloned();
        if let Some(l) = list {
            if l.full || (!l.more && !l.nodes.is_empty()) {
                break;
            }
            if l.more && !l.loading {
                h.state_mut().ide.service_more(id, jobs.node());
            }
        }
        assert!(start.elapsed() < Duration::from_secs(60));
    }
    let rows = labels(h.state().services.view.built()).len();
    println!("rows {rows}, read in {:?}", start.elapsed());
    for (what, churn) in [("still", false), ("1000 changes/s", true)] {
        let mut times = Vec::new();
        let begun = Instant::now();
        let mut sent = 0u64;
        while begun.elapsed() < Duration::from_secs(8) {
            if churn {
                let due = begun.elapsed().as_millis() as u64;
                while sent < due {
                    control.report(&ServiceChange::Nodes {
                        ids: vec![NodeId::parse(&format!("jobs/{}", sent % 20_000)).unwrap()],
                    });
                    sent += 1;
                }
            }
            let t = Instant::now();
            h.step();
            times.push(t.elapsed());
            std::thread::sleep(Duration::from_millis(16).saturating_sub(t.elapsed()));
        }
        times.sort();
        println!(
            "{what}: frames {}, p50 {:?}, p95 {:?}, max {:?}, reads {}",
            times.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1],
            control.children_calls.load(Ordering::SeqCst)
        );
    }
}
