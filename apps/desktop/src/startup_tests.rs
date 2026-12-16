//! Phase 3 038: the window reports its real startup stages to the core's
//! tracker; the splash shows only once startup has run longer than the
//! core's threshold, is branded and accessible, and goes when the
//! workbench accepts input. `--no-splash` and `startup.splash` turn it off.

use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ide_core::config::ConfigPaths;
use ide_core::startup::{StartupStage, StartupTracker, build_info, splash_decision};

use super::super::AxiomApp;
use super::super::startup_ui::Startup;
use super::kit::{Workspace, frames, wait_until};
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
