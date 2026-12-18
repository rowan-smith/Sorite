//! EM-005B (ADR 0073): the bundled Rainbow Brackets and Rainbow Indents
//! extensions. Off by default and independent; disabled is dead (no
//! provider, no cache, no work); the legacy `editor.rainbow_brackets`
//! setting initialises enablement once and never overrides a choice;
//! settings reach the providers without a restart; the active guide run
//! follows the caret; previews work while disabled.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use ide_contracts::decorations::{ComputedKind, GuideStyle};
use ide_core::config::ConfigPaths;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::{SettingData, SettingLayer};
use ide_core::invalidations::Invalidation;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const BRACKETS: &str = "sorite.rainbow-brackets";
const INDENTS: &str = "sorite.rainbow-indents";

const SOURCE: &str = "fn main() {\n    let s = \"(\"; // )\n    if f(a[0]) {\n\t\tg();\n    }\n}\n";

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("main.rs"), SOURCE).unwrap();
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
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.work).unwrap();
    ide
}

fn enabled(ide: &Ide, id: &str) -> bool {
    ide.extensions().get(id).unwrap().is_enabled()
}

fn open(ide: &mut Ide, f: &Fixture) -> DocumentId {
    ide.open_file(&f.work.join("main.rs")).unwrap()
}

/// Bracket decorations as `char:role-index` (`E` for an error).
fn brackets(ide: &Ide, doc: DocumentId) -> Vec<String> {
    ide.decorations(doc, 0..10)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Foreground(role)) => Some(format!(
                "{}:{}",
                ide.document(doc).unwrap().text.slice_to_string(d.range),
                role.index
            )),
            DecorationKind::Computed(ComputedKind::Error) => Some("E".into()),
            _ => None,
        })
        .collect()
}

/// Guides as `line:column:index`, `*` when active.
fn guides(ide: &Ide, doc: DocumentId) -> Vec<String> {
    let text = &ide.document(doc).unwrap().text;
    ide.decorations(doc, 0..10)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Guide {
                column,
                role,
                active,
                ..
            }) => Some(format!(
                "{}:{column}:{}{}",
                text.char_to_line(d.range.start),
                role.index,
                if active { "*" } else { "" }
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn both_are_bundled_off_by_default_and_dead_while_off() {
    let f = fixture("");
    let mut ide = ide(&f);
    for id in [BRACKETS, INDENTS] {
        let record = ide.extensions().get(id).unwrap();
        assert!(!record.is_enabled(), "{id} is off by default");
        let manifest = record.manifest.as_ref().unwrap();
        assert_eq!(manifest.metadata.categories, ["editor"]);
        assert_eq!(manifest.metadata.tags, ["editor", "appearance"]);
    }
    let doc = open(&mut ide, &f);
    assert!(ide.decoration_providers().is_empty());
    for _ in 0..3 {
        assert!(brackets(&ide, doc).is_empty());
        assert!(guides(&ide, doc).is_empty());
        ide.poll(Instant::now());
    }
    assert!(ide.decoration_caches().is_empty(), "no work while disabled");
    assert!(!ide.settings().editor.rainbow_brackets);
}

#[test]
fn each_is_independent_and_disabling_drops_only_its_own_work() {
    let f = fixture("");
    let mut ide = ide(&f);
    ide.set_extension_enabled(BRACKETS, true).unwrap();
    let doc = open(&mut ide, &f);
    assert_eq!(
        ide.decoration_providers(),
        ["sorite.rainbow-brackets/brackets"]
    );
    // The string and the comment hide their brackets; `{` of `if` is at
    // level 2.
    // The string and the comment hide their brackets.
    assert_eq!(brackets(&ide, doc), expected_brackets());
    assert!(guides(&ide, doc).is_empty(), "indents are still off");
    assert!(
        ide.settings().editor.rainbow_brackets,
        "the alias reads as enablement"
    );

    ide.set_extension_enabled(INDENTS, true).unwrap();
    assert_eq!(ide.decoration_providers().len(), 2);
    assert!(!guides(&ide, doc).is_empty());
    assert_eq!(ide.decoration_caches().len(), 2);

    ide.take_invalidations();
    ide.set_extension_enabled(BRACKETS, false).unwrap();
    assert!(
        ide.take_invalidations()
            .contains(&Invalidation::Decorations { doc: None }),
        "redrawn at once"
    );
    assert!(brackets(&ide, doc).is_empty());
    let caches = ide.decoration_caches();
    assert_eq!(caches.len(), 1);
    assert_eq!(caches[0].1, "sorite.rainbow-indents/indents");
    assert!(!guides(&ide, doc).is_empty(), "indents are unaffected");
    assert!(!ide.settings().editor.rainbow_brackets);
}

fn expected_brackets() -> Vec<String> {
    [
        "(:1", "):1", "{:1", // fn main() {
        "(:2", "[:3", "]:3", "):2", "{:2", // if f(a[0]) {
        "(:3", "):3", // g();
        "}:2", "}:1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[test]
fn guides_use_visual_columns_and_the_active_run_follows_the_caret() {
    let f = fixture("enabled_extensions = [\"sorite.rainbow-indents\"]\n");
    let mut ide = ide(&f);
    assert!(enabled(&ide, INDENTS));
    let doc = open(&mut ide, &f);
    ide.set_extension_setting(
        INDENTS,
        "active_scope",
        SettingLayer::User,
        SettingData::Bool(true),
    )
    .unwrap();
    // Line 3 is indented with two tabs: column 8 with tab size 4, so it
    // sits under the space-indented `if` at column 4: guides at 0 and 4.
    ide.set_selection(doc, Selection::caret(0));
    assert_eq!(
        guides(&ide, doc),
        ["1:0:1", "2:0:1", "3:0:1", "3:4:2", "4:0:1"]
    );
    // Caret inside the `if` body: its run at column 4 is active, and the
    // outer run is not.
    let offset = ide.document(doc).unwrap().text.line_to_char(3);
    ide.take_invalidations();
    ide.set_selection(doc, Selection::caret(offset + 1));
    assert!(
        ide.take_invalidations()
            .iter()
            .any(|i| matches!(i, Invalidation::Decorations { doc: Some(_) })),
        "a caret move redraws the active run"
    );
    assert_eq!(
        guides(&ide, doc),
        ["1:0:1", "2:0:1", "3:0:1", "3:4:2*", "4:0:1"]
    );
    // Caret on `let`: the whole column 0 run.
    let offset = ide.document(doc).unwrap().text.line_to_char(1);
    ide.set_selection(doc, Selection::caret(offset + 5));
    assert_eq!(
        guides(&ide, doc),
        ["1:0:1*", "2:0:1*", "3:0:1*", "3:4:2", "4:0:1*"]
    );
    // Turned off (the default): no active run, and caret moves redraw
    // nothing.
    ide.set_extension_setting(
        INDENTS,
        "active_scope",
        SettingLayer::User,
        SettingData::Bool(false),
    )
    .unwrap();
    assert!(guides(&ide, doc).iter().all(|g| !g.ends_with('*')));
    ide.take_invalidations();
    ide.set_selection(doc, Selection::caret(offset + 1));
    assert!(ide.take_invalidations().is_empty());

    // An edit before the guides moves them, exactly.
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("mod m {\n".into()));
    let got = guides(&ide, doc);
    assert!(got.starts_with(&["2:0:1".to_owned()]), "{got:?}");
}

#[test]
fn settings_reach_the_providers_without_a_restart() {
    let f =
        fixture("enabled_extensions = [\"sorite.rainbow-brackets\", \"sorite.rainbow-indents\"]\n");
    let mut ide = ide(&f);
    let doc = open(&mut ide, &f);
    assert_eq!(brackets(&ide, doc), expected_brackets());
    // A pair toggle changes the scan state: brackets' caches are dropped,
    // indents' are kept, and only braces remain.
    let _ = guides(&ide, doc);
    assert_eq!(ide.decoration_caches().len(), 2);
    ide.set_extension_setting(
        BRACKETS,
        "round",
        SettingLayer::User,
        SettingData::Bool(false),
    )
    .unwrap();
    assert_eq!(ide.decoration_caches().len(), 1);
    assert_eq!(
        brackets(&ide, doc),
        ["{:1", "[:2", "]:2", "{:2", "}:2", "}:1"]
    );
    // An output-only setting keeps the caches.
    ide.set_extension_setting(
        INDENTS,
        "style",
        SettingLayer::User,
        SettingData::Text("band".into()),
    )
    .unwrap();
    assert_eq!(ide.decoration_caches().len(), 2);
    let band = ide.decorations(doc, 0..10).into_iter().any(|d| {
        matches!(
            d.kind,
            DecorationKind::Computed(ComputedKind::Guide {
                style: GuideStyle::Band,
                opacity: 40,
                ..
            })
        )
    });
    assert!(band);
}

#[test]
fn previews_work_while_disabled_without_activation() {
    let f = fixture("");
    let mut ide = ide(&f);
    ide.set_extension_setting(
        BRACKETS,
        "unmatched",
        SettingLayer::User,
        SettingData::Bool(false),
    )
    .unwrap();
    let (language, text, found) = ide.decoration_preview(BRACKETS).unwrap();
    assert_eq!(language, "rust");
    assert!(found.len() > 10);
    // The sample ends with an unmatched `)`, shown only when the setting
    // is on.
    assert!(text.ends_with(')'));
    assert!(!found.iter().any(|d| d.kind == ComputedKind::Error));
    let (_, _, guides) = ide.decoration_preview(INDENTS).unwrap();
    assert!(
        guides
            .iter()
            .any(|d| matches!(d.kind, ComputedKind::Guide { level: 2, .. }))
    );
    assert!(!enabled(&ide, BRACKETS) && !enabled(&ide, INDENTS));
    assert!(ide.decoration_providers().is_empty());
    assert!(ide.decoration_preview("sorite.rust").is_none());
}

fn restart(f: &Fixture) -> Ide {
    ide(f)
}

#[test]
fn the_legacy_setting_initialises_enablement_once_and_never_overrides() {
    // Legacy true, no preference: enabled, idempotently.
    let f = fixture("[editor]\nrainbow_brackets = true\n");
    assert!(enabled(&restart(&f), BRACKETS));
    assert!(enabled(&restart(&f), BRACKETS), "running it twice");
    assert!(!enabled(&restart(&f), INDENTS), "indents are independent");

    // Legacy false or absent: stays off.
    let f = fixture("[editor]\nrainbow_brackets = false\n");
    assert!(!enabled(&restart(&f), BRACKETS));

    // An explicit preference, either way, wins.
    let f = fixture(
        "disabled_extensions = [\"sorite.rainbow-brackets\"]\n[editor]\nrainbow_brackets = true\n",
    );
    assert!(!enabled(&restart(&f), BRACKETS));
    let f = fixture(
        "enabled_extensions = [\"sorite.rainbow-brackets\"]\n[editor]\nrainbow_brackets = false\n",
    );
    assert!(enabled(&restart(&f), BRACKETS));

    // A later choice survives a restart, and the old key is never written.
    let f = fixture("[editor]\nrainbow_brackets = true\n");
    let mut ide = restart(&f);
    ide.set_extension_enabled(BRACKETS, false).unwrap();
    let text = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    assert!(!text.contains("rainbow_brackets"), "{text}");
    assert!(!enabled(&restart(&f), BRACKETS));
    let mut ide = restart(&f);
    ide.set_extension_enabled(BRACKETS, true).unwrap();
    let text = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    assert!(
        text.contains("enabled_extensions = [\"sorite.rainbow-brackets\"]"),
        "{text}"
    );
    assert!(enabled(&restart(&f), BRACKETS));
}
