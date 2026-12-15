//! The Resources tool window (Phase 3 030): hidden by default and
//! sampling nothing while hidden; shown, it lists Sorite and its
//! processes by owner, names every control, refreshes on the core's
//! invalidation, and stops sampling when hidden again.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::AxiomApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

fn launch() -> (Harness<'static, AxiomApp>, Workspace) {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    (h, ws)
}

#[test]
fn the_resources_window_samples_only_while_shown() {
    let (mut h, _ws) = launch();
    frames(&mut h, 5);
    assert!(
        !h.state().shell_view_shown("resources"),
        "hidden by default"
    );
    assert_eq!(h.state().ide.resource_samplers_started(), 0);
    assert_eq!(
        h.state().resource_monitor.reads,
        0,
        "a hidden window reads nothing"
    );

    h.state_mut().show_view("resources");
    frames(&mut h, 2);
    assert!(h.state().ide.resource_sampler_running());
    wait_until(&mut h, "the first sample", |app| {
        app.resource_monitor
            .view
            .as_ref()
            .is_some_and(|v| v.sample.is_some())
    });
    frames(&mut h, 3);
    assert!(h.query_by_label("Refresh").is_some());
    assert!(h.query_by_label("Sample while hidden").is_some());
    assert!(h.query_by_label_contains("Total:").is_some());
    assert!(
        h.query_by_label_contains("Last sample").is_some(),
        "the monitor's cost is shown"
    );
    let view = h.state().resource_monitor.view.clone().unwrap();
    let sample = view.sample.unwrap();
    match &sample.unavailable {
        None => {
            // The tree is read (Linux, and Windows through its job
            // objects); a missing figure would say "unavailable".
            assert!(
                sample
                    .rows
                    .iter()
                    .any(|r| r.kind == ide_core::resource_monitor::ResourceKind::Sorite),
                "the Sorite process is a row"
            );
            // The total has a figure in a measure of this platform that
            // sums (PSS or private on Linux). On Windows the figures come
            // from job objects, so with no supervised process yet (and the
            // per-process reader off, E-06) the total is unavailable: the
            // window must say so, never show zero.
            let summed = sample
                .measures
                .iter()
                .any(|m| m.sums() && sample.total.get(*m).is_some());
            if cfg!(target_os = "linux") {
                assert!(summed, "{:?} {:?}", sample.measures, sample.total);
            } else if !summed {
                // What the window's total line shows for each summing
                // measure: unavailable, never a zero.
                use ide_workbench::model::resource_monitor as model;
                let shown = model::measures(None, &sample.total, sample.measures);
                let summing: Vec<_> = sample.measures.iter().filter(|m| m.sums()).collect();
                assert!(!summing.is_empty(), "{:?}", sample.measures);
                for m in summing {
                    let v = shown.iter().find(|(k, _)| *k == m.label()).map(|(_, v)| v);
                    assert_eq!(v.map(String::as_str), Some(model::UNAVAILABLE), "{shown:?}");
                }
            }
        }
        Some(why) => {
            // Elsewhere the core reads no processes yet (ADR 0087): the
            // window says so rather than showing an empty or zero table.
            if cfg!(target_os = "linux") {
                panic!("Linux reads the tree: {why}");
            }
            assert!(sample.rows.is_empty(), "no process figures are invented");
            assert!(h.query_by_label(why).is_some(), "the reason is shown");
        }
    }
    assert_every_control_named(h.root().accesskit_node());

    // New samples arrive through the core's invalidation.
    let before = h.state().resource_monitor.reads;
    h.state_mut().ide.refresh_resources();
    wait_until(&mut h, "another sample", |app| {
        app.resource_monitor.reads > before
    });

    h.state_mut().hide_view("resources");
    frames(&mut h, 3);
    assert!(
        !h.state().ide.resource_sampler_running(),
        "hiding the window stops sampling"
    );
}
