//! Phase 3 038: settings folder migration from the working name, build
//! identity, the splash decision (command line over setting over default),
//! startup stages measured separately, and first launch.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::startup::{
    self, Channel, SPLASH_SHOW_AFTER, SplashReason, StartupStage, StartupTracker,
};
use ide_core::{Ide, IdeOptions};

/// Nothing is copied into a new settings folder (2026-12-17 hard rename:
/// the earlier working name's folder is not read).
#[test]
fn a_new_settings_folder_is_used_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    // A fresh folder is used as it is; nothing is copied into it.
    let fresh = dir.path().join("sorite");
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(&fresh)));
    assert!(ide.first_launch().is_some());
    assert!(!fresh.join("migrated-from.toml").exists());
}

/// What the application reads ahead (P4H-004) is what the session would
/// have read itself.
#[test]
fn a_session_prepared_ahead_is_the_same_session() {
    let dir = tempfile::tempdir().unwrap();
    let session = |name: &str, prepared| {
        let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join(name)));
        options.prepared = prepared;
        Ide::new(options)
    };
    let (own, ahead) = (
        session("own", None),
        session("ahead", ide_core::prepare::Prepared::start()),
    );
    let (own, ahead) = (own.extensions().records(), ahead.extensions().records());
    assert!(!own.is_empty());
    assert_eq!(own.len(), ahead.len());
    for (own, ahead) in own.iter().zip(ahead) {
        let same = own.manifest == ahead.manifest
            && own.state == ahead.state
            && own.notes == ahead.notes
            && own.lifecycle == ahead.lifecycle;
        assert!(same, "{}", own.id);
    }
}

#[test]
fn build_identity_is_fixed_and_honest() {
    let info = startup::build_info();
    assert_eq!(info.product, "Sorite");
    assert_eq!(info.tagline, "Intelligence by design");
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    assert!(
        !info.signed,
        "nothing is signed without the owner's approval"
    );
    if option_env!("SORITE_CHANNEL").is_none() {
        assert_eq!(info.channel, Channel::Dev);
        assert!(info.summary().contains("Development build"));
    }
}

#[test]
fn the_command_line_wins_over_the_setting_over_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ConfigPaths::at(dir.path());
    let d = startup::splash_decision(None, &paths);
    assert!(d.show);
    assert_eq!(d.reason, SplashReason::Default);
    fs::write(paths.settings(), "[startup]\nsplash = false\n").unwrap();
    let d = startup::splash_decision(None, &paths);
    assert!(!d.show);
    assert_eq!(d.reason, SplashReason::Setting);
    let d = startup::splash_decision(Some(true), &paths);
    assert!(d.show);
    assert_eq!(d.reason, SplashReason::CommandLine);
    fs::write(paths.settings(), "not toml [").unwrap();
    assert_eq!(
        startup::splash_decision(None, &paths).reason,
        SplashReason::Default
    );
    // The setting is a catalogued, ordinary setting.
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("other"))));
    let d = ide
        .settings_catalogue()
        .iter()
        .find(|d| d.key == "startup.splash")
        .expect("catalogued");
    assert!(d.restart_needed);
}

#[test]
fn stages_are_reported_as_they_run_and_the_splash_is_skipped_when_ready() {
    let start = Instant::now();
    let on = startup::splash_decision(Some(true), &ConfigPaths::at("/nonexistent"));
    let mut t = StartupTracker::new(start, on);
    assert!(t.current().is_none(), "nothing shown that is not running");
    t.begin(StartupStage::Project, Some("demo".into()));
    assert_eq!(t.current(), Some(("Opening the project", Some("demo"))));
    assert!(
        !t.splash_due(start + Duration::from_millis(10)),
        "too early to show"
    );
    assert!(t.splash_due(start + SPLASH_SHOW_AFTER));
    t.finish(StartupStage::Project, start + Duration::from_millis(300));
    assert!(t.current().is_none());
    t.finish(StartupStage::FirstFrame, start + Duration::from_millis(400));
    t.finish(
        StartupStage::Interactive,
        start + Duration::from_millis(450),
    );
    // A repeated report does not move the figure.
    t.finish(
        StartupStage::Interactive,
        start + Duration::from_millis(900),
    );
    assert!(
        !t.splash_due(start + Duration::from_secs(1)),
        "ready: no splash"
    );
    let r = t.report();
    assert_eq!(r.first_visible_frame, Some(Duration::from_millis(400)));
    assert_eq!(r.usable, Some(Duration::from_millis(450)));
    assert!(r.splash_shown);

    // A fast start never shows it; a disabled one never does.
    let mut fast = StartupTracker::new(start, on);
    fast.finish(
        StartupStage::Interactive,
        start + Duration::from_millis(100),
    );
    assert!(!fast.splash_due(start + SPLASH_SHOW_AFTER));
    assert!(!fast.report().splash_shown);
    let off = startup::splash_decision(Some(false), &ConfigPaths::at("/nonexistent"));
    let mut disabled = StartupTracker::new(start, off);
    assert!(!disabled.splash_due(start + Duration::from_secs(5)));
}

#[test]
fn first_launch_is_offered_once_with_real_settings() {
    let dir = tempfile::tempdir().unwrap();
    let new = dir.path().join("sorite");
    fs::create_dir_all(&new).unwrap();
    fs::write(new.join("settings.toml"), "").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&new)));
    let first = ide.first_launch().expect("offered");
    assert_eq!(
        first.settings,
        startup::FIRST_LAUNCH_SETTINGS.to_vec(),
        "every choice is a catalogued setting"
    );
    // Nothing was discovered: toolchains are found only when asked.
    assert!(ide.toolchains_active().is_empty());
    ide.finish_first_launch(true).unwrap();
    assert!(ide.first_launch().is_none());
    let again = Ide::new(IdeOptions::new(ConfigPaths::at(&new)));
    assert!(again.first_launch().is_none(), "remembered");
}
