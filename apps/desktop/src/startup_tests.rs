//! Phase 3 038: the window reports its real startup stages to the core's
//! tracker; the splash shows only once startup has run longer than the
//! core's threshold, is branded and accessible, and goes when the
//! workbench accepts input. `--no-splash` and `startup.splash` turn it off.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::config::ConfigPaths;
use ide_core::startup::{StartupStage, StartupTracker, build_info, splash_decision};
use ide_workbench::model::shell::TabKey;

use super::super::AxiomApp;
use super::super::startup_ui::Startup;
use super::kit::{Workspace, assert_every_control_named, frames, wait_until};
use crate::Args;

fn launch(ws: &Workspace, splash: Option<bool>, started: Instant) -> Harness<'static, AxiomApp> {
    let args = Args {
        path: Some(ws.path("src/main.rs")),
        config: Some(ws.config.clone()),
        splash,
        ..Args::default()
    };
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, started))
}

fn splash_on_screen(h: &Harness<'static, AxiomApp>) -> bool {
    h.query_by_label("Intelligence by design").is_some()
}

#[test]
fn a_quick_start_never_shows_the_splash_and_reports_its_stages() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = launch(&ws, None, Instant::now());
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    let report = h.state().startup.tracker.report();
    assert!(!report.splash_shown, "{report:?}");
    let stages: Vec<_> = report.stages.iter().map(|(s, _)| *s).collect();
    for stage in [
        StartupStage::Session,
        StartupStage::Project,
        StartupStage::FirstFrame,
        StartupStage::Interactive,
    ] {
        assert!(stages.contains(&stage), "{stage:?} in {stages:?}");
    }
    let first = report.first_visible_frame.unwrap();
    let usable = report.usable.unwrap();
    assert!(first <= usable, "{report:?}");
    assert!(!splash_on_screen(&h));
}

#[test]
fn a_slow_start_shows_the_branded_splash_until_usable() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    // As if the process had started a second ago, past the threshold, and
    // the last session's tab were on a slow drive.
    let started = Instant::now() - Duration::from_secs(1);
    let mut h = launch(&ws, Some(true), started);
    let decision = splash_decision(Some(true), &ConfigPaths::at(ws.config.clone()));
    let mut startup = Startup::new(StartupTracker::new(started, decision));
    startup.reopening(vec![ws.path("src/main.rs")]);
    startup.hold_tabs = true;
    h.state_mut().startup = startup;
    frames(&mut h, 2);
    // Branded, on the real stage, and named for assistive technology.
    assert!(splash_on_screen(&h));
    assert!(h.query_by_label("Sorite").is_some());
    assert!(h.query_by_label(&build_info().summary()).is_some());
    assert!(
        h.query_by_label("Reopening editor tabs…").is_some(),
        "the real stage"
    );
    assert!(!h.state().startup.tracker.is_interactive());
    // The tab is read: usable, and the splash is gone.
    h.state_mut().startup.hold_tabs = false;
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    frames(&mut h, 2);
    assert!(!splash_on_screen(&h));
    let report = h.state().startup.tracker.report();
    assert!(report.splash_shown);
    assert!(
        report.first_visible_frame.unwrap() <= report.usable.unwrap(),
        "{report:?}"
    );
}

#[test]
fn a_tab_that_never_arrives_does_not_hold_input_for_long() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let started = Instant::now();
    let mut h = launch(&ws, Some(true), started);
    let decision = splash_decision(Some(true), &ConfigPaths::at(ws.config.clone()));
    let mut startup = Startup::new(StartupTracker::new(started, decision));
    startup.reopening(vec![ws.path("src/main.rs")]);
    startup.hold_tabs = true;
    h.state_mut().startup = startup;
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    frames(&mut h, 2);
    assert!(!splash_on_screen(&h));
    // The tab keeps loading behind the workbench: its stage is still open.
    let report = h.state().startup.tracker.report();
    assert!(!report.stages.iter().any(|(s, _)| *s == StartupStage::Tabs));
}

#[test]
fn no_splash_wins_over_a_slow_start() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .settings("[startup]\nsplash = true\n");
    let started = Instant::now() - Duration::from_secs(1);
    let mut h = launch(&ws, Some(false), started);
    h.step();
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    assert!(!h.state().startup.tracker.report().splash_shown);
}

#[test]
fn the_setting_turns_the_splash_off() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .settings("[startup]\nsplash = false\n");
    let started = Instant::now() - Duration::from_secs(1);
    let mut h = launch(&ws, None, started);
    h.step();
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    assert!(!h.state().startup.tracker.report().splash_shown);
}

fn first_launch(ws: &Workspace) -> Harness<'static, AxiomApp> {
    let args = Args {
        path: Some(ws.path("src/main.rs")),
        config: Some(ws.config.clone()),
        first_launch: true,
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "first launch", |app| {
        matches!(app.dialog, Some(super::super::Dialog::FirstLaunch(_)))
    });
    frames(&mut h, 2);
    h
}

fn record(ws: &Workspace) -> Option<String> {
    std::fs::read_to_string(ConfigPaths::at(ws.config.clone()).first_launch_record()).ok()
}

/// Shown once the workbench takes input: the offered settings are the
/// settings dialog's own fields; Done saves them and records first launch,
/// so the next start does not show it.
#[test]
fn first_launch_offers_settings_and_is_shown_once() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = first_launch(&ws);
    assert!(h.state().startup.tracker.is_interactive());
    h.get_by_label("Welcome to Sorite");
    // The three settings the core offers, as the settings dialog's fields.
    assert!(
        h.query_all_by_label_contains("Colour theme")
            .next()
            .is_some()
    );
    assert!(h.query_all_by_label_contains("On startup").next().is_some());
    assert!(h.query_by_label("Splash screen").is_some());
    assert!(h.query_by_label("Your settings were copied from").is_none());
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Splash screen").click();
    frames(&mut h, 2);
    h.get_by_label("Done").click();
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    let text = record(&ws).expect("recorded");
    assert!(text.contains("skipped = false"), "{text}");
    let settings = std::fs::read_to_string(ws.config.join("settings.toml")).unwrap();
    assert!(settings.contains("splash = false"), "{settings}");
    drop(h);

    // The next start: no first launch.
    let args = Args {
        path: Some(ws.path("src/main.rs")),
        config: Some(ws.config.clone()),
        first_launch: true,
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
}

/// Skip changes nothing but the record; a copied settings folder is named.
#[test]
fn first_launch_skip_keeps_settings_and_names_a_migration() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    std::fs::write(
        ConfigPaths::at(ws.config.clone()).migration_record(),
        "from = \"/old/axiom\"\nat = 1\nfiles = 3\nbytes = 10\n",
    )
    .unwrap();
    let mut h = first_launch(&ws);
    assert!(
        h.query_by_label_contains("Your settings were copied from /old/axiom (3 files)")
            .is_some()
    );
    h.get_by_label("Splash screen").click();
    frames(&mut h, 2);
    h.get_by_label("Skip").click();
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(record(&ws).expect("recorded").contains("skipped = true"));
    let settings = std::fs::read_to_string(ws.config.join("settings.toml")).unwrap_or_default();
    assert!(!settings.contains("splash"), "{settings}");
}

/// Escape answers nothing: first launch shows again at the next start.
#[test]
fn escape_leaves_first_launch_for_next_time() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let mut h = first_launch(&ws);
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(record(&ws).is_none());
}

/// A long last session opens every tab: the core takes a bounded number
/// of reads at once (64 jobs), and the rest wait instead of being refused
/// as busy (found with the slow-start fixture).
#[test]
fn a_long_session_reopens_every_tab() {
    let mut ws = Workspace::new();
    for i in 0..80 {
        ws = ws.file(&format!("src/f{i:02}.rs"), "fn f() {}\n");
    }
    let mut h = launch(&ws, None, Instant::now());
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    let tabs: Vec<_> = (0..80)
        .map(|i| ws.path(&format!("src/f{i:02}.rs")))
        .collect();
    // The tab that was active is opened last, wherever it was.
    let active = ws.path("src/active.rs");
    std::fs::write(&active, "fn active() {}\n").unwrap();
    h.state_mut()
        .startup_tabs(tabs.clone(), Some(active.clone()));
    let session: Vec<_> = tabs.iter().chain([&active]).cloned().collect();
    wait_until(&mut h, "every tab", |app| {
        session
            .iter()
            .all(|t| app.ide.documents().any(|d| &d.path == t))
    });
    // Reads finish in any order; the tabs keep the session's order and
    // the active tab is the one that was active.
    let shown = |app: &AxiomApp| -> Vec<PathBuf> {
        let group = app.shell.groups.active_group();
        group
            .tabs
            .iter()
            .filter_map(|k| match k {
                TabKey::Document(id) => app.ide.document(*id).map(|d| d.path.clone()),
                _ => None,
            })
            .filter(|p| session.contains(p))
            .collect()
    };
    wait_until(&mut h, "session order", |app| shown(app) == session);
    let group = h.state().shell.groups.active_group();
    let TabKey::Document(id) = group.active.unwrap() else {
        panic!("a document is active");
    };
    assert_eq!(h.state().ide.document(id).unwrap().path, active);
    let page = h.state().ide.notifications_since(0);
    assert!(
        page.changed
            .iter()
            .all(|n| !n.text.contains("try again shortly")),
        "nothing refused as busy"
    );
}

/// Unattended runs (benchmarks) never show first launch and record
/// nothing, so a later normal start still shows it.
#[test]
fn unattended_runs_leave_first_launch_alone() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {}\n");
    let args = Args {
        path: Some(ws.path("src/main.rs")),
        config: Some(ws.config.clone()),
        first_launch: true,
        perf_startup: true,
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "usable", |app| app.startup.tracker.is_interactive());
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(record(&ws).is_none());
    drop(h);
    // A normal start afterwards: shown.
    let h = first_launch(&ws);
    assert!(h.query_by_label("Welcome to Sorite").is_some());
}
