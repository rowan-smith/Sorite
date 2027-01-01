//! Manifest format 4: corpus, resolution, activation, consent and
//! installation identity (PF-013).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ide_contracts::wire::{AccessClass, Privilege, Sensitivity};
use ide_extensions::{
    ActivationEvent, CommandAction, CommandContribution, ExtensionRegistry, ExtensionSource,
    ExtensionState, Grants, Installations, Lifecycle, MANIFEST_FILE, Manifest,
};

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

/// A format 4 manifest. `extra` goes before the first table.
fn v4(id: &str, version: &str, extra: &str) -> String {
    format!(
        "manifest_version = 4\nid = \"{id}\"\nname = \"T\"\nversion = \"{version}\"\n{extra}\n\n[host]\napi = \"^0.1\"\n\n[[contributes.commands]]\nid = \"hello\"\ntitle = \"Hello\"\naction = {{ insert_text = \"hello\" }}\n\n[[contributes.decorations]]\nid = \"marks\"\npattern = \"XXX\"\nstyle = \"info\"\n"
    )
}

fn state(registry: &ExtensionRegistry, id: &str) -> ExtensionState {
    registry.get(id).unwrap().state.clone()
}

#[test]
fn every_existing_manifest_still_loads() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let mut seen = 0;
    for entry in fs::read_dir(&corpus).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let manifest = Manifest::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(manifest.manifest_version < 4, "{}", path.display());
        // Upgraded: no permissions, eager activation.
        assert!(manifest.permissions.is_empty());
        assert_eq!(manifest.activation, [ActivationEvent::Startup]);
        assert!(manifest.is_compatible().is_ok());
        seen += 1;
    }
    assert!(seen >= 9);
}

#[test]
fn bundled_manifests_are_of_a_current_format_and_clean() {
    let manifests = common::bundled_manifests();
    assert!(manifests.len() >= 11);
    for path in manifests {
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(ide_extensions::validate(&text), [], "{}", path.display());
        let manifest = Manifest::parse(&text).unwrap();
        // Formats 6 and 7 only where a contribution needs it, so that the others
        // still load in a Sorite that knows format 5.
        let c = &manifest.contributes;
        let newer = !c.services.is_empty() || !c.references.is_empty() || !c.templates.is_empty();
        let comment = |c: &CommandContribution| matches!(c.action, CommandAction::InsertComment(_));
        let format = match () {
            () if c.commands.iter().any(comment) => 7,
            () if newer => 6,
            () => 5,
        };
        assert_eq!(manifest.manifest_version, format, "{}", path.display());
        assert!(manifest.id.starts_with("sorite."), "{}", path.display());
    }
}

/// The schema is checked against the same file (`ide-schemas`).
#[test]
fn a_service_with_every_part_is_accepted() {
    let text = include_str!("fixtures/service.toml");
    assert_eq!(ide_extensions::validate(text), []);
    let services = Manifest::parse(text).unwrap().contributes.services;
    assert_eq!(services.len(), 1);
}

#[test]
fn format_4_fields_parse_and_are_refused_in_older_formats() {
    let text = v4(
        "acme.go",
        "1.2.0",
        r#"requires = [{ id = "acme.base", version = "^2" }, "acme.util"]
conflicts = ["other.go"]
permissions = [
  { name = "workspace.read", reason = "Lists Go packages" },
  { name = "process.launch:gopls", reason = "Runs the Go language server" },
]
activation = ["onLanguage:go", "onCommand:hello", "onWorkspaceContains:go.mod"]
limits = { memory_mib = 4096, call_timeout_ms = 500 }"#,
    );
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.requires[0].version.as_deref(), Some("^2"));
    assert_eq!(manifest.requires[1].version, None);
    assert_eq!(manifest.conflicts, ["other.go"]);
    assert_eq!(manifest.permissions.len(), 2);
    assert_eq!(manifest.activation.len(), 3);
    let limits = manifest.limits.effective();
    assert_eq!(limits.memory_mib, Some(512), "the host lowers the request");
    assert_eq!(limits.call_timeout_ms, Some(500));
    assert_eq!(limits.concurrent_calls, Some(4));
    assert!(!manifest.activates_at_startup());

    let as_v3 = text
        .replace("manifest_version = 4", "manifest_version = 3")
        .replace("[host]\napi = \"^0.1\"", "engine = \"^0.1\"");
    let problems: Vec<String> = ide_extensions::validate(&as_v3)
        .into_iter()
        .map(|d| d.message)
        .collect();
    for field in [
        "conflicts",
        "permissions",
        "activation",
        "limits",
        "requires",
    ] {
        assert!(
            problems
                .iter()
                .any(|m| m.contains(&format!("`{field}` needs manifest_version 4"))),
            "{field}: {problems:?}"
        );
    }
    // `engine` is replaced, `host` required, `[runtime]` reserved.
    let engine = text.replace("[host]\napi = \"^0.1\"", "engine = \"^0.1\"");
    assert!(Manifest::parse(&engine).is_err());
    let both = text.replace("[host]", "engine = \"^0.1\"\n[host]");
    assert!(Manifest::parse(&both).is_err());
    let runtime = text.replace("[host]", "[runtime]\nmain = \"x.js\"\n[host]");
    assert!(Manifest::parse(&runtime).is_err());
    let origin = text.replace("conflicts =", "origin = \"builtin\"\nconflicts =");
    assert!(
        Manifest::parse(&origin).is_err(),
        "nothing can claim an origin"
    );
}

#[test]
fn bad_format_4_entries_are_refused() {
    for (extra, why) in [
        (
            "permissions = [{ name = \"workspace.write\", reason = \"x\" }]",
            "unknown permission",
        ),
        (
            "permissions = [{ name = \"vcs.read\", reason = \"\" }]",
            "needs a reason",
        ),
        (
            "permissions = [{ name = \"vcs.read\", reason = \"a\" }, { name = \"vcs.read\", reason = \"b\" }]",
            "listed twice",
        ),
        (
            "permissions = [{ name = \"ui.customView\", reason = \"x\" }]",
            "reserved",
        ),
        ("activation = [\"onCommand:missing\"]", "no command"),
        (
            "activation = [\"onStartup\", \"onStartup\"]",
            "listed twice",
        ),
        ("requires = [{ id = \"a.b\", version = \"banana\" }]", "a.b"),
        ("conflicts = [\"acme.go\"]", "another extension"),
        (
            "requires = [\"a.b\"]\nconflicts = [\"a.b\"]",
            "both required and in conflict",
        ),
        ("limits = { memory_mib = 0 }", "at least 1"),
    ] {
        let text = v4("acme.go", "1.0.0", extra);
        let found = ide_extensions::validate(&text);
        assert!(
            found.iter().any(|d| d.message.contains(why)),
            "{extra}: {found:#?}"
        );
        assert!(Manifest::parse(&text).is_err(), "{extra}");
    }
}

#[test]
fn richer_settings_generate_a_view() {
    let text = format!(
        "{}\n[[contributes.settings]]\nid = \"mode\"\ntitle = \"Mode\"\ndescription = \"How\"\nscope = \"workspace\"\nvalue = {{ enum = {{ default = \"fast\", values = [\"fast\", \"slow\"], labels = [\"Fast\", \"Slow\"] }} }}\n\n[[contributes.settings]]\nid = \"paths\"\ntitle = \"Paths\"\nvalue = {{ list = {{ default = [\"a\"], max_items = 4, max_length = 10 }} }}\n",
        v4("acme.go", "1.0.0", "")
    );
    let mut registry = ExtensionRegistry::new();
    registry.add(ExtensionSource::Bundled, &text, &none());
    let fields = ide_extensions::setting_fields(&registry.active_contributions().settings);
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].key, "acme.go/mode");
    assert_eq!(fields[0].scope, ide_extensions::SettingScope::Workspace);
    assert_eq!(
        fields[0].control,
        ide_extensions::SettingControl::Choice {
            values: vec!["fast".into(), "slow".into()],
            labels: vec!["Fast".into(), "Slow".into()],
        }
    );
    assert_eq!(fields[1].default, "a");
    for bad in [
        "{ enum = { default = \"x\", values = [\"a\"] } }",
        "{ enum = { default = \"a\", values = [] } }",
        "{ enum = { default = \"a\", values = [\"a\", \"a\"] } }",
        "{ enum = { default = \"a\", values = [\"a\"], labels = [\"A\", \"B\"] } }",
        "{ list = { default = [\"a\", \"b\"], max_items = 1, max_length = 10 } }",
        "{ list = { max_items = 0, max_length = 10 } }",
    ] {
        let text = format!(
            "{}\n[[contributes.settings]]\nid = \"s\"\ntitle = \"S\"\nvalue = {bad}\n",
            v4("acme.go", "1.0.0", "")
        );
        assert!(Manifest::parse(&text).is_err(), "{bad}");
    }
}

#[test]
fn resolution_matrix() {
    let mut r = ExtensionRegistry::new();
    let add = |r: &mut ExtensionRegistry, id: &str, version: &str, extra: &str| {
        r.add(ExtensionSource::Bundled, &v4(id, version, extra), &none())
            .state
            .clone()
    };
    // Missing dependency.
    let s = add(&mut r, "a.top", "1.0.0", "requires = [\"a.base\"]");
    assert!(matches!(s, ExtensionState::MissingDependency(ref m) if m.contains("a.base")));
    // Range mismatch, then satisfied by the right version elsewhere.
    add(&mut r, "a.base", "1.4.0", "");
    assert_eq!(state(&r, "a.top"), ExtensionState::Enabled);
    let s = add(
        &mut r,
        "a.picky",
        "1.0.0",
        "requires = [{ id = \"a.base\", version = \"^2\" }]",
    );
    assert!(
        matches!(s, ExtensionState::MissingDependency(ref m) if m.contains("1.4.0")),
        "{s:?}"
    );
    // Cycle (and everything requiring a member).
    add(&mut r, "c.one", "1.0.0", "requires = [\"c.two\"]");
    add(&mut r, "c.two", "1.0.0", "requires = [\"c.three\"]");
    add(&mut r, "c.three", "1.0.0", "requires = [\"c.one\"]");
    add(&mut r, "c.user", "1.0.0", "requires = [\"c.one\"]");
    for id in ["c.one", "c.two", "c.three"] {
        assert!(
            matches!(state(&r, id), ExtensionState::MissingDependency(ref m) if m.contains("cycle")),
            "{id}: {:?}",
            state(&r, id)
        );
    }
    assert!(matches!(
        state(&r, "c.user"),
        ExtensionState::MissingDependency(_)
    ));
    // Depth bound.
    for i in 0..10 {
        let extra = if i < 9 {
            format!("requires = [\"d.n{}\"]", i + 1)
        } else {
            String::new()
        };
        add(&mut r, &format!("d.n{i}"), "1.0.0", &extra);
    }
    assert!(
        matches!(state(&r, "d.n0"), ExtensionState::MissingDependency(ref m) if m.contains("deeper")),
        "{:?}",
        state(&r, "d.n0")
    );
    assert_eq!(state(&r, "d.n5"), ExtensionState::Enabled);
    // Duplicate id among bundled ones: the second is refused.
    let s = add(&mut r, "a.base", "1.4.0", "");
    assert!(matches!(s, ExtensionState::Invalid(ref m) if m.contains("already installed")));
    // Conflicts: the declaring extension gives way.
    let s = add(&mut r, "x.new", "1.0.0", "conflicts = [\"a.base\"]");
    assert!(matches!(s, ExtensionState::Conflict(_)));
    assert_eq!(r.set_enabled("a.base", false), Ok(true));
    assert_eq!(state(&r, "x.new"), ExtensionState::Enabled);
    // Nothing failed is listed.
    let contributions = r.active_contributions();
    for id in ["a.picky", "c.one", "c.user", "d.n0", "a.base", "a.top"] {
        assert!(!contributions.mentions(id), "{id}");
    }
    // Host range.
    let future = v4("f.future", "1.0.0", "").replace("^0.1", "^9");
    let s = r
        .add(ExtensionSource::Bundled, &future, &none())
        .state
        .clone();
    assert!(matches!(s, ExtensionState::Incompatible(_)));
}

#[test]
fn activation_events_and_deactivation_leave_nothing_behind() {
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &v4("a.lazy", "1.0.0", "activation = [\"onLanguage:go\"]"),
        &none(),
    );
    r.add(
        ExtensionSource::Bundled,
        &v4("a.eager", "1.0.0", "activation = [\"onStartup\"]"),
        &none(),
    );
    r.add(
        ExtensionSource::Bundled,
        &v4(
            "a.dependant",
            "1.0.0",
            "requires = [\"a.lazy\"]\nactivation = [\"onWorkspaceContains:go.mod\"]",
        ),
        &none(),
    );
    assert_eq!(r.get("a.lazy").unwrap().lifecycle, Lifecycle::Inactive);
    assert!(r.get("a.eager").unwrap().is_active());
    // Inactive: listed (commands), behaviour not registered.
    let c = r.active_contributions();
    assert!(c.commands.iter().any(|c| c.extension_id == "a.lazy"));
    assert!(!c.decorations.iter().any(|c| c.extension_id == "a.lazy"));
    assert_eq!(
        r.pending_workspace_paths(),
        BTreeSet::from(["go.mod".to_owned()])
    );

    assert!(
        r.activate(&ActivationEvent::Language("rust".into()), None)
            .is_empty()
    );
    // A command event only wakes the extension that owns the command.
    assert!(
        r.activate(&ActivationEvent::Command("hello".into()), Some("a.other"))
            .is_empty()
    );
    let woke = r.activate(&ActivationEvent::WorkspaceContains("go.mod".into()), None);
    assert_eq!(woke, ["a.dependant"]);
    assert!(
        r.get("a.lazy").unwrap().is_active(),
        "requirements activate first"
    );
    assert!(
        r.active_contributions()
            .decorations
            .iter()
            .any(|c| c.extension_id == "a.lazy")
    );

    // Deactivation by disabling: nothing of it or its dependant remains.
    let generation = r.generation();
    assert_eq!(r.set_enabled("a.lazy", false), Ok(true));
    assert!(r.generation() > generation);
    assert_eq!(r.get("a.lazy").unwrap().lifecycle, Lifecycle::Disabled);
    assert_eq!(r.get("a.dependant").unwrap().lifecycle, Lifecycle::Failed);
    let c = r.active_contributions();
    assert!(!c.mentions("a.lazy") && !c.mentions("a.dependant"));
    // Re-enabling lists it again, inactive until its event.
    assert_eq!(r.set_enabled("a.lazy", true), Ok(true));
    assert_eq!(r.get("a.lazy").unwrap().lifecycle, Lifecycle::Inactive);
    assert_eq!(
        r.activate(&ActivationEvent::Command("hello".into()), Some("a.lazy")),
        ["a.lazy"]
    );
}

fn install(dir: &Path, name: &str, text: &str) {
    let folder = dir.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(MANIFEST_FILE), text).unwrap();
}

fn registry(
    dir: &Path,
    installs: Installations,
    grants: Grants,
    workspace: &str,
) -> ExtensionRegistry {
    let mut r = ExtensionRegistry::with_identity(installs, grants, workspace);
    r.discover(dir, &none()).unwrap();
    r
}

const READS: &str = "permissions = [{ name = \"vcs.read\", reason = \"Shows blame\" }]";

#[test]
fn consent_is_per_installation_and_workspace() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), "blame", &v4("acme.blame", "1.0.0", READS));
    let mut r = registry(
        dir.path(),
        Installations::default(),
        Grants::default(),
        "/w1",
    );
    assert_eq!(
        state(&r, "acme.blame"),
        ExtensionState::NeedsConsent(vec!["vcs.read".into()])
    );
    assert!(
        !r.active_contributions().mentions("acme.blame"),
        "nothing registers before consent"
    );
    let request = r.consent_request("acme.blame").unwrap();
    assert_eq!(request.permissions[0].reason, "Shows blame");
    let install = request.install.clone();
    assert!(!r.permits(&install, AccessClass::Query(Sensitivity::History)));
    // Denial: nothing changes.
    assert!(r.consent_request("acme.blame").is_some());

    r.grant(&install).unwrap();
    assert_eq!(state(&r, "acme.blame"), ExtensionState::Enabled);
    assert!(r.permits(&install, AccessClass::Query(Sensitivity::History)));
    assert!(r.permits(&install, AccessClass::Event));
    assert!(!r.permits(&install, AccessClass::Query(Sensitivity::Content)));
    assert!(!r.permits(&install, AccessClass::Privileged(Privilege::Process)));

    // Another workspace asks again.
    r.set_workspace("/w2");
    assert!(matches!(
        state(&r, "acme.blame"),
        ExtensionState::NeedsConsent(_)
    ));
    assert!(!r.permits(&install, AccessClass::Query(Sensitivity::History)));
    r.set_workspace("/w1");
    assert_eq!(state(&r, "acme.blame"), ExtensionState::Enabled);
    r.revoke(&install);
    assert!(matches!(
        state(&r, "acme.blame"),
        ExtensionState::NeedsConsent(_)
    ));
}

#[test]
fn updates_keep_grants_only_for_unchanged_permissions() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), "blame", &v4("acme.blame", "1.0.0", READS));
    let mut r = registry(
        dir.path(),
        Installations::default(),
        Grants::default(),
        "/w",
    );
    let install_id = r.consent_request("acme.blame").unwrap().install;
    r.grant(&install_id).unwrap();
    let (mut installs, mut grants) = (
        std::mem::take(r.installations_mut()),
        std::mem::take(r.grants_mut()),
    );
    let paths = tempfile::tempdir().unwrap();
    installs.save(&paths.path().join("i.toml")).unwrap();
    grants.save(&paths.path().join("g.toml")).unwrap();
    let reload = || {
        (
            Installations::load(&paths.path().join("i.toml")).0,
            Grants::load(&paths.path().join("g.toml")).0,
        )
    };

    // New content, same permissions: same installation, grants kept.
    install(dir.path(), "blame", &v4("acme.blame", "1.1.0", READS));
    let (i, g) = reload();
    let mut r = registry(dir.path(), i, g, "/w");
    assert_eq!(state(&r, "acme.blame"), ExtensionState::Enabled);
    assert_eq!(r.install_of("acme.blame"), Some(&install_id));
    let mut installs = std::mem::take(r.installations_mut());
    let mut grants = std::mem::take(r.grants_mut());
    installs.save(&paths.path().join("i.toml")).unwrap();
    grants.save(&paths.path().join("g.toml")).unwrap();

    // An update adding an executable asks again for that one.
    let more = "permissions = [{ name = \"vcs.read\", reason = \"Shows blame\" }, { name = \"process.launch:git-lfs\", reason = \"Reads LFS\" }]";
    install(dir.path(), "blame", &v4("acme.blame", "1.2.0", more));
    let (i, g) = reload();
    let r = registry(dir.path(), i, g, "/w");
    assert_eq!(
        state(&r, "acme.blame"),
        ExtensionState::NeedsConsent(vec!["process.launch:git-lfs".into()])
    );

    // A manifest that fails validation after an update is disabled; its
    // grants are kept, unused.
    install(
        dir.path(),
        "blame",
        "manifest_version = 4\nid = \"acme.blame\"\n",
    );
    let (i, g) = reload();
    let r = registry(dir.path(), i, g, "/w");
    let record = r.records().iter().find(|r| r.id == "blame").unwrap();
    assert!(matches!(record.state, ExtensionState::Invalid(_)));
    assert_eq!(record.install.as_ref(), Some(&install_id));
    assert!(!r.permits(&install_id, AccessClass::Query(Sensitivity::History)));
    let (_, g) = reload();
    assert!(g.granted(install_id.key(), "/w").is_some());
}

#[test]
fn identity_is_the_installation_not_the_declared_name() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), "one", &v4("acme.blame", "1.0.0", READS));
    let mut r = registry(
        dir.path(),
        Installations::default(),
        Grants::default(),
        "/w",
    );
    let first = r.consent_request("acme.blame").unwrap().install;
    r.grant(&first).unwrap();
    let installs = std::mem::take(r.installations_mut());
    let grants = std::mem::take(r.grants_mut());

    // The folder is removed; an unrelated package declares the same name
    // elsewhere: a new installation without grants.
    fs::remove_dir_all(dir.path().join("one")).unwrap();
    install(dir.path(), "two", &v4("acme.blame", "1.0.0", READS));
    let mut r = registry(dir.path(), installs, grants, "/w");
    let second = r.consent_request("acme.blame").unwrap().install;
    assert_ne!(second, first);
    assert!(!r.permits(&second, AccessClass::Query(Sensitivity::History)));

    // Both present: a clash, neither active, neither inherits.
    install(dir.path(), "one", &v4("acme.blame", "1.0.0", READS));
    let installs = std::mem::take(r.installations_mut());
    let grants = std::mem::take(r.grants_mut());
    let mut r = registry(dir.path(), installs, grants, "/w");
    let clashing: Vec<_> = r
        .records()
        .iter()
        .filter(|r| r.id == "acme.blame")
        .collect();
    assert_eq!(clashing.len(), 2);
    assert!(
        clashing
            .iter()
            .all(|r| matches!(r.state, ExtensionState::Conflict(_)))
    );
    assert!(!r.permits(&first, AccessClass::Query(Sensitivity::History)));
    assert!(!r.active_contributions().mentions("acme.blame"));
    // The user resolves it by removing one.
    fs::remove_dir_all(dir.path().join("two")).unwrap();
    let installs = std::mem::take(r.installations_mut());
    let grants = std::mem::take(r.grants_mut());
    let r = registry(dir.path(), installs, grants, "/w");
    assert_eq!(state(&r, "acme.blame"), ExtensionState::Enabled);
    assert!(r.permits(&first, AccessClass::Query(Sensitivity::History)));
}

#[test]
fn a_file_on_disk_cannot_claim_a_built_in() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), "fake", &v4("sorite.rust", "9.0.0", ""));
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &v4("sorite.rust", "1.0.0", ""),
        &none(),
    );
    r.discover(dir.path(), &none()).unwrap();
    let user: Vec<_> = r
        .records()
        .iter()
        .filter(|r| matches!(r.source, ExtensionSource::User(_)))
        .collect();
    assert_eq!(user.len(), 1);
    for record in user {
        assert!(
            matches!(&record.state, ExtensionState::Invalid(m) if m.contains("Sorite's own")),
            "{:?}",
            record.state
        );
        assert!(!record.is_built_in());
    }
    assert!(r.get("sorite.rust").unwrap().is_built_in());
    // The working name's `axiom.*` ids are not aliases (2026-12-17 rename).
    assert!(r.get("axiom.rust").is_none());
}

/// A format 4 manifest with a `zz` language and one adapter table body.
fn with_adapter(permissions: &str, adapter: &str) -> String {
    format!(
        "{}\n[[contributes.languages]]\nid = \"zz\"\nname = \"ZZ\"\nextensions = [\"zz\"]\n\n[[contributes.adapters]]\n{adapter}\n",
        v4("acme.zz", "1.0.0", permissions)
    )
}

const LS: &str = "permissions = [{ name = \"process.languageServer\", reason = \"Runs zz-ls\" }]";
const DA: &str = "permissions = [{ name = \"process.debugAdapter\", reason = \"Runs zz-dap\" }]";

#[test]
fn declared_adapters_are_data_and_refuse_anything_else() {
    // Accepted: a tool name, literal arguments, options as data.
    let good = with_adapter(
        LS,
        "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"\nargs = [\"--stdio\", \"$(rm -rf ~); {root}\"]\ninitialization_options = { strict = true }",
    );
    let manifest = Manifest::parse(&good).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(manifest.contributes.adapters[0].tool, "zz-ls");
    let debug = with_adapter(
        DA,
        "id = \"dbg\"\nkind = \"debug-adapter\"\nlanguages = [\"zz\"]\ntool = \"zz-dap\"\nadapter_type = \"zz\"\nlaunch = { program = \"{program}\", cwd = \"{cwd}\" }",
    );
    Manifest::parse(&debug).unwrap_or_else(|e| panic!("{e}"));

    let big = "x".repeat(ide_extensions::adapters::MAX_OPTIONS_BYTES);
    let cases: Vec<(String, &str)> = vec![
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"/usr/bin/zz-ls\"",
            ),
            "is a path",
        ),
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"./bin/zz-ls\"",
            ),
            "is a path",
        ),
        (
            with_adapter(
                "",
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"",
            ),
            "needs the `process.languageServer` permission",
        ),
        (
            with_adapter(
                DA,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"",
            ),
            "needs the `process.languageServer` permission",
        ),
        (
            with_adapter(
                LS,
                &format!(
                    "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"\ninitialization_options = {{ blob = \"{big}\" }}"
                ),
            ),
            "larger than",
        ),
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"\nargs = [\"--home={home}\"]",
            ),
            "unknown variable `{home}`",
        ),
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"rust\"]\ntool = \"zz-ls\"",
            ),
            "not a language this extension contributes",
        ),
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"\nargs = [\"a\\u0000b\"]",
            ),
            "without NUL",
        ),
        (
            with_adapter(
                DA,
                "id = \"dbg\"\nkind = \"debug-adapter\"\nlanguages = [\"zz\"]\ntool = \"zz-dap\"",
            ),
            "debug adapters need one",
        ),
        (
            with_adapter(
                DA,
                "id = \"dbg\"\nkind = \"debug-adapter\"\nlanguages = [\"zz\"]\ntool = \"zz-dap\"\nadapter_type = \"zz\"\nlaunch = { env = \"{secret}\" }",
            ),
            "unknown variable `{secret}`",
        ),
        (
            with_adapter(
                LS,
                "id = \"ls\"\nkind = \"language-server\"\nlanguages = [\"zz\"]\ntool = \"zz-ls\"\ncommand = \"sh -c zz-ls\"",
            ),
            "unknown field",
        ),
    ];
    for (text, why) in &cases {
        let found = ide_extensions::validate(text);
        assert!(
            found.iter().any(|d| d.message.contains(why)),
            "{why}: {found:#?}"
        );
        assert!(Manifest::parse(text).is_err(), "{why}");
    }

    // Older formats cannot declare adapters.
    let old = good
        .replace("manifest_version = 4", "manifest_version = 3")
        .replace("[host]\napi = \"^0.1\"", "engine = \"^0.1\"")
        .replace(LS, "");
    let found = ide_extensions::validate(&old);
    assert!(
        found.iter().any(|d| d
            .message
            .contains("`contributes.adapters` needs manifest_version 4")),
        "{found:#?}"
    );
}

/// A format 5 language extension: its language names a compiled-in
/// project provider (detection data), and it declares a non-language
/// capability (behaviour).
fn lazy_language(id: &str, extra: &str) -> String {
    format!(
        "manifest_version = 5\nid = \"{id}\"\nname = \"T\"\nversion = \"1.0.0\"\n{extra}\n\n[host]\napi = \"^0.1\"\n\n\
         [[contributes.languages]]\nid = \"golang\"\nname = \"Go\"\nextensions = [\"go\"]\n\n\
         [contributes.languages.providers]\nproject = \"{id}/project\"\n\n\
         [[contributes.capabilities]]\ncontract = \"sorite.decorations\"\nversion = 2\nprovider = \"{id}/marks\"\n"
    )
}

#[test]
fn project_and_service_kind_events_parse_and_print() {
    for text in ["onProject:rust", "onServiceKind:postgres"] {
        let event = ActivationEvent::parse(text, "a.b").unwrap();
        assert_eq!(event.name(), text);
    }
    assert_eq!(
        ActivationEvent::parse("onProject:rust", "a.b").unwrap(),
        ActivationEvent::Project("rust".into())
    );
    assert_eq!(
        ActivationEvent::parse("onServiceKind:redis", "a.b").unwrap(),
        ActivationEvent::ServiceKind("redis".into())
    );
    for bad in ["onProject:", "onProject:a b", "onServiceKind:../x"] {
        assert!(ActivationEvent::parse(bad, "a.b").is_err(), "{bad}");
    }
}

/// EM-007: an inactive language extension keeps its detection data (the
/// language and its providers) registered; its behaviour waits for an
/// event, and `onProject` wakes it. A disabled one is never woken.
#[test]
fn detection_data_stays_registered_while_inactive_and_on_project_wakes() {
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &lazy_language("a.go", "activation = [\"onProject:golang\"]"),
        &none(),
    );
    assert_eq!(r.get("a.go").unwrap().lifecycle, Lifecycle::Inactive);
    let c = r.active_contributions();
    assert!(c.languages.iter().any(|l| l.extension_id == "a.go"));
    let providers: Vec<&str> = c
        .capabilities
        .iter()
        .map(|b| b.item.provider.as_str())
        .collect();
    assert_eq!(providers, ["a.go/project"], "detection only, no behaviour");

    assert!(
        r.activate(&ActivationEvent::Project("rust".into()), None)
            .is_empty()
    );
    let woke = r.activate(&ActivationEvent::Project("golang".into()), None);
    assert_eq!(woke, ["a.go"]);
    let mut providers: Vec<String> = r
        .active_contributions()
        .capabilities
        .iter()
        .map(|b| b.item.provider.clone())
        .collect();
    providers.sort();
    assert_eq!(providers, ["a.go/marks", "a.go/project"]);

    // Detection alone never starts a disabled extension.
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &lazy_language("a.go", "activation = [\"onProject:golang\"]"),
        &none(),
    );
    assert_eq!(r.set_enabled("a.go", false), Ok(true));
    assert!(
        r.activate(&ActivationEvent::Project("golang".into()), None)
            .is_empty()
    );
    assert_eq!(r.get("a.go").unwrap().lifecycle, Lifecycle::Disabled);
    assert!(!r.active_contributions().mentions("a.go"));
}

/// EM-007: an event caused by activating an extension never activates
/// that extension or one that requires it (directly or not): it is
/// refused and reported, and nothing changes.
#[test]
fn an_activation_caused_by_its_own_consequence_is_refused() {
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &v4("a.base", "1.0.0", "activation = [\"onCommand:hello\"]"),
        &none(),
    );
    r.add(
        ExtensionSource::Bundled,
        &v4(
            "a.top",
            "1.0.0",
            "requires = [\"a.base\"]\nactivation = [\"onProject:golang\"]",
        ),
        &none(),
    );
    r.add(
        ExtensionSource::Bundled,
        &v4("a.other", "1.0.0", "activation = [\"onProject:golang\"]"),
        &none(),
    );
    let generation = r.generation();
    let cause = BTreeSet::from(["a.base".to_owned()]);
    let (woke, refused) =
        r.activate_caused(&ActivationEvent::Project("golang".into()), None, &cause);
    assert_eq!(woke, ["a.other"], "unrelated extensions still wake");
    assert_eq!(refused, ["a.top"]);
    assert_eq!(r.get("a.top").unwrap().lifecycle, Lifecycle::Inactive);
    assert_eq!(r.get("a.base").unwrap().lifecycle, Lifecycle::Inactive);
    assert!(r.generation() > generation);

    // With no cause the same event wakes it with its requirement.
    let (woke, refused) =
        r.activate_caused(&ActivationEvent::Project("golang".into()), None, &none());
    assert_eq!(woke, ["a.top"]);
    assert!(refused.is_empty());
    assert!(r.get("a.base").unwrap().is_active());
}

/// EM-008: leaving the enabled state ends a generation, so a lease taken
/// before is dead; a teardown in progress or failed shows in the status
/// and refuses enabling until it clears.
#[test]
fn generations_leases_and_teardown_state() {
    let mut r = ExtensionRegistry::new();
    r.add(
        ExtensionSource::Bundled,
        &v4("a.base", "1.0.0", "activation = [\"onStartup\"]"),
        &none(),
    );
    r.add(
        ExtensionSource::Bundled,
        &v4("a.top", "1.0.0", "requires = [\"a.base\"]"),
        &none(),
    );
    let lease = r.lease("a.base").unwrap();
    assert!(r.lease_live(&lease));
    assert_eq!(r.dependents_of("a.base"), ["a.top"]);

    assert_eq!(r.set_enabled("a.base", false), Ok(true));
    assert!(!r.lease_live(&lease), "disabled: the generation ended");
    assert!(r.lease("a.base").is_none());
    // The dependant lost its requirement: its generation ended too.
    assert_eq!(r.get("a.top").unwrap().generation, 1);

    let started = std::time::Instant::now();
    r.set_teardown(
        "a.base",
        Some(ide_extensions::Teardown {
            reason: "1 run".into(),
            failed: false,
            started,
        }),
    );
    let shown = r.get("a.base").unwrap().status();
    assert_eq!(shown.status, ide_extensions::Status::Disabled);
    assert!(shown.transient);
    assert_eq!(shown.reason.as_deref(), Some("stopping: 1 run"));
    let refused = r.set_enabled("a.base", true).unwrap_err();
    assert!(refused.contains("still stopping"), "{refused}");

    r.set_teardown(
        "a.base",
        Some(ide_extensions::Teardown {
            reason: "1 run after 10s".into(),
            failed: true,
            started,
        }),
    );
    let shown = r.get("a.base").unwrap().status();
    assert_eq!(shown.status, ide_extensions::Status::Failed);
    assert_eq!(
        shown.reason.as_deref(),
        Some("disable failed: 1 run after 10s")
    );
    let refused = r.set_enabled("a.base", true).unwrap_err();
    assert!(refused.contains("disable it again"), "{refused}");

    r.set_teardown("a.base", None);
    assert_eq!(r.set_enabled("a.base", true), Ok(true));
    let renewed = r.lease("a.base").unwrap();
    assert_ne!(renewed, lease, "a new generation");
    assert!(r.lease_live(&renewed));
    assert!(r.get("a.top").unwrap().is_enabled());
}

/// DS-005: a service can declare the one program that may be run for it,
/// terminals and run types. A declaration that leaves open where the
/// program goes, or names a path, is refused.
#[test]
fn a_service_declares_its_program_and_run_types() {
    let text = |program: &str, action: &str| {
        format!(
            "manifest_version = 6\nid = \"a.farm\"\nname = \"Farm\"\nversion = \"1.0.0\"\n\
             publisher = \"a\"\ndescription = \"A farm.\"\nlicense = \"MIT\"\n\
             categories = [\"services\"]\nactivation = [\"onServiceKind:a.farm/farm\"]\n\n\
             [host]\napi = \"^0.1\"\n\n\
             [[contributes.services]]\nid = \"farm\"\ntitle = \"Farm\"\n\
             connection_kinds = [{{ id = \"local\", title = \"This computer\" }}]\n\
             resource_kinds = [{{ id = \"worker\", title = \"Worker\" }}]\n\
             [[contributes.services.actions]]\nid = \"shell\"\ntitle = \"Open Terminal\"\n\
             kinds = [\"worker\"]\nterminal = true\n{action}\n\
             [contributes.services.program]\n{program}\n\
             [[contributes.services.program.commands]]\nid = \"run\"\nwords = [\"run\"]\n\
             classes = [\"execute\"]\nrefuse = [\"--at\"]\n\
             [[contributes.services.run_types]]\nid = \"worker\"\ntitle = \"Worker\"\n\
             classes = [\"execute\"]\n\
             fields = [{{ id = \"queue\", title = \"Queue\", required = true }}]\n"
        )
    };
    let good = "tool = \"farm\"\nendpoint_args = [\"--at\", \"{endpoint}\"]";
    let execute = "classes = [\"execute\"]\nmax_nodes = 1";
    let manifest = Manifest::parse(&text(good, execute)).unwrap();
    let service = &manifest.contributes.services[0];
    assert_eq!(service.program.as_ref().unwrap().tool, "farm");
    assert_eq!(service.run_types[0].fields[0].id, "queue");
    assert!(service.actions[0].terminal);
    for (program, action, why) in [
        (
            "tool = \"../farm\"\nendpoint_args = [\"{endpoint}\"]",
            execute,
            "a path",
        ),
        (
            "tool = \"farm\"\nendpoint_args = [\"--at\"]",
            execute,
            "no place",
        ),
        (
            good,
            "classes = [\"operate\"]\nmax_nodes = 1",
            "a terminal that does not run code",
        ),
    ] {
        assert!(Manifest::parse(&text(program, action)).is_err(), "{why}");
    }
}

/// A format 6 manifest with `tables` at its end.
fn v6(tables: &str) -> String {
    let text = v4("acme.data", "1.0.0", "").replace("manifest_version = 4", "manifest_version = 6");
    format!("{text}\n{tables}\n")
}

#[test]
fn references_and_templates_are_checked_and_need_format_6() {
    let reference = |rest: &str| {
        v6(&format!(
            "[[contributes.references]]\nid = \"jobs\"\n{rest}"
        ))
    };
    let name = "[[contributes.references.names]]\nfrom = [\"jobs/*/needs\"]\nto = \"jobs\"";
    let template = |rest: &str| v6(&format!("[[contributes.templates]]\nid = \"job\"\n{rest}"));
    let body = "prefix = \"job\"\nbody = \"job:\\n\\trun: ${1:x}\"\nlanguages = [\"yaml\"]";

    let good = [
        reference(&format!("files = [\"jobs.yaml\"]\n{name}")),
        template(body),
    ];
    for text in &good {
        assert_eq!(ide_extensions::validate(text), []);
        let old = text.replace("manifest_version = 6", "manifest_version = 5");
        let why = Manifest::parse(&old).unwrap_err().to_string();
        assert!(
            why.contains("format 6") || why.contains("manifest_version"),
            "{why}"
        );
    }
    let long = "x".repeat(5000);
    for (text, field) in [
        (reference(&format!("files = []\n{name}")), "files"),
        (reference("files = [\"jobs.yaml\"]"), "names"),
        (
            reference(
                "files = [\"a.yaml\"]\n[[contributes.references.names]]\nfrom = []\nto = \"jobs\"",
            ),
            "names",
        ),
        (
            reference(&format!(
                "files = [\"a.yaml\"]\n[[contributes.references.paths]]\nfrom = [\"{long}\"]"
            )),
            "paths",
        ),
        (
            template(&body.replace("\"job\"", "\"two words\"")),
            "prefix",
        ),
        (template(&body.replace("run:", &long)), "body"),
        (template(&body.replace("run:", "\\u0007")), "body"),
        (template(&body.replace("[\"yaml\"]", "[]")), "languages"),
    ] {
        let found = ide_extensions::validate(&text);
        assert!(
            found.iter().any(|d| d.path.contains(field)),
            "{field}: {found:?}"
        );
    }
}

#[test]
fn a_file_name_ends_in_a_star_or_has_none() {
    let language = |name: &str| {
        v6(&format!(
            "[[contributes.languages]]\nid = \"zz\"\nname = \"ZZ\"\nfile_names = [\"{name}\"]"
        ))
    };
    for good in ["Recipe", "Recipe.*", "docker-bake.hcl"] {
        assert_eq!(ide_extensions::validate(&language(good)), [], "{good}");
    }
    for bad in ["*", ".*", "*.zz", "a*b", "Recipe*", "dir/Recipe", "Re*.*"] {
        assert_ne!(ide_extensions::validate(&language(bad)), [], "{bad}");
    }
}

/// EM-017: code is named with its digest, and an extension that has some
/// is used only where code runs.
#[test]
fn code_is_named_exactly_and_needs_a_sorite_that_runs_it() {
    let digest = "0a".repeat(32);
    let text = |code: &str, commands: &str| {
        format!(
            "manifest_version = 7\nid = \"a.farm\"\nname = \"Farm\"\nversion = \"1.0.0\"\n\
             [host]\napi = \"^0.1\"\n{code}\n{commands}"
        )
    };
    let code = format!("[code]\nkind = \"module\"\nfile = \"farm.wasm\"\nsha256 = \"{digest}\"");
    let call = "[[contributes.commands]]\nid = \"count\"\ntitle = \"Count\"\naction = { call = \"count\" }\n";
    let good = text(&code, call);
    let manifest = Manifest::parse(&good).unwrap();
    assert_eq!(manifest.code.as_ref().unwrap().digest(), Some([10; 32]));
    for (wrong, why) in [
        (good.replace("= 7", "= 6"), "needs manifest_version 7"),
        (text("", call), "no code to call"),
        (
            good.replace("farm.wasm", "../farm.wasm"),
            "beside the manifest",
        ),
        (
            good.replace("farm.wasm", "sub/farm.wasm"),
            "beside the manifest",
        ),
        (good.replace(&digest, "0a"), "64 lower-case"),
        (good.replace(&digest, &"0A".repeat(32)), "64 lower-case"),
        (good.replace("\"module\"", "\"library\""), "library"),
        (
            good.replace("call = \"count\"", "call = \"a b\""),
            "a call's name",
        ),
    ] {
        let err = Manifest::parse(&wrong).unwrap_err().to_string();
        assert!(err.contains(why), "{why}: {err}");
    }
    let dir = tempfile::tempdir().unwrap();
    let mut registry = ExtensionRegistry::new();
    let none = BTreeSet::new();
    registry.add(
        ExtensionSource::User(dir.path().to_path_buf()),
        &good,
        &none,
    );
    let state = |r: &ExtensionRegistry| r.get("a.farm").unwrap().state.clone();
    assert!(matches!(state(&registry), ExtensionState::Incompatible(why) if why.contains("code")));
    registry.set_runs_code(true);
    assert_eq!(state(&registry), ExtensionState::Enabled);
    registry.set_runs_code(false);
    assert!(matches!(state(&registry), ExtensionState::Incompatible(_)));
    let mut registry = ExtensionRegistry::new();
    registry.set_runs_code(true);
    registry.add(ExtensionSource::Bundled, &good, &none);
    assert!(matches!(state(&registry), ExtensionState::Invalid(_)));
}
