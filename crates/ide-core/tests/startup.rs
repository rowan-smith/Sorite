//! Phase 3 038: settings folder migration from the working name, build
//! identity, the splash decision (command line over setting over default),
//! startup stages measured separately, and first launch.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::config::{ConfigMigration, ConfigPaths, MIGRATION_RECORD, migrate_config_dir};
use ide_core::startup::{
    self, Channel, SPLASH_SHOW_AFTER, SplashReason, StartupStage, StartupTracker,
};
use ide_core::{Ide, IdeOptions};

#[test]
fn the_old_folder_is_copied_once_and_left_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("axiom");
    let new = dir.path().join("sorite");
    fs::create_dir_all(legacy.join("history/files")).unwrap();
    fs::create_dir_all(legacy.join("schemas")).unwrap();
    fs::write(legacy.join("settings.toml"), "[startup]\nsplash = false\n").unwrap();
    fs::write(legacy.join("history/files/one.snap"), "copy").unwrap();
    fs::write(legacy.join("schemas/cached.json"), "{}").unwrap();
    fs::write(legacy.join("recent-projects.lock"), "1234").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(legacy.join("history"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(legacy.join("credentials-private.toml"), "x").unwrap();
        fs::set_permissions(
            legacy.join("credentials-private.toml"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        std::os::unix::fs::symlink("/etc", legacy.join("link")).unwrap();
    }

    assert_eq!(migrate_config_dir(&legacy, &new), new);
    assert_eq!(
        fs::read_to_string(new.join("settings.toml")).unwrap(),
        "[startup]\nsplash = false\n"
    );
    assert_eq!(
        fs::read_to_string(new.join("history/files/one.snap")).unwrap(),
        "copy"
    );
    assert!(
        !new.join("schemas").exists(),
        "caches are rebuilt, not copied"
    );
    assert!(
        !new.join("recent-projects.lock").exists(),
        "an older build owns its locks"
    );
    let record = ConfigMigration::read(&ConfigPaths::at(&new)).unwrap();
    assert_eq!(record.from, legacy);
    assert!(record.skipped.iter().any(|s| s.contains("lock")));
    assert!(record.skipped.iter().any(|s| s.contains("caches")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&new.join("history")), 0o700);
        assert_eq!(mode(&new.join("credentials-private.toml")), 0o600);
        assert_eq!(mode(&new), 0o700);
        assert!(
            fs::symlink_metadata(new.join("link")).is_err(),
            "links are not copied"
        );
        assert!(record.skipped.iter().any(|s| s.contains("links")));
    }
    // The old folder is unchanged, and nothing is left half-made.
    assert!(legacy.join("schemas/cached.json").exists());
    assert!(legacy.join("recent-projects.lock").exists());
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("migrating"))
        .collect();
    assert!(leftovers.is_empty());

    // Once the new folder exists it is used as it is.
    fs::write(legacy.join("settings.toml"), "changed later").unwrap();
    assert_eq!(migrate_config_dir(&legacy, &new), new);
    assert_ne!(
        fs::read_to_string(new.join("settings.toml")).unwrap(),
        "changed later"
    );

    // No old folder: the new one, created later, with no record.
    let fresh = dir.path().join("fresh");
    assert_eq!(migrate_config_dir(&dir.path().join("none"), &fresh), fresh);
    assert!(!fresh.join(MIGRATION_RECORD).exists());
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
fn first_launch_is_offered_once_with_real_settings_and_the_migration() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("axiom");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("settings.toml"), "").unwrap();
    let new = migrate_config_dir(&legacy, &dir.path().join("sorite"));
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&new)));
    let first = ide.first_launch().expect("offered");
    assert_eq!(first.migrated.unwrap().from, legacy);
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
