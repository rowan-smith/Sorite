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

#[test]
fn settings_written_before_the_rename_keep_working() {
    let f = fixture();
    fs::create_dir_all(&f.config).unwrap();
    fs::write(
        f.config.join("settings.toml"),
        "disabled_extensions = [\"axiom.todo-highlights\"]\ntheme = \"axiom.solarized/dark\"\n",
    )
    .unwrap();
    let mut ide = ide(&f);
    assert_eq!(
        ide.extensions()
            .get("sorite.todo-highlights")
            .unwrap()
            .state,
        ExtensionState::Disabled
    );
    assert_eq!(ide.theme().id, "sorite.solarized/dark");
    ide.set_theme("axiom.solarized/light").unwrap();
    assert_eq!(ide.theme().id, "sorite.solarized/light");
    // Enabling under the new id clears the old entry too.
    ide.set_extension_enabled("sorite.todo-highlights", true)
        .unwrap();
    assert!(
        ide.extensions()
            .get("sorite.todo-highlights")
            .unwrap()
            .is_active()
    );
    assert!(
        ide.commands()
            .get("axiom.todo-highlights/insert-todo")
            .is_some()
    );
    let saved = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    assert!(!saved.contains("axiom.todo-highlights"), "{saved}");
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
    assert_eq!(view.rows.len(), ide_core::BUNDLED_EXTENSIONS.len());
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
    // The two rainbow extensions are off by default (ADR 0073).
    let disabled = ide.extensions_view("@disabled");
    let ids: Vec<&str> = disabled.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "sorite.rainbow-brackets",
            "sorite.rainbow-indents",
            "sorite.solarized"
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
