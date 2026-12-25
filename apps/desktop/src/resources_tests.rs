//! The Resources tool window (Phase 3 030): hidden by default and
//! sampling nothing while hidden; shown, it lists Sorite and its
//! processes by owner, names every control, refreshes on the core's
//! invalidation, and stops sampling when hidden again.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

fn launch() -> (Harness<'static, SoriteApp>, Workspace) {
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
            // On Linux the Sorite process's own memory is always read.
            if cfg!(target_os = "linux") {
                let own = sample
                    .rows
                    .iter()
                    .find(|r| r.kind == ide_core::resource_monitor::ResourceKind::Sorite)
                    .unwrap();
                assert!(own.memory.pss_kib.is_some(), "{:?}", own.memory);
            }
            // The total sums every process of the tree, so one process
            // that could not be read (a test's child that exited between
            // the listing and the read on Linux; no supervised process
            // yet on Windows, with E-06 off) leaves it unavailable. The
            // window must then say so, never show a partial sum or zero.
            let summed = sample
                .measures
                .iter()
                .any(|m| m.sums() && sample.total.get(*m).is_some());
            if !summed {
                use ide_workbench::model::resource_monitor as model;
                let shown = model::measures(None, &sample.total, sample.measures);
                let summing: Vec<_> = sample.measures.iter().filter(|m| m.sums()).collect();
                // Linux reads PSS, which sums. macOS reads physical
                // footprint and RSS, neither of which sums (shared pages),
                // so there is no total to check there.
                if cfg!(target_os = "linux") {
                    assert!(!summing.is_empty(), "{:?}", sample.measures);
                }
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

/// P4-037A: a running command's CPU and memory over time, from the same
/// samples, with a way to its output; it stays after it ended until cleared.
#[test]
fn a_running_program_is_shown_over_time() {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    use ide_workbench::model::program_monitor::Recordable;
    let (mut h, _ws) = launch();
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    // Something every system has that runs until it is stopped.
    let (program, arguments): (_, &[&str]) = if cfg!(windows) {
        ("ping", &["-n", "300", "127.0.0.1"])
    } else {
        ("sleep", &["300"])
    };
    let mut config = TaskConfig::custom("sleeper", TaskAction::Run, program);
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = arguments.iter().map(|a| (*a).to_owned()).collect();
    }
    let ide = &mut h.state_mut().ide;
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    h.state_mut().show_view("resources");
    wait_until(&mut h, "the program", |app| {
        app.resource_monitor
            .programs
            .first()
            .is_some_and(|p| p.charts.len() == 2 || !p.notes.is_empty())
    });
    frames(&mut h, 3);
    assert!(h.query_by_label("Your programs").is_some());
    assert!(h.query_all_by_label_contains("CPU: ").next().is_some());
    assert!(h.query_by_label("Clear Ended").is_none());
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Show the output of sleeper").click();
    frames(&mut h, 3);
    assert!(h.state().shell_view_shown("tasks"));

    // How it was started, reached from its output.
    h.get_by_label("Show CPU and Memory").click();
    frames(&mut h, 3);
    assert!(h.state().shell_view_shown("resources"));
    h.get_by_label("How sleeper was started").click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Arguments").is_some());
    assert!(h.query_by_label("300").is_some());
    assert!(!h.state().resource_monitor.show_inherited);
    let inherited = h.get_all_by_label_contains("inherited variables").next();
    inherited.unwrap().click();
    frames(&mut h, 3);
    assert!(h.state().resource_monitor.show_inherited);
    assert_every_control_named(h.root().accesskit_node());

    // Recording it while it runs is offered for each process a profiler
    // knows; a refusal is shown here.
    let monitor = &mut h.state_mut().resource_monitor;
    monitor.programs[0].record = vec![Recordable {
        pid: 1,
        name: "java, process 1".into(),
    }];
    frames(&mut h, 1);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Record CPU of java, process 1").click();
    wait_until(&mut h, "the refusal", |app| {
        app.resource_monitor.error.is_some()
    });
    assert!(!h.state().shell_view_shown("profiler"));

    h.get_by_label("Stop sleeper").click();
    wait_until(&mut h, "the end", |app| {
        app.resource_monitor.programs.iter().all(|p| p.ended)
    });
    frames(&mut h, 3);
    h.get_by_label("Run sleeper again").click();
    wait_until(&mut h, "the second run", |app| {
        app.resource_monitor.programs.len() == 2 && !app.resource_monitor.programs[0].ended
    });
    let again = h.state().ide.task_runs().last().unwrap().id;
    assert_ne!(again, run);
    h.state_mut().ide.cancel_task(again);
    wait_until(&mut h, "the end of both", |app| {
        app.resource_monitor.programs.iter().all(|p| p.ended)
    });
    frames(&mut h, 3);
    h.get_by_label("Clear Ended").click();
    wait_until(&mut h, "the program to go", |app| {
        app.resource_monitor.programs.is_empty()
    });
}
