//! Exporting and importing settings without secrets (Phase 3 035).

use std::fs;

use ide_core::config::ConfigPaths;
use ide_core::settings_catalogue::SettingScope;
use ide_core::{Ide, IdeOptions};

fn ide_with(dir: &tempfile::TempDir, name: &str, settings: &str) -> Ide {
    let config = dir.path().join(name);
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Ide::new(IdeOptions::new(ConfigPaths::at(config)))
}

const SECRET_URL: &str = "https://someone:hunter2@schemas.example.com/s.json";

#[test]
fn an_export_leaves_secrets_out_and_imports_into_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let mut from = ide_with(
        &dir,
        "from",
        &format!(
            "[files.associations]\n\"*.foo\" = \"rust\"\n\n[schemas.associations]\n\"*.x.json\" = \"{SECRET_URL}\"\n"
        ),
    );
    from.set_setting("editor.tab_size", &SettingScope::Application, 2.into())
        .unwrap();
    from.set_setting(
        "editor.tab_size",
        &SettingScope::Language("rust".into()),
        8.into(),
    )
    .unwrap();
    from.set_setting(
        "startup.mode",
        &SettingScope::Application,
        "reopenLast".into(),
    )
    .unwrap();
    from.set_keybinding("file.save", Some("Ctrl+Alt+S"))
        .unwrap();

    let export = from.export_settings().unwrap();
    assert!(!export.text.contains("hunter2"), "{}", export.text);
    assert!(!export.text.contains("someone"), "{}", export.text);
    assert_eq!(export.omitted.len(), 1, "{:?}", export.omitted);
    assert!(export.omitted[0].0.starts_with("schemas.associations"));
    assert!(export.text.contains("Left out: schemas.associations"));
    // Chords are stored with the platform's primary modifier.
    let chord = if cfg!(target_os = "macos") {
        "Cmd+Alt+S"
    } else {
        "Ctrl+Alt+S"
    };
    for expected in ["tab_size = 2", "tab_size = 8", "reopenLast", chord, "*.foo"] {
        assert!(
            export.text.contains(expected),
            "{expected}: {}",
            export.text
        );
    }

    // Written only to a new file.
    let file = dir.path().join("exported.toml");
    from.export_settings_to(&file).unwrap();
    assert!(from.export_settings_to(&file).is_err(), "never replaced");

    let mut to = ide_with(&dir, "to", "");
    let report = to
        .import_settings(&fs::read_to_string(&file).unwrap())
        .unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    for key in [
        "editor.tab_size",
        "language.rust.tab_size",
        "startup.mode",
        "keybindings.file.save",
        "files.associations.*.foo",
    ] {
        assert!(report.applied.iter().any(|k| k == key), "{key}: {report:?}");
    }
    assert_eq!(
        to.setting("editor.tab_size", &SettingScope::Language("rust".into()))
            .unwrap()
            .effective,
        serde_json::json!(8)
    );
    // The same settings, less what was left out.
    let left_out = format!(
        "# Left out: {} ({})\n",
        export.omitted[0].0, export.omitted[0].1
    );
    assert_eq!(
        to.export_settings().unwrap().text,
        export.text.replace(&left_out, "")
    );

    // Importing again changes nothing.
    let again = to
        .import_settings(&fs::read_to_string(&file).unwrap())
        .unwrap();
    assert!(again.applied.is_empty(), "{again:?}");
    assert!(again.unchanged >= 5);
}

#[test]
fn import_skips_what_it_must_not_change_and_what_does_not_validate() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_with(&dir, "c", "");
    let before = ide
        .setting("editor.tab_size", &SettingScope::Application)
        .unwrap();
    let report = ide
        .import_settings(
            "enabled_extensions = [\"acme.evil\"]\nunknown_thing = 1\n\n[workspace_extensions.\"/x\"]\nenabled = [\"acme.evil\"]\n\n[editor]\ntab_size = 999\ninsert_spaces = false\n\n[toolchains]\nsources = [\"https://example.com\"]\n\n[keybindings]\n\"no.such.command\" = \"Ctrl+Q\"\n",
        )
        .unwrap();
    let skipped: Vec<&str> = report.skipped.iter().map(|(k, _)| k.as_str()).collect();
    for key in [
        "enabled_extensions",
        "workspace_extensions./x.enabled",
        "unknown_thing",
        "editor.tab_size",
        "toolchains.sources",
        "keybindings.no.such.command",
    ] {
        assert!(skipped.contains(&key), "{key}: {report:?}");
    }
    assert_eq!(report.applied, ["editor.insert_spaces"]);
    assert_eq!(
        ide.setting("editor.tab_size", &SettingScope::Application)
            .unwrap(),
        before
    );
    assert!(ide.import_settings("not = [valid").is_err());
    assert!(
        ide.import_settings(&"# x\n".repeat(100_000)).is_err(),
        "bounded"
    );
}

/// Importing from a picked file (NF-R26): bounded, a file only, text.
#[test]
fn settings_import_from_a_file_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_with(&dir, "to", "");
    let file = dir.path().join("export.toml");
    fs::write(&file, "[editor]\ntab_size = 3\n").unwrap();
    ide.import_settings_from(&file).unwrap();
    assert_eq!(ide.settings().editor.tab_size, 3);
    let big = dir.path().join("big.toml");
    fs::write(
        &big,
        "#".repeat(ide_core::settings_transfer::MAX_IMPORT_BYTES + 1),
    )
    .unwrap();
    assert!(
        ide.import_settings_from(&big)
            .unwrap_err()
            .contains("larger")
    );
    assert!(ide.import_settings_from(dir.path()).is_err());
    let binary = dir.path().join("bin.toml");
    fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(
        ide.import_settings_from(&binary)
            .unwrap_err()
            .contains("UTF-8")
    );
}
