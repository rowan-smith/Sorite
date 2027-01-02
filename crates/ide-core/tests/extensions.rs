//! The extension host in the core (PF-013): consent through the host's
//! native prompt, grants per installation and workspace, the access check
//! for extension callers, activation events, deactivation that leaves no
//! registration behind, and old ids.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::access::{AccessClass, CallContext, Caller, Request, Sensitivity};
use ide_core::commands::CommandSource;
use ide_core::config::ConfigPaths;
use ide_core::extensions::{ExtensionState, Lifecycle};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("main.zz"), "XXX marked\n").unwrap();
    Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn install(config: &Path, folder: &str, text: &str) {
    let dir = config.join("extensions").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("extension.toml"), text).unwrap();
}

fn ide(f: &Fixture) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)))
}

/// A format 4 extension contributing the `zz` language, a decoration and a
/// command; `extra` before the first table.
fn zz(id: &str, extra: &str) -> String {
    format!(
        r#"manifest_version = 4
id = "{id}"
name = "ZZ"
version = "1.0.0"
{extra}

[host]
api = "^0.1"

[[contributes.languages]]
id = "zz"
name = "ZZ"
extensions = ["zz"]

[[contributes.decorations]]
id = "marks"
pattern = "XXX"
style = "warning"
languages = ["zz"]

[[contributes.commands]]
id = "stamp"
title = "Stamp"
action = {{ insert_text = "stamp" }}
"#
    )
}

fn registered(ide: &Ide, id: &str) -> bool {
    ide.commands()
        .iter()
        .any(|c| matches!(&c.source, CommandSource::Extension(e) if e == id))
        || ide.capability_states().iter().any(|c| c.extension == id)
}

const BLAME: &str =
    r#"permissions = [{ name = "vcs.read", reason = "Shows who changed each line" }]"#;

#[test]
fn consent_comes_only_from_the_native_prompt_and_is_per_workspace() {
    let f = fixture();
    install(&f.config, "blame", &zz("acme.blame", BLAME));
    let mut ide = ide(&f);
    ide.open_workspace(&f.work).unwrap();
    let record = ide.extensions().get("acme.blame").unwrap();
    assert_eq!(
        record.state,
        ExtensionState::NeedsConsent(vec!["vcs.read".into()])
    );
    assert!(
        !registered(&ide, "acme.blame"),
        "nothing registers before consent"
    );
    let request = ide.extension_consent("acme.blame").unwrap();
    assert_eq!(request.permissions[0].reason, "Shows who changed each line");

    // Without the host's prompt, or asked by anyone but the person: refused.
    assert!(ide.grant_extension("acme.blame", false).is_err());
    let extension = CallContext::new(
        Caller::Extension(request.install.clone()),
        ide_core::access::CancelToken::new(),
        ide_core::access::Deadline::NONE,
    );
    let err = ide
        .grant_extension_as(&extension, "acme.blame", None)
        .unwrap_err();
    assert!(err.contains("only you"), "{err}");
    assert!(ide.extension_consent("acme.blame").is_some());

    ide.grant_extension("acme.blame", true).unwrap();
    assert!(ide.extensions().get("acme.blame").unwrap().is_enabled());
    assert!(registered(&ide, "acme.blame"));

    // The extension holds exactly what was granted, in this workspace.
    let check = |ide: &Ide, class| {
        ide.check(&extension, Request::new(class).at(&f.work.join("main.zz")))
            .is_ok()
    };
    assert!(check(&ide, AccessClass::Query(Sensitivity::History)));
    assert!(!check(&ide, AccessClass::Query(Sensitivity::Content)));
    assert!(!check(&ide, AccessClass::Command));

    // Grants persist with the installation.
    drop(ide);
    let mut ide = ide_again(&f);
    ide.open_workspace(&f.work).unwrap();
    assert!(ide.extensions().get("acme.blame").unwrap().is_enabled());
    // Another workspace asks again.
    let other = f.work.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    ide.open_workspace(&other).unwrap();
    assert!(matches!(
        ide.extensions().get("acme.blame").unwrap().state,
        ExtensionState::NeedsConsent(_)
    ));
    // Revoking stops it.
    ide.open_workspace(&f.work).unwrap();
    ide.revoke_extension("acme.blame").unwrap();
    assert!(!registered(&ide, "acme.blame"));
}

fn ide_again(f: &Fixture) -> Ide {
    ide(f)
}

#[test]
fn activation_events_register_behaviour_and_disabling_removes_everything() {
    let f = fixture();
    install(&f.config, "zz", &zz("acme.zz", ""));
    install(
        &f.config,
        "marker",
        &zz("acme.marker", "activation = [\"onWorkspaceContains:*.zz\"]")
            .replace(
                "id = \"zz\"\nname = \"ZZ\"\nextensions = [\"zz\"]",
                "id = \"yy\"\nname = \"YY\"\nextensions = [\"yy\"]",
            )
            .replace("languages = [\"zz\"]", "languages = [\"yy\"]"),
    );
    let mut ide = ide(&f);
    let zz = |ide: &Ide| ide.extensions().get("acme.zz").unwrap().lifecycle;
    assert_eq!(
        zz(&ide),
        Lifecycle::Inactive,
        "nothing activates at start-up"
    );
    assert_eq!(
        ide.extensions().get("acme.marker").unwrap().lifecycle,
        Lifecycle::Inactive
    );
    // Listed while inactive: its language and command are known.
    assert!(ide.commands().get("acme.zz/stamp").is_some());

    // A folder containing a matching file wakes the marker extension.
    ide.take_invalidations();
    ide.open_workspace(&f.work).unwrap();
    assert!(ide.extensions().get("acme.marker").unwrap().is_active());
    assert!(
        ide.take_invalidations()
            .contains(&ide_core::invalidations::Invalidation::Extensions)
    );
    assert_eq!(zz(&ide), Lifecycle::Inactive);

    // Opening a `zz` document wakes the extension that contributes it.
    let doc = ide.open_file(&f.work.join("main.zz")).unwrap();
    assert!(ide.extensions().get("acme.zz").unwrap().is_active());
    assert!(
        !ide.decorations(doc, 0..1).is_empty(),
        "its decoration applies"
    );

    // Disabling deactivates it and leaves no registration behind.
    ide.set_extension_enabled("acme.zz", false).unwrap();
    assert_eq!(zz(&ide), Lifecycle::Disabled);
    assert!(!registered(&ide, "acme.zz"));
    assert!(ide.decorations(doc, 0..1).is_empty());
    assert!(!ide.extensions().active_contributions().mentions("acme.zz"));

    // Re-enabled while a `zz` document is open: that document wakes it,
    // as opening it would.
    ide.set_extension_enabled("acme.zz", true).unwrap();
    assert_eq!(zz(&ide), Lifecycle::Active);

    // Re-enabled with no `zz` document open: listed, and its own command
    // wakes it.
    ide.set_extension_enabled("acme.zz", false).unwrap();
    ide.close_document(doc, true).unwrap();
    fs::write(f.work.join("notes.txt"), "text\n").unwrap();
    let other = ide.open_file(&f.work.join("notes.txt")).unwrap();
    ide.set_extension_enabled("acme.zz", true).unwrap();
    assert_eq!(zz(&ide), Lifecycle::Inactive);
    ide.execute_command("acme.zz/stamp", Some(other)).unwrap();
    assert!(ide.extensions().get("acme.zz").unwrap().is_active());
}

/// The earlier working name's `axiom.*` ids are not aliases (2026-12-17
/// hard rename): settings naming them select nothing, and nothing fails.
#[test]
fn ids_of_the_working_name_are_not_aliases() {
    let f = fixture();
    fs::create_dir_all(&f.config).unwrap();
    fs::write(
        f.config.join("settings.toml"),
        "disabled_extensions = [\"axiom.todo-highlights\"]\ntheme = \"axiom.solarized/dark\"\n",
    )
    .unwrap();
    let mut ide = ide(&f);
    assert_ne!(
        ide.extensions()
            .get("sorite.todo-highlights")
            .unwrap()
            .state,
        ExtensionState::Disabled
    );
    assert_ne!(ide.theme().id, "sorite.solarized/dark");
    assert!(ide.set_theme("axiom.solarized/light").is_err());
    assert!(
        ide.commands()
            .get("axiom.todo-highlights/insert-todo")
            .is_none()
    );
}

#[test]
fn a_folder_cannot_claim_a_built_in() {
    let f = fixture();
    install(&f.config, "fake", &zz("sorite.rust", ""));
    let ide = ide(&f);
    let fake: Vec<_> = ide
        .extensions()
        .records()
        .iter()
        .filter(|r| r.id == "sorite.rust" && !r.is_built_in())
        .collect();
    assert_eq!(fake.len(), 1);
    assert!(matches!(fake[0].state, ExtensionState::Invalid(_)));
    assert!(ide.extensions().get("sorite.rust").unwrap().is_built_in());
}

/// EM-004: the Extensions view comes from the core, on request, and
/// follows enablement changes through `Invalidation::Extensions`.
#[test]
fn the_extensions_view_is_built_on_request_and_follows_changes() {
    use ide_core::extensions::{Status, Trust};
    use ide_core::invalidations::Invalidation;
    let f = fixture();
    install(&f.config, "zz", &zz("acme.zz", "publisher = \"acme\""));
    let mut ide = ide(&f);
    ide.open_workspace(&f.work).unwrap();
    let view = ide.extensions_view("@bundled");
    assert_eq!(view.rows.len(), ide_core::bundled_extensions().count());
    assert!(view.rows.iter().all(|r| r.trust == Trust::Bundled));
    let all = ide.extensions_view("");
    assert!(
        all.rows
            .iter()
            .any(|r| r.id == "acme.zz" && r.trust == Trust::ThirdParty)
    );
    // Derived categories for the format 4 user extension.
    let zz = all.rows.iter().find(|r| r.id == "acme.zz").unwrap();
    assert!(zz.categories.contains(&"languages"), "{:?}", zz.categories);
    ide.take_invalidations();
    ide.set_extension_enabled("sorite.solarized", false)
        .unwrap();
    assert!(ide.take_invalidations().contains(&Invalidation::Extensions));
    // What draws into the editor all the time is off by default, and so
    // is a new window.
    let disabled = ide.extensions_view("@disabled");
    let ids: Vec<&str> = disabled.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "sorite.binary-explorer",
            "sorite.bookmarks-plus",
            "sorite.build-detective",
            "sorite.clipboard-history",
            "sorite.code-health",
            "sorite.colour-preview",
            "sorite.coverage-lens",
            "sorite.crash-lab",
            "sorite.cron",
            "sorite.data-tools",
            "sorite.injection",
            "sorite.dependency-version-lens",
            "sorite.error-lens",
            "sorite.font-inspector",
            "sorite.generated-code",
            "sorite.git-lens",
            "sorite.gitignore",
            "sorite.hex-editor",
            "sorite.icon-preview",
            "sorite.image-inspector",
            "sorite.json-schema",
            "sorite.literal-hints",
            "sorite.memory-layout",
            "sorite.openapi",
            "sorite.scaffolding",
            "sorite.rainbow-brackets",
            "sorite.rainbow-csv",
            "sorite.rainbow-indents",
            "sorite.scratchpad",
            "sorite.smart-paste",
            "sorite.snapshot-testing",
            "sorite.solarized",
            "sorite.accessibility-lens",
            "sorite.css-explorer",
            "sorite.gherkin",
            "sorite.documentation",
            "sorite.dotnet.efcore",
            "sorite.localization",
            "sorite.react",
            "sorite.test-lab",
            "sorite.unicode-inspector"
        ]
    );
    assert!(
        disabled
            .rows
            .iter()
            .all(|r| r.status.status == Status::Disabled)
    );
    let details = ide.extension_details("sorite.rust").unwrap();
    assert_eq!(details.license.as_deref(), Some("AGPL-3.0-or-later"));
    assert!(details.contributions.iter().any(|(k, _)| *k == "languages"));
    assert!(ide.extension_details("acme.none").is_none());
}

// ---- EM-010: themes and keymaps as bundled packs ---------------------------

/// Disabling the selected theme pack falls back to the core theme with one
/// appearance invalidation and no restart, keeps the person's choice and
/// restores it on re-enable; switching themes is one invalidation too.
#[test]
fn disabling_the_selected_theme_pack_falls_back_and_keeps_the_choice() {
    use ide_core::invalidations::Invalidation;
    fn appearance_marks(ide: &mut Ide) -> usize {
        ide.take_invalidations()
            .iter()
            .filter(|i| matches!(i, Invalidation::Appearance { .. }))
            .count()
    }
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.work).unwrap();
    let core = ide.theme().id.clone();
    assert!(core.starts_with("builtin."), "{core}");
    ide.take_invalidations();
    ide.set_theme("sorite.solarized/dark").unwrap();
    assert_eq!(appearance_marks(&mut ide), 1, "one invalidation per switch");
    assert_eq!(ide.theme().id, "sorite.solarized/dark");

    ide.set_extension_enabled("sorite.solarized", false)
        .unwrap();
    assert_eq!(appearance_marks(&mut ide), 1);
    assert_eq!(ide.theme().id, core, "the core theme stands in");
    assert!(
        ide.themes()
            .iter()
            .all(|t| !t.id.starts_with("sorite.solarized/"))
    );
    assert_eq!(
        ide.settings().color_theme(),
        Some("sorite.solarized/dark"),
        "the choice is kept"
    );
    let saved = fs::read_to_string(ide.config_paths().settings()).unwrap();
    assert!(saved.contains("sorite.solarized/dark"), "{saved}");
    // The core themes cannot be disabled: they are not a pack.
    assert!(ide.themes().iter().any(|t| t.id == "builtin.light"));
    assert!(ide.themes().iter().any(|t| t.id == "builtin.dark"));

    ide.set_extension_enabled("sorite.solarized", true).unwrap();
    assert_eq!(appearance_marks(&mut ide), 1);
    assert_eq!(ide.theme().id, "sorite.solarized/dark", "restored");
}

/// Bundled theme and keymap packs are data only: they contribute nothing
/// but their themes or keymaps, and their category says so.
#[test]
fn bundled_theme_and_keymap_packs_are_data_only() {
    let f = fixture();
    let ide = ide(&f);
    let mut packs = 0;
    for row in ide.extensions_view("@bundled").rows {
        let wanted = if row.categories.contains(&"themes") {
            "themes"
        } else if row.categories.contains(&"keymaps") {
            "keymaps"
        } else {
            continue;
        };
        packs += 1;
        let details = ide.extension_details(&row.id).unwrap();
        let kinds: Vec<&str> = details.contributions.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [wanted], "{}: {kinds:?}", row.id);
    }
    assert_eq!(packs, 2, "sorite.solarized and sorite.keymap-intellij");
}

/// P4-035 acceptance: a bundled language says nothing in its manifest that
/// another publisher could not say, and no compiled-in provider reaches the
/// product without a manifest that names it.
#[test]
fn bundled_languages_use_only_public_contribution_points() {
    let languages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/languages");
    let dir = tempfile::tempdir().unwrap();
    let mut named = String::new();
    let mut checked = 0;
    let folders = fs::read_dir(&languages).unwrap();
    let folders = folders.map(|entry| entry.unwrap().path());
    // A language that is not in the folder of the others.
    for folder in folders.chain([languages.join("../testing/gherkin")]) {
        let Ok(text) = fs::read_to_string(folder.join("extension.toml")) else {
            continue;
        };
        named.push_str(&text);
        checked += 1;
        // Only the reserved publisher is taken away.
        let id = text
            .lines()
            .find_map(|l| l.strip_prefix("id = \"sorite."))
            .and_then(|l| l.strip_suffix('"'))
            .expect("a bundled language's id");
        let folder = dir.path().join(id);
        fs::create_dir_all(&folder).unwrap();
        let theirs = text.replacen(&format!("\"sorite.{id}\""), &format!("\"example.{id}\""), 1);
        // Git writes the second kind of line ends on Windows.
        let lines = theirs.replace("\r\n", "\n");
        for ends in [lines.replace('\n', "\r\n"), lines] {
            fs::write(folder.join("extension.toml"), ends).unwrap();
            let (report, passed) = ide_core::extension_packages::check_report(&folder);
            assert!(passed, "{id}: {report}");
        }
    }
    assert_eq!(checked, 12, "every language folder has a manifest");
    // The Roslyn server takes the place of the named C# server while its
    // experiment is on (ADR 0108); a manifest cannot offer two.
    named.push_str("\"sorite.csharp/roslyn\"");
    for provider in ide_languages::provider::bundled_providers() {
        let provider = provider.id().as_str().to_owned();
        assert!(
            provider.starts_with("sorite.generic/") || named.contains(&format!("\"{provider}\"")),
            "{provider} is compiled in but no manifest names it"
        );
    }
}

/// P4-035 acceptance: every way an extension can be broken is reported on
/// that extension alone.
#[test]
fn broken_extensions_are_reported_and_leave_the_others_alone() {
    let f = fixture();
    install(&f.config, "good", &zz("acme.good", ""));
    let broken = [
        ("syntax", "id = \"acme.syntax\"\nname = [".to_owned()),
        (
            "newer",
            "manifest_version = 99\nid = \"acme.newer\"\n".to_owned(),
        ),
        (
            "pattern",
            zz("acme.pattern", "").replace("pattern = \"XXX\"", "pattern = \"(\""),
        ),
        (
            "unknown-key",
            zz("acme.unknown-key", "launch_missiles = true"),
        ),
        (
            "missing",
            zz("acme.missing", "requires = [\"acme.nowhere\"]"),
        ),
        ("ring-a", zz("acme.ring-a", "requires = [\"acme.ring-b\"]")),
        ("ring-b", zz("acme.ring-b", "requires = [\"acme.ring-a\"]")),
    ];
    for (folder, text) in &broken {
        install(&f.config, folder, text);
    }
    // Not a manifest at all, and one that is not text.
    fs::create_dir_all(f.config.join("extensions/empty")).unwrap();
    let bytes = f.config.join("extensions/bytes");
    fs::create_dir_all(&bytes).unwrap();
    fs::write(bytes.join("extension.toml"), [0xff, 0xfe, 0x00]).unwrap();

    let mut ide = ide(&f);
    ide.open_workspace(&f.work).unwrap();
    ide.open_file(&f.work.join("main.zz")).unwrap();
    assert!(registered(&ide, "acme.good"), "the good one works");
    let built_in = |ide: &Ide| -> Vec<(String, ExtensionState, Lifecycle)> {
        let records = ide.extensions().records().iter();
        records
            .filter(|r| r.is_built_in())
            .map(|r| (r.id.clone(), r.state.clone(), r.lifecycle))
            .collect()
    };
    for (folder, _) in &broken {
        let record = ide
            .extensions()
            .records()
            .iter()
            .find(|r| r.id.ends_with(folder))
            .unwrap_or_else(|| panic!("{folder} is not listed"));
        assert!(
            !matches!(
                record.state,
                ExtensionState::Enabled | ExtensionState::Disabled
            ),
            "{folder}: {:?}",
            record.state
        );
        assert!(
            !registered(&ide, &record.id),
            "{folder} registered something"
        );
    }
    // The built-in ones are as they are without any of the broken ones.
    let alone = fixture();
    install(&alone.config, "good", &zz("acme.good", ""));
    let mut without = self::ide(&alone);
    without.open_workspace(&alone.work).unwrap();
    without.open_file(&alone.work.join("main.zz")).unwrap();
    assert_eq!(built_in(&ide), built_in(&without));
}
