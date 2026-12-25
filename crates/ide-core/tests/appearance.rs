//! Appearance (NF-R13, ADR 0065): classification from the core's facts,
//! the tiered resolver over the overrides and the built-in packs, the
//! `[appearance]` settings and their invalidations.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::appearance::{AppearanceSettings, AssetSpec, Facts, IconSize, Item};
use ide_core::config::ConfigPaths;
use ide_core::contracts::IconTone;
use ide_core::contracts::appearance::{
    AssetRef, Badge, Classification, Family, Glyph, IconRef, ItemKind, Key, Slot, Tint,
};
use ide_core::invalidations::Invalidation;
use ide_core::languages::lsp::lsp_types::{CompletionItemKind, SymbolKind};
use ide_core::languages::provider::TargetKind;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    for (path, text) in [
        ("Cargo.toml", "[package]\nname = \"demo\"\n"),
        ("Cargo.lock", ""),
        ("src/main.rs", "fn main() {}\n"),
        ("src/api.g.cs", "// generated\n"),
        ("tests/smoke.rs", "#[test] fn t() {}\n"),
        ("README.md", "# demo\n"),
        ("notes.txt", "x\n"),
        ("data.unknownext", "x\n"),
        ("web/app.spec.ts", "x\n"),
        ("web/package.json", "{}\n"),
        ("Db/Migrations/001_init.cs", "x\n"),
        ("node_modules/x/index.js", "x\n"),
        ("target/debug/demo", "x\n"),
        ("build/gen.rs", "x\n"),
        (".gitattributes", "*.g.cs linguist-generated\n"),
        (".gitignore", "/target/\n"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    fs::create_dir_all(root.join(".git")).unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &base)
        .status();
    assert!(init.is_ok_and(|s| s.success()), "git init");
    Fixture {
        _dir: dir,
        root,
        config: base.join("config"),
    }
}

fn open(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn names(ide: &Ide, keys: &[Key]) -> Vec<String> {
    keys.iter()
        .map(|k| ide.appearance().key_name(*k).unwrap())
        .collect()
}

fn icon(ide: &Ide, f: &Fixture, path: &str, open: bool) -> IconRef {
    let full = f.root.join(path);
    let class = ide.classify_path(&full, full.is_dir());
    let parent = full
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    ide.appearance().resolve(
        &class,
        &Item {
            name: full.file_name().unwrap().to_str().unwrap(),
            parent,
            open,
            unreadable: false,
        },
    )
}

fn badge(text: &str, tone: IconTone) -> IconRef {
    IconRef {
        base: AssetRef::Builtin {
            glyph: Glyph::File,
            badge: Some(Badge::new(text).unwrap()),
        },
        tint: Tint::Tone(tone),
        overlay: None,
        placeholder: None,
    }
}

fn glyph(glyph: Glyph) -> IconRef {
    IconRef {
        base: AssetRef::glyph(glyph),
        tint: Tint::Text,
        overlay: None,
        placeholder: None,
    }
}

fn spec(glyph: &str, badge: Option<&str>, tint: Option<&str>) -> AssetSpec {
    AssetSpec {
        glyph: glyph.into(),
        badge: badge.map(Into::into),
        tint: tint.map(Into::into),
    }
}

#[test]
fn classification_comes_from_language_rules_attributes_and_exclusions() {
    let f = fixture();
    let ide = open(&f);
    let class = |p: &str| {
        let full = f.root.join(p);
        let c = ide.classify_path(&full, full.is_dir());
        (
            c.kind,
            names(&ide, c.roles()),
            c.language().map(|l| ide.appearance().key_name(l).unwrap()),
        )
    };
    let lang = |l: &str| Some(format!("language.{l}"));
    // The Rust module's rules: the manifest, the lock file, tests.
    assert_eq!(class("Cargo.toml").1, ["role.build-manifest"]);
    assert_eq!(class("Cargo.lock").1, ["role.lockfile"]);
    assert_eq!(
        class("tests/smoke.rs"),
        (ItemKind::File, vec!["role.test".into()], lang("rust"))
    );
    assert_eq!(class("src/main.rs"), (ItemKind::File, vec![], lang("rust")));
    // Git's `linguist-generated`, and a C# suffix rule, both say generated.
    assert_eq!(class("src/api.g.cs").1, ["role.generated"]);
    // Other modules' rules, and Sorite's own.
    assert_eq!(class("web/app.spec.ts").1, ["role.test"]);
    assert_eq!(class("web/package.json").1, ["role.build-manifest"]);
    assert_eq!(class("Db/Migrations/001_init.cs").1, ["role.migration"]);
    assert_eq!(class("README.md").1, ["role.readme"]);
    assert_eq!(class("notes.txt").1, Vec::<String>::new());
    // Folders: the root, dependencies, and output only where excluded.
    assert_eq!(class("").0, ItemKind::Root);
    assert_eq!(class("node_modules").1, ["folder-role.dependencies"]);
    assert_eq!(class("target").1, ["folder-role.output"]);
    assert_eq!(class("build").1, Vec::<String>::new());
    assert_eq!(class("src").1, ["folder-role.source"]);
    assert_eq!(class("src").2, None);
}

#[test]
fn the_built_in_packs_draw_todays_icons() {
    let f = fixture();
    let ide = open(&f);
    // Language badges (NF-R10) through the language tier.
    assert_eq!(
        icon(&ide, &f, "src/main.rs", false),
        badge("RS", IconTone::Orange)
    );
    assert_eq!(
        icon(&ide, &f, "README.md", false),
        badge("M↓", IconTone::Blue)
    );
    // Roles the built-in file pack does not map fall through to the
    // language: the look is unchanged by classification.
    assert_eq!(
        icon(&ide, &f, "tests/smoke.rs", false),
        badge("RS", IconTone::Orange)
    );
    assert_eq!(
        icon(&ide, &f, "web/package.json", false),
        badge("{}", IconTone::Yellow)
    );
    // Generic files and folders.
    assert_eq!(icon(&ide, &f, "data.unknownext", false), glyph(Glyph::File));
    assert_eq!(icon(&ide, &f, "src", false), glyph(Glyph::Folder));
    assert_eq!(icon(&ide, &f, "src", true), glyph(Glyph::Folder));
    assert_eq!(icon(&ide, &f, "", true), glyph(Glyph::Folder));
    // Unreadable items.
    let class = ide.classify_path(&f.root.join("notes.txt"), false);
    let unreadable = ide.appearance().resolve(
        &class,
        &Item {
            name: "notes.txt",
            unreadable: true,
            ..Item::default()
        },
    );
    assert_eq!(unreadable.base, AssetRef::glyph(Glyph::Alert));
    // Symbols, targets and workbench items use their own slots.
    let a = ide.appearance();
    let class = a.classify(&Facts {
        kind: ItemKind::Symbol,
        symbol: Some(SymbolKind::CLASS),
        ..Facts::default()
    });
    let class_icon = a.resolve(&class, &Item::default());
    assert_eq!(class_icon.tint, Tint::Tone(IconTone::Orange));
    let completion = a.classify(&Facts {
        kind: ItemKind::Symbol,
        completion: Some(CompletionItemKind::KEYWORD),
        ..Facts::default()
    });
    assert_eq!(names(&ide, completion.roles()), ["symbol.keyword"]);
    let unknown = a.classify(&Facts {
        kind: ItemKind::Symbol,
        ..Facts::default()
    });
    assert_eq!(names(&ide, unknown.roles()), ["symbol.text"]);
    let target = a.classify(&Facts {
        kind: ItemKind::Target,
        target: Some(TargetKind::Test),
        ..Facts::default()
    });
    assert_eq!(names(&ide, target.project()), ["target.test"]);
    assert_eq!(
        a.resolve(&target, &Item::default()).base,
        AssetRef::glyph(Glyph::Check)
    );
    assert_eq!(
        a.workbench(Some("run.run"), Glyph::Play),
        glyph(Glyph::Play)
    );
}

#[test]
fn overrides_follow_the_tiers_and_overlays_add_marks() {
    let f = fixture();
    let mut ide = open(&f);
    let before = ide.classify_path(&f.root.join("tests/smoke.rs"), false);
    let mut settings = AppearanceSettings::default();
    let o = &mut settings.overrides;
    o.names
        .insert("CARGO.TOML".into(), spec("box", Some("MF"), Some("orange")));
    o.names
        .insert("tests/smoke.rs".into(), spec("bug", None, None));
    o.extensions.insert("rs".into(), spec("code", None, None));
    o.extensions
        .insert("spec.ts".into(), spec("eye", None, None));
    o.extensions.insert("ts".into(), spec("code", None, None));
    o.folders
        .insert("src".into(), spec("folder", Some("S"), None));
    o.folders
        .insert("src.open".into(), spec("files", None, None));
    o.map
        .insert("role.test".into(), spec("check", None, Some("green")));
    o.map
        .insert("language.markdown".into(), spec("info", None, None));
    o.overlays
        .insert("role.generated".into(), spec("sparkle", None, None));
    ide.take_invalidations();
    ide.set_appearance(settings.clone()).unwrap();
    assert!(
        ide.take_invalidations()
            .contains(&Invalidation::Appearance { slot: None })
    );
    assert!(
        ide.appearance().diagnostics().is_empty(),
        "{:?}",
        ide.appearance().diagnostics()
    );

    // Tier 2 (name, without case) wins over the role and the language.
    let cargo = icon(&ide, &f, "Cargo.toml", false);
    assert_eq!(
        cargo.base,
        AssetRef::Builtin {
            glyph: Glyph::Box,
            badge: Some(Badge::new("MF").unwrap())
        }
    );
    // Tier 1 (name with parent) beats tier 3.
    assert_eq!(
        icon(&ide, &f, "tests/smoke.rs", false).base,
        AssetRef::glyph(Glyph::Bug)
    );
    // Tier 3 (role) beats tier 4 (compound extension) and tier 5.
    let spec_ts = icon(&ide, &f, "web/app.spec.ts", false);
    assert_eq!(spec_ts.base, AssetRef::glyph(Glyph::Check));
    assert_eq!(spec_ts.tint, Tint::Tone(IconTone::Green));
    // Tier 5 (extension) beats tier 6 (language).
    assert_eq!(
        icon(&ide, &f, "src/main.rs", false).base,
        AssetRef::glyph(Glyph::Code)
    );
    // Tier 6 (language) from the overrides beats the built-in badge.
    assert_eq!(
        icon(&ide, &f, "README.md", false).base,
        AssetRef::glyph(Glyph::Info)
    );
    // Folders: the `.open` entry when expanded.
    assert_eq!(
        icon(&ide, &f, "src", true).base,
        AssetRef::glyph(Glyph::Files)
    );
    assert!(matches!(
        icon(&ide, &f, "src", false).base,
        AssetRef::Builtin {
            glyph: Glyph::Folder,
            badge: Some(_)
        }
    ));
    // A role listed as an overlay does not stop the walk: the generated
    // C# file keeps its language badge and gets the mark.
    let generated = icon(&ide, &f, "src/api.g.cs", false);
    assert_eq!(generated.base, badge("C#", IconTone::Green).base);
    assert_eq!(generated.overlay, Some(AssetRef::glyph(Glyph::Sparkle)));

    // Classification does not depend on the selected look.
    assert_eq!(
        ide.classify_path(&f.root.join("tests/smoke.rs"), false),
        before
    );

    // High contrast draws tones in the text role.
    settings.high_contrast = true;
    ide.set_appearance(settings).unwrap();
    assert_eq!(icon(&ide, &f, "web/app.spec.ts", false).tint, Tint::Text);
    assert_eq!(icon(&ide, &f, "data.unknownext", false), glyph(Glyph::File));
}

#[test]
fn bad_overrides_and_missing_packs_fall_back_and_are_reported() {
    let f = fixture();
    let mut ide = open(&f);
    let mut settings = AppearanceSettings {
        file_icons: "acme.icons/files".into(),
        ..AppearanceSettings::default()
    };
    let o = &mut settings.overrides;
    o.map.insert("role.test".into(), spec("skull", None, None));
    o.map
        .insert("safety.trust".into(), spec("shield", None, None));
    o.map.insert("colour.red".into(), spec("file", None, None));
    o.map
        .insert("role.storybook".into(), spec("file", None, None));
    o.map
        .insert("modifier.static".into(), spec("file", None, None));
    o.names
        .insert("a".into(), spec("file", None, Some("#ff0000")));
    o.names
        .insert("b".into(), spec("file", Some("TOOLONG"), None));
    ide.set_appearance(settings.clone()).unwrap();
    let diagnostics = ide.appearance().diagnostics().join("\n");
    for expect in [
        "`skull` is not a built-in glyph",
        "reserved to Sorite's built-in icons",
        "no known key family",
        "`role.storybook` is from a newer key registry",
        "modifiers are only drawn as overlays",
        "`#ff0000` is not a tint",
        "1 to 3 characters",
        "icon pack `acme.icons/files` is not installed or its extension is off; using the built-in pack",
    ] {
        assert!(diagnostics.contains(expect), "{expect}\n{diagnostics}");
    }
    // Everything else still draws; the choice of pack is kept.
    assert_eq!(
        icon(&ide, &f, "src/main.rs", false),
        badge("RS", IconTone::Orange)
    );
    assert_eq!(ide.appearance().settings().file_icons, "acme.icons/files");
    // An unknown colour theme is refused and nothing changes.
    let mut bad = settings.clone();
    bad.color_theme = Some("acme.themes/none".into());
    assert!(ide.set_appearance(bad).is_err());
    assert_eq!(ide.appearance().settings(), &settings);
}

#[test]
fn settings_persist_migrate_the_old_theme_key_and_restore_defaults() {
    let f = fixture();
    // A settings file from before `[appearance]`.
    fs::create_dir_all(&f.config).unwrap();
    fs::write(
        f.config.join("settings.toml"),
        "theme = \"builtin.light\"\n",
    )
    .unwrap();
    let mut ide = open(&f);
    assert_eq!(ide.theme().id, "builtin.light");

    let mut settings = ide.appearance().settings().clone();
    settings.icon_size = IconSize::Large;
    settings.color_theme = Some("builtin.dark".into());
    ide.take_invalidations();
    ide.set_appearance(settings.clone()).unwrap();
    let marks = ide.take_invalidations();
    assert!(
        marks.contains(&Invalidation::Appearance { slot: None }),
        "{marks:?}"
    );
    assert!(marks.contains(&Invalidation::Appearance {
        slot: Some(Slot::ColorTheme)
    }));
    assert_eq!(ide.theme().id, "builtin.dark");
    let text = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    assert!(text.contains("[appearance]"), "{text}");
    assert!(!text.contains("\ntheme ="), "{text}");
    drop(ide);

    // A new session reads it back.
    let mut ide = open(&f);
    assert_eq!(ide.appearance().settings(), &settings);
    assert_eq!(ide.theme().id, "builtin.dark");

    // Changing the theme the old way writes it under `[appearance]`.
    ide.take_invalidations();
    ide.set_theme("builtin.light").unwrap();
    assert!(
        ide.take_invalidations()
            .contains(&Invalidation::Appearance {
                slot: Some(Slot::ColorTheme)
            })
    );
    assert_eq!(
        ide.appearance().settings().color_theme.as_deref(),
        Some("builtin.light")
    );
    assert_eq!(ide.settings().color_theme(), Some("builtin.light"));

    ide.restore_appearance_defaults().unwrap();
    assert!(ide.appearance().settings().is_default());
    assert!(ide.settings().appearance.is_default());
    assert_eq!(ide.settings().color_theme(), None);
}

#[test]
fn open_keys_bind_to_registered_identifiers_only() {
    let f = fixture();
    let ide = open(&f);
    let a = ide.appearance();
    assert!(a.open_key(Family::Language, "rust").is_some());
    assert!(a.open_key(Family::Language, "klingon").is_none());
    // A producer's unregistered identifiers are absent, not errors.
    let c = a.classify(&Facts {
        kind: ItemKind::Project,
        language: Some("klingon"),
        project: &[(Family::Framework, "aspnetcore")],
        target: Some(TargetKind::Library),
        ..Facts::default()
    });
    assert_eq!(c.language(), None);
    assert_eq!(names(&ide, c.project()), ["target.library"]);
    // Modifiers are kept (drawn only as overlays).
    let static_key = Key::closed("modifier.static").unwrap();
    let c = a.classify(&Facts {
        kind: ItemKind::Symbol,
        symbol: Some(SymbolKind::METHOD),
        modifiers: &[static_key],
        ..Facts::default()
    });
    assert_eq!(c.modifiers(), [static_key]);
    assert_eq!(Classification::new(ItemKind::Symbol).roles().len(), 0);
    let _ = Path::new("");
}

fn describe(icon: &IconRef) -> String {
    let asset = |a: &AssetRef| match a {
        AssetRef::Builtin { glyph, badge } => match badge {
            Some(b) => format!("{}[{}]", glyph.as_str(), b.as_str()),
            None => glyph.as_str().to_owned(),
        },
        other => format!("{other:?}"),
    };
    let tint = match icon.tint {
        Tint::Original => "original".to_owned(),
        Tint::Text => "text".to_owned(),
        Tint::Tone(t) => t.as_str().to_owned(),
    };
    match &icon.overlay {
        Some(o) => format!("{} {tint} +{}", asset(&icon.base), asset(o)),
        None => format!("{} {tint}", asset(&icon.base)),
    }
}

/// What the built-in packs return for a corpus of paths, so frontends can
/// rely on it (snapshot: `UPDATE_APPEARANCE=1` rewrites it after a
/// reviewed change).
#[test]
fn resolver_output_for_the_fixture_corpus_is_stable() {
    let f = fixture();
    let extra = [
        "pom.xml",
        "src/main/java/App.java",
        "src/test/java/AppTest.java",
        "pyproject.toml",
        "pkg/tests/test_x.py",
        "pkg/conftest.py",
        "CMakeLists.txt",
        "lib/util_test.cpp",
        "App/App.csproj",
        "App/Form1.Designer.cs",
        "LICENSE",
        ".editorconfig",
        ".env",
        "yarn.lock",
        "web/index.ts",
        "web/view.tsx",
        "docs/guide.md",
        "config.yaml",
        "Makefile",
    ];
    for p in extra {
        let file = f.root.join(p);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "x\n").unwrap();
    }
    let ide = open(&f);
    let mut paths: Vec<String> = Vec::new();
    for entry in walk(&f.root) {
        let rel = entry.strip_prefix(&f.root).unwrap();
        if rel.starts_with(".git")
            && rel != Path::new(".gitattributes")
            && rel != Path::new(".gitignore")
        {
            continue;
        }
        paths.push(rel.to_string_lossy().replace('\\', "/"));
    }
    paths.sort();
    let mut out = String::from("# path | kind | roles | language | icon\n");
    for p in &paths {
        let full = f.root.join(p);
        let class = ide.classify_path(&full, full.is_dir());
        let icon = icon(&ide, &f, p, false);
        out.push_str(&format!(
            "{p} | {:?} | {} | {} | {}\n",
            class.kind,
            names(&ide, class.roles()).join(","),
            class
                .language()
                .and_then(|l| ide.appearance().key_name(l))
                .unwrap_or_default(),
            describe(&icon)
        ));
    }
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/appearance-resolve.txt");
    if std::env::var_os("UPDATE_APPEARANCE").is_some() {
        fs::write(&fixture, &out).unwrap();
    }
    let expected = fs::read_to_string(&fixture).unwrap_or_default();
    assert_eq!(
        out, expected,
        "run with UPDATE_APPEARANCE=1 after reviewing the change"
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            all.extend(walk(&path));
        }
        all.push(path);
    }
    all
}
