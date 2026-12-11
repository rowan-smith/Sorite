//! Extension settings (EM-004A, ADR 0074): format 5 declarations, their
//! validation, value validation, scope precedence, upgrades, the settings
//! view (groups, order, search, `visible_when`, previews) and role-bound
//! colours.

use std::collections::{BTreeMap, BTreeSet};

use ide_extensions::settings::{bound_roles, check_layer, effective, validate};
use ide_extensions::{
    ExtensionRegistry, ExtensionSettingValues, ExtensionSettingsView, ExtensionSource, Grants,
    Installations, SettingControl, SettingData, SettingError, SettingLayer, SettingValue,
    SettingsContext, check,
};

fn manifest(version: u32, id: &str, tables: &str) -> String {
    format!(
        "manifest_version = {version}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n\n[host]\napi = \"^0.1\"\n{tables}"
    )
}

fn errors(source: &str) -> Vec<String> {
    let (_, problems) = check(source);
    problems
        .into_iter()
        .filter(|p| !p.warning)
        .map(|p| format!("{}: {}", p.path, p.error))
        .collect()
}

const RICH: &str = r##"
[[contributes.setting_groups]]
id = "guides"
title = "Guides"
order = 2

[[contributes.setting_groups]]
id = "colours"
title = "Colours"
order = 1

[[contributes.settings]]
id = "enabled_in_diff"
title = "Show in diff views"
value = { bool = { default = true } }

[[contributes.settings]]
id = "style"
title = "Guide style"
group = "guides"
order = 1
value = { enum = { default = "line", values = ["line", "band"] } }
scopes = ["workspace", "language"]

[[contributes.settings]]
id = "opacity"
title = "Band opacity"
description = "How strongly bands are drawn"
group = "guides"
order = 2
visible_when = { setting = "style", equals = "band" }
value = { integer = { default = 40, min = 10, max = 100, step = 10, slider = true } }
scopes = ["workspace"]

[[contributes.settings]]
id = "palette"
title = "Palette"
group = "colours"
value = { colour_sequence = { default = ["#ff0000", "#00ff00", "#0000ff"] } }

[[contributes.settings]]
id = "accent"
title = "Accent"
group = "colours"
value = { colour = { default = "#123456" } }

[[contributes.settings]]
id = "words"
title = "Ignored words"
value = { list = { default = ["a"], max_items = 4, max_length = 8, reorderable = true } }
"##;

fn context<'a>(
    workspace: Option<&'a str>,
    language: Option<&'a str>,
    colours: &'a BTreeMap<String, String>,
    theme: &'a BTreeMap<String, String>,
) -> SettingsContext<'a> {
    SettingsContext {
        workspace,
        language,
        colours,
        theme_colours: theme,
        dark: true,
    }
}

#[test]
fn format_5_settings_are_refused_in_older_formats_and_accepted_in_5() {
    let v5 = manifest(5, "acme.guides", RICH);
    assert_eq!(errors(&v5), Vec::<String>::new());
    let v4 = manifest(4, "acme.guides", RICH);
    let found = errors(&v4);
    assert!(
        found
            .iter()
            .any(|e| e.starts_with("contributes.setting_groups:")
                && e.contains("needs manifest_version 5")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .filter(|e| e.contains("needs manifest_version 5"))
            .count()
            >= 5,
        "{found:?}"
    );
    // A format 4 manifest without them is unchanged.
    let plain = manifest(
        4,
        "acme.plain",
        "[[contributes.settings]]\nid = \"n\"\ntitle = \"N\"\nvalue = { integer = { default = 1, min = 0, max = 3 } }\nscope = \"workspace\"\n",
    );
    assert_eq!(errors(&plain), Vec::<String>::new());
    // The new value types read as declared.
    let (parsed, _) = check(&v5);
    let parsed = parsed.unwrap();
    let opacity = &parsed.contributes.settings[2];
    assert_eq!(
        opacity.value,
        SettingValue::Integer {
            default: 40,
            min: 10,
            max: 100,
            step: Some(10),
            slider: true
        }
    );
    assert_eq!(
        ide_extensions::settings::control(&opacity.value),
        SettingControl::Number {
            min: 10,
            max: 100,
            step: 10,
            slider: true
        }
    );
}

#[test]
fn bad_declarations_have_meaningful_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\ngroup = \"nope\"\nvalue = { bool = { default = true } }\n",
            "no setting group `nope`",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nscope = \"workspace\"\nscopes = [\"language\"]\nvalue = { bool = { default = true } }\n",
            "not both",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nscopes = [\"language\", \"language\"]\nvalue = { bool = { default = true } }\n",
            "listed twice",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { colour_sequence = { role = \"editor.bracketNesting\" } }\n",
            "not a role sequence this extension owns",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { colour = { role = \"safety.trust\" } }\n",
            "not a colour role this extension owns",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { colour = { default = \"red\" } }\n",
            "not #rrggbb",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { colour = {} }\n",
            "give a default or a role",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { colour_sequence = { default = [\"#000000\"] } }\n",
            "2 to 12 colours",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { integer = { default = 1, min = 0, max = 3, step = 0 } }\n",
            "step 0",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvalue = { bool = { default = true } }\n[[contributes.settings]]\nid = \"b\"\ntitle = \"B\"\nvisible_when = { setting = \"a\", equals = 3 }\nvalue = { bool = { default = true } }\n",
            "compared with a value of its type",
        ),
        (
            "[[contributes.settings]]\nid = \"b\"\ntitle = \"B\"\nvisible_when = { setting = \"b\", equals = true }\nvalue = { bool = { default = true } }\n",
            "another toggle",
        ),
        (
            "[[contributes.settings]]\nid = \"a\"\ntitle = \"A\"\nvisible_when = { setting = \"b\", equals = true }\nvalue = { bool = { default = true } }\n[[contributes.settings]]\nid = \"b\"\ntitle = \"B\"\nvisible_when = { setting = \"a\", equals = true }\nvalue = { bool = { default = true } }\n",
            "itself conditional",
        ),
        (
            "[[contributes.settings]]\nid = \"api_key\"\ntitle = \"Key\"\nvalue = { string = { default = \"\", max_length = 64 } }\n",
            "credential store",
        ),
        (
            "[[contributes.settings]]\nid = \"auth\"\ntitle = \"Access Token\"\nvalue = { string = { default = \"\", max_length = 64 } }\n",
            "credential store",
        ),
        (
            "[[contributes.setting_groups]]\nid = \"g\"\ntitle = \"G\"\n[[contributes.setting_groups]]\nid = \"g\"\ntitle = \"Again\"\n",
            "duplicate setting group id `g`",
        ),
    ];
    for (tables, expected) in cases {
        let found = errors(&manifest(5, "acme.bad", tables));
        assert!(
            found.iter().any(|e| e.contains(expected)),
            "expected `{expected}` for\n{tables}\ngot {found:?}"
        );
    }
    // Only text settings are checked for credential names.
    let fine = manifest(
        5,
        "acme.ai",
        "[[contributes.settings]]\nid = \"max_tokens\"\ntitle = \"Max tokens\"\nvalue = { integer = { default = 1, min = 1, max = 9 } }\n",
    );
    assert_eq!(errors(&fine), Vec::<String>::new());
}

#[test]
fn role_bound_colours_are_user_only_and_owned() {
    let bound = "[[contributes.settings]]\nid = \"colours\"\ntitle = \"Colours\"\nvalue = { colour_sequence = { role = \"editor.bracketNesting\" } }\n";
    assert_eq!(
        errors(&manifest(5, "sorite.rainbow-brackets", bound)),
        Vec::<String>::new()
    );
    // Another extension cannot bind them.
    assert!(!errors(&manifest(5, "sorite.rainbow-indents", bound)).is_empty());
    // Not a workspace or language setting.
    let scoped = format!("{bound}scopes = [\"workspace\"]\n");
    assert!(
        errors(&manifest(5, "sorite.rainbow-brackets", &scoped))
            .iter()
            .any(|e| e.contains("user setting only"))
    );
    // A default is the theme's, never declared.
    let with_default = "[[contributes.settings]]\nid = \"c\"\ntitle = \"C\"\nvalue = { colour = { role = \"editor.bracketNesting.1\", default = \"#000000\" } }\n";
    assert!(
        errors(&manifest(5, "sorite.rainbow-brackets", with_default))
            .iter()
            .any(|e| e.contains("from the theme"))
    );
}

#[test]
fn values_are_validated_with_typed_messages() {
    let int = SettingValue::Integer {
        default: 40,
        min: 10,
        max: 100,
        step: Some(10),
        slider: false,
    };
    assert_eq!(
        validate(&int, &SettingData::Integer(50)),
        Ok(SettingData::Integer(50))
    );
    assert_eq!(
        validate(&int, &SettingData::Integer(55))
            .unwrap_err()
            .to_string(),
        "55 is not a multiple of 10 from 10"
    );
    assert!(matches!(
        validate(&int, &SettingData::Integer(101)),
        Err(SettingError::OutOfRange { .. })
    ));
    assert_eq!(
        validate(&int, &SettingData::Text("5".into()))
            .unwrap_err()
            .to_string(),
        "expected a whole number"
    );
    let seq = SettingValue::ColourSequence {
        default: vec![],
        role: Some("editor.indentNesting".into()),
    };
    assert_eq!(
        validate(&seq, &SettingData::List(vec!["#FFFFFF".into(); 6])),
        Ok(SettingData::List(vec!["#ffffff".into(); 6]))
    );
    assert_eq!(
        validate(&seq, &SettingData::List(vec!["#ffffff".into(); 5]))
            .unwrap_err()
            .to_string(),
        "give 6 to 6 colours"
    );
    assert!(matches!(
        validate(&seq, &SettingData::List(vec!["blue".into(); 6])),
        Err(SettingError::NotAColour(_))
    ));
    let list = SettingValue::List {
        default: vec![],
        max_items: 2,
        max_length: 3,
        reorderable: true,
    };
    assert!(matches!(
        validate(&list, &SettingData::List(vec!["a".into(); 3])),
        Err(SettingError::TooManyItems(2))
    ));
    assert!(matches!(
        validate(&list, &SettingData::List(vec!["abcd".into()])),
        Err(SettingError::TooLong(3))
    ));
}

fn rich_registry() -> ExtensionRegistry {
    let mut registry =
        ExtensionRegistry::with_identity(Installations::default(), Grants::default(), "ws");
    registry.add(
        ExtensionSource::Bundled,
        &manifest(5, "sorite.guides", RICH),
        &BTreeSet::new(),
    );
    registry.add(
        ExtensionSource::Bundled,
        &manifest(
            5,
            "sorite.rainbow-indents",
            "[[contributes.settings]]\nid = \"colours\"\ntitle = \"Nesting colours\"\nvalue = { colour_sequence = { role = \"editor.indentNesting\" } }\n",
        ),
        &BTreeSet::from(["sorite.rainbow-indents".to_owned()]),
    );
    registry
}

#[test]
fn precedence_follows_declared_scopes_only() {
    let registry = rich_registry();
    let record = registry.get("sorite.guides").unwrap();
    let declared = &record.manifest.as_ref().unwrap().contributes.settings;
    let style = &declared[1]; // workspace + language
    let opacity = &declared[2]; // workspace only
    let empty = BTreeMap::new();

    let mut stored = ExtensionSettingValues::default();
    let put = |s: &mut ExtensionSettingValues, layer: SettingLayer, key: &str, v: &str| {
        s.set(&layer, "ws", key, toml::Value::String(v.into()))
            .unwrap()
    };
    put(&mut stored, SettingLayer::User, "style", "band");
    let cx = context(Some("ws"), Some("rust"), &empty, &empty);
    let e = effective(style, Some(&stored), &cx);
    assert_eq!(
        (e.value, e.source),
        (SettingData::Text("band".into()), SettingLayer::User)
    );

    put(
        &mut stored,
        SettingLayer::Language("rust".into()),
        "style",
        "line",
    );
    assert_eq!(
        effective(style, Some(&stored), &cx).source,
        SettingLayer::Language("rust".into())
    );
    put(&mut stored, SettingLayer::Workspace, "style", "band");
    assert_eq!(
        effective(style, Some(&stored), &cx).source,
        SettingLayer::Workspace
    );
    put(
        &mut stored,
        SettingLayer::WorkspaceLanguage("rust".into()),
        "style",
        "line",
    );
    let e = effective(style, Some(&stored), &cx);
    assert_eq!(e.source, SettingLayer::WorkspaceLanguage("rust".into()));
    assert_eq!(e.stored_in.len(), 4);
    // Another language skips the language layers.
    let python = context(Some("ws"), Some("python"), &empty, &empty);
    assert_eq!(
        effective(style, Some(&stored), &python).source,
        SettingLayer::Workspace
    );
    // Without a workspace the workspace layers do not apply.
    let alone = context(None, Some("rust"), &empty, &empty);
    assert_eq!(
        effective(style, Some(&stored), &alone).source,
        SettingLayer::Language("rust".into())
    );

    // `opacity` declares no language scope: a language value is ignored,
    // and writing one is refused.
    stored
        .set(
            &SettingLayer::Language("rust".into()),
            "ws",
            "opacity",
            toml::Value::Integer(90),
        )
        .unwrap();
    assert_eq!(
        effective(opacity, Some(&stored), &cx).source,
        SettingLayer::Default
    );
    assert_eq!(
        check_layer(opacity, &SettingLayer::Language("rust".into()), &cx),
        Err(SettingError::ScopeNotDeclared("a language"))
    );
    assert_eq!(
        check_layer(opacity, &SettingLayer::Workspace, &alone),
        Err(SettingError::NoWorkspace)
    );
    assert!(check_layer(opacity, &SettingLayer::Workspace, &cx).is_ok());
}

#[test]
fn upgrades_ignore_values_that_no_longer_fit() {
    let registry = rich_registry();
    let record = registry.get("sorite.guides").unwrap();
    let declared = &record.manifest.as_ref().unwrap().contributes.settings;
    let opacity = &declared[2];
    let empty = BTreeMap::new();
    let cx = context(Some("ws"), None, &empty, &empty);
    let mut stored = ExtensionSettingValues::default();
    // Out of range in the workspace, retyped in user settings.
    stored
        .set(
            &SettingLayer::Workspace,
            "ws",
            "opacity",
            toml::Value::Integer(500),
        )
        .unwrap();
    stored
        .set(
            &SettingLayer::User,
            "ws",
            "opacity",
            toml::Value::String("high".into()),
        )
        .unwrap();
    // A setting the extension no longer declares.
    stored
        .set(
            &SettingLayer::User,
            "ws",
            "removed",
            toml::Value::Boolean(true),
        )
        .unwrap();
    let e = effective(opacity, Some(&stored), &cx);
    assert_eq!(e.value, SettingData::Integer(40));
    assert_eq!(e.source, SettingLayer::Default);
    assert_eq!(
        e.note.as_deref(),
        Some("the value in a workspace is ignored: 500 is outside 10 to 100")
    );
    let view =
        ExtensionSettingsView::build(&registry, "sorite.guides", Some(&stored), &cx, "").unwrap();
    assert_eq!(view.ignored, ["removed"]);
    // A value that is fine in the inherited layer is used.
    stored
        .set(
            &SettingLayer::User,
            "ws",
            "opacity",
            toml::Value::Integer(70),
        )
        .unwrap();
    let e = effective(opacity, Some(&stored), &cx);
    assert_eq!(
        (e.value, e.source),
        (SettingData::Integer(70), SettingLayer::User)
    );
    assert!(e.note.is_some());
}

#[test]
fn the_view_orders_groups_searches_and_applies_visible_when() {
    let registry = rich_registry();
    let empty = BTreeMap::new();
    let cx = context(Some("ws"), None, &empty, &empty);
    let view = ExtensionSettingsView::build(&registry, "sorite.guides", None, &cx, "").unwrap();
    let titles: Vec<(Option<&str>, Vec<&str>)> = view
        .groups
        .iter()
        .map(|g| {
            (
                g.id.as_deref(),
                g.fields.iter().map(|f| f.id.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        titles,
        [
            (None, vec!["enabled_in_diff", "words"]),
            (Some("colours"), vec!["palette", "accent"]),
            (Some("guides"), vec!["style", "opacity"]),
        ]
    );
    assert_eq!((view.total, view.matched), (6, 6));
    assert!(!view.field("opacity").unwrap().visible);
    assert_eq!(
        view.field("palette").unwrap().preview,
        ["#ff0000", "#00ff00", "#0000ff"]
    );
    assert_eq!(
        view.field("style").unwrap().writable,
        [SettingLayer::Workspace, SettingLayer::User]
    );
    assert_eq!(view.field("words").unwrap().key, "sorite.guides/words");

    // `visible_when` follows the effective value.
    let mut stored = ExtensionSettingValues::default();
    stored
        .set(
            &SettingLayer::Workspace,
            "ws",
            "style",
            toml::Value::String("band".into()),
        )
        .unwrap();
    let view =
        ExtensionSettingsView::build(&registry, "sorite.guides", Some(&stored), &cx, "").unwrap();
    assert!(view.field("opacity").unwrap().visible);

    // Search covers titles, descriptions and ids, case-insensitively.
    for (search, expected) in [
        ("STRONGLY", vec!["opacity"]),
        ("guide", vec!["style"]),
        ("enabled_in", vec!["enabled_in_diff"]),
        ("zzz", vec![]),
    ] {
        let view =
            ExtensionSettingsView::build(&registry, "sorite.guides", None, &cx, search).unwrap();
        let ids: Vec<&str> = view.fields().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, expected, "{search}");
        assert_eq!(view.matched, expected.len());
    }
    assert!(ExtensionSettingsView::build(&registry, "acme.none", None, &cx, "").is_none());
}

#[test]
fn bound_colours_read_appearance_overrides_and_theme_defaults_even_when_disabled() {
    let registry = rich_registry();
    let record = registry.get("sorite.rainbow-indents").unwrap();
    assert_eq!(record.state, ide_extensions::ExtensionState::Disabled);
    let declared = &record.manifest.as_ref().unwrap().contributes.settings[0];
    assert_eq!(
        bound_roles(declared),
        (1..=6)
            .map(|n| format!("editor.indentNesting.{n}"))
            .collect::<Vec<_>>()
    );
    let mut colours = BTreeMap::new();
    let theme = BTreeMap::from([("editor.indentNesting.2".to_owned(), "#222222".to_owned())]);
    let cx = context(None, None, &colours, &theme);
    let e = effective(declared, None, &cx);
    assert_eq!(e.source, SettingLayer::Default);
    let SettingData::List(defaults) = &e.default else {
        panic!()
    };
    assert_eq!(defaults[1], "#222222"); // the theme's value
    assert_eq!(defaults[0], "#ffd700"); // the dark fallback
    colours.insert("editor.indentNesting.3".to_owned(), "#333333".to_owned());
    colours.insert("safety.trust".to_owned(), "#000000".to_owned());
    let cx = context(None, None, &colours, &theme);
    let view =
        ExtensionSettingsView::build(&registry, "sorite.rainbow-indents", None, &cx, "").unwrap();
    assert!(!view.enabled);
    let field = view.field("colours").unwrap();
    assert_eq!(field.source, SettingLayer::User);
    assert_eq!(field.preview[2], "#333333");
    assert_eq!(field.preview[1], "#222222");
    assert_eq!(field.writable, [SettingLayer::User]);
    assert_eq!(
        field.control,
        SettingControl::ColourSequence { min: 6, max: 6 }
    );
}

#[test]
fn the_store_is_bounded_and_drops_empty_tables() {
    let mut stored = ExtensionSettingValues::default();
    for i in 0..ide_extensions::settings::MAX_VALUES_PER_LAYER {
        stored
            .set(
                &SettingLayer::User,
                "",
                &format!("k{i}"),
                toml::Value::Boolean(true),
            )
            .unwrap();
    }
    assert_eq!(
        stored.set(
            &SettingLayer::User,
            "",
            "one-more",
            toml::Value::Boolean(true)
        ),
        Err(SettingError::TooManyValues(
            ide_extensions::settings::MAX_VALUES_PER_LAYER
        ))
    );
    // Replacing an existing key is fine.
    stored
        .set(&SettingLayer::User, "", "k0", toml::Value::Boolean(false))
        .unwrap();
    for i in 0..ide_extensions::settings::MAX_SCOPED_TABLES {
        stored
            .set(
                &SettingLayer::Language(format!("l{i}")),
                "",
                "x",
                toml::Value::Boolean(true),
            )
            .unwrap();
    }
    assert!(
        stored
            .set(
                &SettingLayer::Language("more".into()),
                "",
                "x",
                toml::Value::Boolean(true)
            )
            .is_err()
    );
    stored
        .set(
            &SettingLayer::WorkspaceLanguage("rust".into()),
            "ws",
            "x",
            toml::Value::Boolean(true),
        )
        .unwrap();
    assert!(stored.remove(&SettingLayer::WorkspaceLanguage("rust".into()), "ws", "x"));
    assert!(stored.workspace_language.is_empty());
    assert!(!stored.remove(&SettingLayer::Workspace, "ws", "x"));
    // Round trip through TOML.
    let text = toml::to_string(&stored).unwrap();
    let back: ExtensionSettingValues = toml::from_str(&text).unwrap();
    assert_eq!(back, stored);
}
