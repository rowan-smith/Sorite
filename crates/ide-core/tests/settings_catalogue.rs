//! Sorite's own settings for a settings dialog (NF-R21): a catalogue from
//! the bundled schema; values per existing scope (application, language);
//! writes validated, saved atomically before the running state changes,
//! applied through the owning subsystem and reported by one invalidation.

use std::fs;
use std::path::PathBuf;

use ide_core::config::ConfigPaths;
use ide_core::invalidations::Invalidation;
use ide_core::settings_catalogue::{
    Applied, Editable, SettingCategory, SettingOrigin, SettingScope, SettingsError,
};
use ide_core::{Ide, IdeOptions};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    config: PathBuf,
}

fn fixture(settings: &str) -> (Fixture, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    (Fixture { _dir: dir, config }, ide)
}

fn saved(f: &Fixture) -> String {
    fs::read_to_string(f.config.join("settings.toml")).unwrap()
}

const APP: SettingScope = SettingScope::Application;

fn rust() -> SettingScope {
    SettingScope::Language("rust".into())
}

#[test]
fn the_catalogue_lists_categories_kinds_and_scopes() {
    let (_f, ide) = fixture("");
    let all = ide.settings_catalogue();
    assert!(all.len() >= 20, "{}", all.len());
    let editor: Vec<_> = all
        .iter()
        .filter(|d| d.category == SettingCategory::Editor)
        .map(|d| d.key.as_str())
        .collect();
    assert!(editor.contains(&"editor.tab_size"), "{editor:?}");
    // Approvals and extension enablement are shown with the command
    // that changes them, never edited here; AI sharing is not listed,
    // only the budgets the host enforces (036) and the agent process
    // limits Sorite enforces (ADR 0102, AG-012).
    let sources = all.iter().find(|d| d.key == "toolchains.sources").unwrap();
    assert!(matches!(sources.editable, Editable::ReadOnly { .. }));
    assert!(all.iter().filter(|d| d.key.starts_with("ai")).all(
        |d| (d.key.starts_with("ai.budgets.") || d.key.starts_with("ai.agent.limits."))
            && d.category == SettingCategory::Ai
    ));
    assert_eq!(
        all.iter()
            .filter(|d| d.key.starts_with("ai.agent.limits."))
            .count(),
        5
    );
    assert_eq!(
        all.iter()
            .filter(|d| d.key.starts_with("ai.budgets."))
            .count(),
        7
    );
    assert!(all.iter().all(|d| !d.secret));
}

#[test]
fn an_application_value_is_saved_then_applied_and_reported() {
    let (f, mut ide) = fixture("");
    ide.take_invalidations();
    let before = ide.setting("editor.tab_size", &APP).unwrap();
    assert_eq!(before.origin, SettingOrigin::Default);
    assert_eq!(before.effective, json!(4));

    assert_eq!(
        ide.set_setting("editor.tab_size", &APP, json!(2)).unwrap(),
        Applied::Live
    );
    assert_eq!(ide.settings().editor.tab_size, 2);
    assert!(saved(&f).contains("tab_size = 2"), "{}", saved(&f));
    assert!(ide.take_invalidations().contains(&Invalidation::Settings {
        keys: vec!["editor.tab_size".into()]
    }));
    let now = ide.setting("editor.tab_size", &APP).unwrap();
    assert_eq!(now.origin, SettingOrigin::Application);

    // Reset: the default again.
    ide.reset_setting("editor.tab_size", &APP).unwrap();
    assert_eq!(ide.settings().editor.tab_size, 4);
    assert_eq!(
        ide.setting("editor.tab_size", &APP).unwrap().origin,
        SettingOrigin::Default
    );
}

#[test]
fn a_language_overrides_the_application_value_and_resets_to_it() {
    let (f, mut ide) = fixture("[editor]\ntab_size = 8\n");
    ide.set_setting("editor.tab_size", &rust(), json!(2))
        .unwrap();
    assert_eq!(ide.settings().formatting_for("rust").tab_size, 2);
    assert_eq!(ide.settings().formatting_for("python").tab_size, 8);
    let value = ide.setting("editor.tab_size", &rust()).unwrap();
    assert_eq!(value.origin, SettingOrigin::Language("rust".into()));
    assert_eq!(value.application, json!(8));
    assert_eq!(value.language, Some(json!(2)));
    assert!(saved(&f).contains("[language.rust]"), "{}", saved(&f));

    ide.reset_setting("editor.tab_size", &rust()).unwrap();
    assert_eq!(ide.settings().formatting_for("rust").tab_size, 8);
    // Nothing left for the language: its table is gone.
    assert!(!saved(&f).contains("[language.rust]"), "{}", saved(&f));
    // Only the settings a language can override offer that scope.
    assert_eq!(
        ide.set_setting("editor.auto_indent", &rust(), json!(false)),
        Err(SettingsError::Scope {
            key: "editor.auto_indent".into()
        })
    );
    assert!(matches!(
        ide.set_setting(
            "editor.tab_size",
            &SettingScope::Language("../x".into()),
            json!(2)
        ),
        Err(SettingsError::Invalid(_))
    ));
}

#[test]
fn refused_writes_change_nothing() {
    let (f, mut ide) = fixture("font_size = 13.0\n");
    let text = saved(&f);
    ide.take_invalidations();
    for (key, value) in [
        ("editor.tab_size", json!(40)),
        ("editor.tab_size", json!("2")),
        ("font_size", json!(200)),
        ("appearance.icon_size", json!("huge")),
        ("native.transient_notifications", json!(["loud"])),
        ("no.such.key", json!(1)),
    ] {
        assert!(
            ide.set_setting(key, &APP, value.clone()).is_err(),
            "{key} {value}"
        );
    }
    assert!(matches!(
        ide.set_setting("toolchains.sources", &APP, json!(["nodejs"])),
        Err(SettingsError::ReadOnly(_))
    ));
    assert!(matches!(
        ide.reset_setting("disabled_extensions", &APP),
        Err(SettingsError::ReadOnly(_))
    ));
    assert_eq!(saved(&f), text);
    assert_eq!(ide.settings().font_size, 13.0);
    assert!(ide.take_invalidations().is_empty());
}

#[test]
fn owned_settings_go_through_their_subsystem_and_restarts_are_said() {
    let (f, mut ide) = fixture("");
    // Appearance: through its own setter, which redraws icons.
    ide.take_invalidations();
    ide.set_setting("appearance.icon_size", &APP, json!("large"))
        .unwrap();
    let marks = ide.take_invalidations();
    assert!(
        marks
            .iter()
            .any(|m| matches!(m, Invalidation::Appearance { .. })),
        "{marks:?}"
    );
    assert!(saved(&f).contains("icon_size = \"large\""), "{}", saved(&f));
    // A colour theme that is not installed is refused by the owner.
    assert!(
        ide.set_setting("appearance.color_theme", &APP, json!("no.such/theme"))
            .is_err()
    );
    // Continuous testing through the test explorer.
    ide.set_setting("tests.continuous", &APP, json!(true))
        .unwrap();
    assert!(ide.settings().tests.continuous);
    // Read before the first window: saved, applies after a restart.
    assert_eq!(
        ide.set_setting("native.renderer", &APP, json!("glow"))
            .unwrap(),
        Applied::NeedsRestart
    );
    assert_eq!(ide.settings().native.renderer, "glow");
    let value: Value = ide.setting("native.renderer", &APP).unwrap().effective;
    assert_eq!(value, json!("glow"));
}

#[test]
fn map_settings_change_one_entry_at_a_time() {
    let (f, mut ide) = fixture("[files.associations]\n\"*.keep\" = \"json\"\n");
    let conf = std::path::Path::new("deploy/app.conf");
    assert_ne!(ide.detect_language(conf, None).id.as_str(), "toml");
    ide.take_invalidations();

    // Set: validated, saved, applied, reported.
    assert_eq!(
        ide.set_setting_entry("files.associations", "*.conf", Some("toml")),
        Ok(Applied::Live)
    );
    assert_eq!(ide.detect_language(conf, None).id.as_str(), "toml");
    let entries = ide.setting_entries("files.associations").unwrap();
    assert_eq!(entries.len(), 2, "the other entry is kept: {entries:?}");
    let text = saved(&f);
    assert!(text.contains("\"*.conf\" = \"toml\""), "{text}");
    assert!(text.contains("\"*.keep\" = \"json\""), "{text}");
    assert!(ide.take_invalidations().contains(&Invalidation::Settings {
        keys: vec!["files.associations".into()],
    }));

    // Refused: a bad glob, a bad language id, an http schema, an unknown
    // map. Nothing changes.
    for (key, entry, value) in [
        ("files.associations", "a[", "toml"),
        ("files.associations", "*.x", "not a language"),
        (
            "schemas.associations",
            "*.json",
            "http://example.com/s.json",
        ),
        ("files.nothing", "*.x", "toml"),
    ] {
        assert!(
            ide.set_setting_entry(key, entry, Some(value)).is_err(),
            "{key} {entry} {value}"
        );
    }
    assert_eq!(ide.setting_entries("files.associations").unwrap().len(), 2);

    // Schemas: a bundled id, a URL or a relative path.
    ide.set_setting_entry(
        "schemas.associations",
        "deploy/*.json",
        Some("https://example.com/d.json"),
    )
    .unwrap();
    assert!(saved(&f).contains("\"deploy/*.json\" = \"https://example.com/d.json\""));

    // Remove: the entry goes; removing it again changes nothing.
    ide.set_setting_entry("files.associations", "*.conf", None)
        .unwrap();
    assert_ne!(ide.detect_language(conf, None).id.as_str(), "toml");
    assert!(!saved(&f).contains("*.conf"));
    ide.take_invalidations();
    ide.set_setting_entry("files.associations", "*.conf", None)
        .unwrap();
    assert!(ide.take_invalidations().is_empty());
}
