//! Extension settings in the host (EM-004A, ADR 0074): any extension's
//! settings, enabled or disabled, read, written and reset without
//! activating it; values per declared scope in the user's settings; role
//! bound colours as appearance overrides; atomic persistence before the
//! running state changes; one invalidation naming only changed keys.

use std::fs;
use std::path::PathBuf;

use ide_core::config::ConfigPaths;
use ide_core::extensions::{ExtensionState, Lifecycle};
use ide_core::extensions::{SettingData, SettingError, SettingLayer};
use ide_core::invalidations::Invalidation;
use ide_core::{Ide, IdeOptions};

const GUIDES: &str = r##"manifest_version = 5
id = "sorite.guides"
name = "Guides"
version = "1.0.0"
activation = ["onLanguage:rust"]

[host]
api = "^0.1"

[[contributes.setting_groups]]
id = "guides"
title = "Guides"

[[contributes.settings]]
id = "style"
title = "Guide style"
group = "guides"
scopes = ["workspace", "language"]
value = { enum = { default = "line", values = ["line", "band"] } }

[[contributes.settings]]
id = "opacity"
title = "Band opacity"
group = "guides"
visible_when = { setting = "style", equals = "band" }
value = { integer = { default = 40, min = 10, max = 100, step = 10, slider = true } }
"##;

const INDENTS: &str = r##"manifest_version = 5
id = "sorite.rainbow-indents"
name = "Rainbow Indents"
version = "1.0.0"
activation = ["onLanguage:rust"]

[host]
api = "^0.1"

[[contributes.settings]]
id = "colours"
title = "Nesting colours"
value = { colour_sequence = { role = "editor.indentNesting" } }

[[contributes.settings]]
id = "first"
title = "First level"
value = { colour = { role = "editor.indentNesting.1" } }
"##;

const GENERIC: &str = r##"manifest_version = 5
id = "sorite.generic"
name = "Generic"
version = "1.0.0"
activation = ["onLanguage:rust"]

[host]
api = "^0.1"

[[contributes.settings]]
id = "level"
title = "Level"
value = { integer = { default = 1, min = 0, max = 5 } }
"##;

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        config,
        _dir: dir,
    }
}

fn ide(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![GUIDES.into(), INDENTS.into(), GENERIC.into()];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.work).unwrap();
    ide
}

const DISABLED: &str = "disabled_extensions = [\"sorite.guides\", \"sorite.rainbow-indents\"]\n";

fn settings_text(f: &Fixture) -> String {
    fs::read_to_string(f.config.join("settings.toml")).unwrap()
}

fn inactive(ide: &Ide, id: &str) -> bool {
    let record = ide.extensions().get(id).unwrap();
    record.state == ExtensionState::Disabled && record.lifecycle != Lifecycle::Active
}

#[test]
fn disabled_extensions_are_read_written_and_reset_without_activation() {
    let f = fixture(DISABLED);
    let mut ide = ide(&f);
    assert!(inactive(&ide, "sorite.guides"));
    ide.take_invalidations();

    let view = ide
        .extension_settings_view("sorite.guides", Some("rust"), "")
        .unwrap();
    assert!(!view.enabled);
    assert_eq!(view.total, 2);
    assert!(!view.field("opacity").unwrap().visible);

    ide.set_extension_setting(
        "sorite.guides",
        "style",
        SettingLayer::Language("rust".into()),
        SettingData::Text("band".into()),
    )
    .unwrap();
    let marks = ide.take_invalidations();
    assert!(marks.contains(&Invalidation::ExtensionSettings {
        extension: "sorite.guides".into(),
        keys: vec!["style".into()],
    }));
    assert!(!marks.contains(&Invalidation::Extensions));
    assert!(inactive(&ide, "sorite.guides"));

    let style = ide
        .extension_setting("sorite.guides", "style", Some("rust"))
        .unwrap();
    assert_eq!(style.value, SettingData::Text("band".into()));
    assert_eq!(style.source, SettingLayer::Language("rust".into()));
    // Another language inherits the default.
    let other = ide
        .extension_setting("sorite.guides", "style", Some("python"))
        .unwrap();
    assert_eq!(other.source, SettingLayer::Default);
    // visible_when follows the language's value.
    let view = ide
        .extension_settings_view("sorite.guides", Some("rust"), "")
        .unwrap();
    assert!(view.field("opacity").unwrap().visible);
    assert!(settings_text(&f).contains("[extensions.\"sorite.guides\".language.rust]"));

    assert!(
        ide.reset_extension_setting(
            "sorite.guides",
            "style",
            SettingLayer::Language("rust".into())
        )
        .unwrap()
    );
    assert!(
        !ide.reset_extension_setting(
            "sorite.guides",
            "style",
            SettingLayer::Language("rust".into())
        )
        .unwrap()
    );
    assert!(!settings_text(&f).contains("[extensions"));
    assert!(inactive(&ide, "sorite.guides"));
}

#[test]
fn writes_respect_declared_scopes_and_are_validated() {
    let f = fixture("");
    let mut ide = ide(&f);
    ide.take_invalidations();
    let before = settings_text(&f);
    for (key, layer, value, expected) in [
        (
            "opacity",
            SettingLayer::Language("rust".into()),
            SettingData::Integer(50),
            SettingError::ScopeNotDeclared("a language"),
        ),
        (
            "opacity",
            SettingLayer::User,
            SettingData::Integer(55),
            SettingError::OffStep {
                value: 55,
                step: 10,
                min: 10,
            },
        ),
        (
            "style",
            SettingLayer::Workspace,
            SettingData::Text("dots".into()),
            SettingError::NotAChoice("dots".into()),
        ),
        (
            "nope",
            SettingLayer::User,
            SettingData::Bool(true),
            SettingError::UnknownSetting("nope".into()),
        ),
    ] {
        assert_eq!(
            ide.set_extension_setting("sorite.guides", key, layer, value),
            Err(expected)
        );
    }
    assert_eq!(
        ide.set_extension_setting(
            "acme.none",
            "x",
            SettingLayer::User,
            SettingData::Bool(true)
        ),
        Err(SettingError::UnknownExtension("acme.none".into()))
    );
    // Refused writes change nothing and mark nothing.
    assert_eq!(settings_text(&f), before);
    assert!(ide.take_invalidations().is_empty());

    // The workspace layer is keyed by the workspace's identity and wins
    // over the user's value.
    ide.set_extension_setting(
        "sorite.guides",
        "style",
        SettingLayer::User,
        SettingData::Text("band".into()),
    )
    .unwrap();
    ide.set_extension_setting(
        "sorite.guides",
        "style",
        SettingLayer::Workspace,
        SettingData::Text("line".into()),
    )
    .unwrap();
    let style = ide
        .extension_setting("sorite.guides", "style", None)
        .unwrap();
    assert_eq!(style.source, SettingLayer::Workspace);
    assert_eq!(
        style.stored_in,
        [SettingLayer::Workspace, SettingLayer::User]
    );
    let text = settings_text(&f);
    assert!(text.contains(&f.work.display().to_string()), "{text}");
}

#[test]
fn a_failed_save_changes_neither_the_file_nor_the_running_state() {
    let f = fixture("");
    let mut ide = ide(&f);
    ide.take_invalidations();
    // The settings file cannot be replaced: a directory stands in its place.
    let path = f.config.join("settings.toml");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let result = ide.set_extension_setting(
        "sorite.guides",
        "opacity",
        SettingLayer::User,
        SettingData::Integer(70),
    );
    assert!(
        matches!(result, Err(SettingError::Persist(_))),
        "{result:?}"
    );
    let opacity = ide
        .extension_setting("sorite.guides", "opacity", None)
        .unwrap();
    assert_eq!(opacity.value, SettingData::Integer(40));
    assert!(ide.settings().extensions.is_empty());
    assert!(ide.take_invalidations().is_empty());
    assert!(path.is_dir());
}

#[test]
fn a_written_value_survives_a_restart() {
    // A crash after the write and before anything else: the next start
    // reads the persisted value.
    let f = fixture("");
    {
        let mut ide = ide(&f);
        ide.set_extension_setting(
            "sorite.guides",
            "style",
            SettingLayer::Workspace,
            SettingData::Text("band".into()),
        )
        .unwrap();
    }
    let ide = ide(&f);
    let style = ide
        .extension_setting("sorite.guides", "style", None)
        .unwrap();
    assert_eq!(
        (style.value, style.source),
        (SettingData::Text("band".into()), SettingLayer::Workspace)
    );
}

#[test]
fn two_sessions_writing_keep_the_last_complete_file() {
    // Concurrent writers (two sessions on one configuration) never leave a
    // partial file: each write replaces it whole, so the file always holds
    // one session's complete settings.
    let f = fixture("");
    let mut a = ide(&f);
    let mut b = ide(&f);
    a.set_extension_setting(
        "sorite.guides",
        "opacity",
        SettingLayer::User,
        SettingData::Integer(20),
    )
    .unwrap();
    b.set_extension_setting(
        "sorite.guides",
        "opacity",
        SettingLayer::User,
        SettingData::Integer(30),
    )
    .unwrap();
    let text = settings_text(&f);
    let parsed: ide_core::config::Settings = toml::from_str(&text).unwrap();
    let stored = &parsed.extensions["sorite.guides"].settings["opacity"];
    assert_eq!(stored.as_integer(), Some(30));
}

#[test]
fn bound_colours_are_appearance_overrides_and_reset_all_is_scoped() {
    let f = fixture(DISABLED);
    let mut ide = ide(&f);
    assert!(inactive(&ide, "sorite.rainbow-indents"));
    ide.take_invalidations();
    let colours: Vec<String> = (1..=6).map(|n| format!("#00000{n}")).collect();
    ide.set_extension_setting(
        "sorite.rainbow-indents",
        "colours",
        SettingLayer::User,
        SettingData::List(colours.clone()),
    )
    .unwrap();
    let marks = ide.take_invalidations();
    assert!(marks.contains(&Invalidation::Appearance { slot: None }));
    let overrides = &ide.settings().appearance.overrides.colours;
    assert_eq!(overrides.len(), 6);
    assert_eq!(overrides["editor.indentNesting.6"], "#000006");
    // No second store: the extension table stays empty.
    assert!(ide.settings().extensions.is_empty());
    // Only user scope.
    assert_eq!(
        ide.set_extension_setting(
            "sorite.rainbow-indents",
            "colours",
            SettingLayer::Workspace,
            SettingData::List(colours.clone()),
        ),
        Err(SettingError::ScopeNotDeclared("a workspace"))
    );
    // The view shows the overrides as the user's value.
    let view = ide
        .extension_settings_view("sorite.rainbow-indents", None, "")
        .unwrap();
    let field = view.field("colours").unwrap();
    assert_eq!(field.source, SettingLayer::User);
    assert_eq!(field.preview, colours);
    assert_eq!(
        view.field("first").unwrap().value,
        SettingData::Text("#000001".into())
    );
    // Resetting the single colour removes only its override; the theme's
    // colour is never copied in.
    assert!(
        ide.reset_extension_setting("sorite.rainbow-indents", "first", SettingLayer::User)
            .unwrap()
    );
    let overrides = &ide.settings().appearance.overrides.colours;
    assert_eq!(overrides.len(), 5);
    assert!(!overrides.contains_key("editor.indentNesting.1"));

    // Reset all removes this extension's values (including values of
    // settings it no longer declares) and its roles, nothing else.
    ide.set_extension_setting(
        "sorite.guides",
        "opacity",
        SettingLayer::User,
        SettingData::Integer(90),
    )
    .unwrap();
    let mut settings = ide.settings().clone();
    let mut appearance = settings.appearance.clone();
    appearance.overrides.names.insert(
        "Makefile".into(),
        ide_core::appearance::AssetSpec {
            glyph: "file".into(),
            badge: None,
            tint: None,
        },
    );
    ide.set_appearance(appearance).unwrap();
    settings = ide.settings().clone();
    assert!(!settings.appearance.overrides.names.is_empty());
    ide.reset_extension_settings("sorite.rainbow-indents")
        .unwrap();
    let after = ide.settings();
    assert!(after.appearance.overrides.colours.is_empty());
    assert_eq!(
        after.appearance.overrides.names,
        settings.appearance.overrides.names
    );
    assert!(after.extensions.contains_key("sorite.guides"));
    ide.reset_extension_settings("sorite.guides").unwrap();
    assert!(ide.settings().extensions.is_empty());
    assert!(inactive(&ide, "sorite.rainbow-indents"));
}

#[test]
fn safety_roles_and_unknown_roles_cannot_be_overridden() {
    let f = fixture("");
    let mut ide = ide(&f);
    for role in [
        "safety.trust",
        "editor.background",
        "editor.indentNesting.7",
    ] {
        let mut appearance = ide.settings().appearance.clone();
        appearance
            .overrides
            .colours
            .insert(role.into(), "#ff0000".into());
        assert!(ide.set_appearance(appearance).is_err(), "{role}");
    }
    let mut appearance = ide.settings().appearance.clone();
    appearance
        .overrides
        .colours
        .insert("editor.bracketNesting.2".into(), "#ff0000".into());
    ide.set_appearance(appearance).unwrap();
}

#[test]
fn values_under_an_old_id_are_read_and_moved_on_write() {
    let f = fixture("[extensions.\"axiom.generic\".settings]\nlevel = 3\n");
    let mut ide = ide(&f);
    let level = ide
        .extension_setting("axiom.generic", "level", None)
        .unwrap();
    assert_eq!(level.value, SettingData::Integer(3));
    let level = ide
        .extension_setting("sorite.generic", "level", None)
        .unwrap();
    assert_eq!(level.value, SettingData::Integer(3));
    ide.set_extension_setting(
        "sorite.generic",
        "level",
        SettingLayer::User,
        SettingData::Integer(4),
    )
    .unwrap();
    let text = settings_text(&f);
    assert!(!text.contains("axiom.generic"), "{text}");
    assert!(
        text.contains("[extensions.\"sorite.generic\".settings]"),
        "{text}"
    );
}

#[test]
fn a_stored_value_that_no_longer_fits_is_ignored_with_a_note() {
    let f = fixture("[extensions.\"sorite.guides\".settings]\nopacity = 500\nremoved = true\n");
    let ide = ide(&f);
    let opacity = ide
        .extension_setting("sorite.guides", "opacity", None)
        .unwrap();
    assert_eq!(opacity.value, SettingData::Integer(40));
    assert!(opacity.note.unwrap().contains("500 is outside 10 to 100"));
    let view = ide
        .extension_settings_view("sorite.guides", None, "")
        .unwrap();
    assert_eq!(view.ignored, ["removed"]);
    // The file is untouched by reading.
    assert!(settings_text(&f).contains("opacity = 500"));
}
