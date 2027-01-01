//! The Extensions view model (EM-004): rows, chip counts, details, reverse
//! dependencies, grants per workspace, origin and list-state restore.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ide_extensions::view::{Origin, sort_keys};
use ide_extensions::{
    ExtensionDetails, ExtensionRegistry, ExtensionSource, ExtensionsView, Grants, Installations,
    ListState, Status, Trust,
};

fn ext(id: &str, top: &str, tables: &str) -> String {
    format!(
        "manifest_version = 5\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n{top}\n\n[host]\napi = \"^0.1\"\n{tables}"
    )
}

fn registry(dir: &Path) -> ExtensionRegistry {
    let mut registry =
        ExtensionRegistry::with_identity(Installations::default(), Grants::default(), "ws-a");
    for path in common::bundled_manifests() {
        let text = fs::read_to_string(path).unwrap();
        registry.add(ExtensionSource::Bundled, &text, &BTreeSet::new());
    }
    let user = [
        (
            "acme.base",
            "publisher = \"acme\"\ndescription = \"Base.\"\nlicense = \"MIT\"\nrepository = \"https://example.org/base\"",
            "\n[[authors]]\nname = \"Ada\"\n\n[[contributes.settings]]\nid = \"level\"\ntitle = \"Level\"\nvalue = { integer = { default = 1, min = 0, max = 3 } }\n",
        ),
        (
            "acme.child",
            "publisher = \"acme\"\nrequires = [{ id = \"acme.base\", version = \"^1\" }]\npermissions = [{ name = \"vcs.read\", reason = \"Shows blame\" }]\nactivation = [\"onWorkspaceContains:go.mod\"]",
            "\n[compatibility]\nplatforms = [\"linux\", \"macos\", \"windows\"]\n",
        ),
    ];
    for (id, top, tables) in user {
        let folder = dir.join(id);
        fs::create_dir_all(&folder).unwrap();
        registry.add(
            ExtensionSource::User(folder),
            &ext(id, top, tables),
            &BTreeSet::new(),
        );
    }
    registry
}

#[test]
fn the_list_has_rows_chip_counts_and_the_query() {
    let dir = tempfile::tempdir().unwrap();
    let r = registry(dir.path());
    let view = ExtensionsView::build(&r, "");
    assert_eq!(view.rows.len(), 38);
    assert_eq!(view.facets.installed, 38);
    assert_eq!(view.facets.bundled, 36);
    assert_eq!(view.facets.official, 36);
    assert_eq!(view.facets.third_party, 2);
    assert_eq!(view.facets.verified, 0);
    assert_eq!(view.facets.awaiting_permissions, 1);
    let languages = view
        .facets
        .categories
        .iter()
        .find(|(c, _)| *c == "languages")
        .unwrap()
        .1;
    assert_eq!(languages, 10);
    assert_eq!(
        view.facets.categories.len(),
        ide_extensions::categories::CATEGORIES.len()
    );
    assert_eq!(view.generation, r.generation());
    // Rows carry what the list shows.
    let rust = view.rows.iter().find(|r| r.id == "sorite.rust").unwrap();
    assert_eq!(rust.trust, Trust::Bundled);
    assert_eq!(rust.authors, ["Sorite"]);
    assert_eq!(rust.publisher, "sorite");
    assert!(rust.categories.contains(&"languages"));
    assert!(rust.tags.contains(&"cargo".to_owned()));
    assert_eq!(rust.version, "0.3.0");
    let base = view.rows.iter().find(|r| r.id == "acme.base").unwrap();
    assert!(base.has_settings);
    let rust_settings = &r
        .get("sorite.rust")
        .unwrap()
        .manifest
        .as_ref()
        .unwrap()
        .contributes
        .settings;
    assert_eq!(rust.has_settings, !rust_settings.is_empty());
    // Filters and sorts come from the one query.
    for (text, expected) in [
        ("@thirdparty", vec!["acme.base", "acme.child"]),
        ("@permissions", vec!["acme.child"]),
        ("@author:ada", vec!["acme.base"]),
        (
            "@publisher:acme @sort:name",
            vec!["acme.base", "acme.child"],
        ),
    ] {
        let view = ExtensionsView::build(&r, text);
        let ids: Vec<&str> = view.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, expected, "{text}");
        assert!(view.problems.is_empty(), "{text}");
    }
    let view = ExtensionsView::build(&r, "@sort:cpu");
    assert!(!view.sort_available);
    assert!(view.problems.is_empty());
    let usage = |memory_kib, cpu_percent| ide_extensions::query::Usage {
        memory_kib,
        cpu_percent,
    };
    let measured = [
        ("acme.base".to_owned(), usage(Some(10), Some(0.5))),
        ("sorite.rust".to_owned(), usage(Some(900), None)),
        ("acme.child".to_owned(), usage(None, Some(7.0))),
    ]
    .into();
    for (text, expected) in [
        ("@sort:memory", ["sorite.rust", "acme.base"]),
        ("@sort:cpu", ["acme.child", "acme.base"]),
    ] {
        let view = ExtensionsView::build_measured(&r, text, Some(&measured));
        assert!(view.sort_available);
        let ids: Vec<&str> = view.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids[..2], expected, "{text}");
    }
    assert_eq!(sort_keys().len(), 9);
}

#[test]
fn details_show_every_section() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = registry(dir.path());
    let base = ExtensionDetails::build(&r, "acme.base").unwrap();
    assert_eq!(base.description, "Base.");
    assert_eq!(base.license.as_deref(), Some("MIT"));
    assert_eq!(base.repository.as_deref(), Some("https://example.org/base"));
    assert_eq!(base.authors[0].name, "Ada");
    assert_eq!(base.dependents, ["acme.child"]);
    assert_eq!(base.contributions, [("settings", 1)]);
    assert_eq!(base.manifest_version, Some(5));
    assert_eq!(base.platforms, None);
    assert_eq!(base.signer, None);
    match &base.origin {
        Origin::Folder {
            location,
            digest,
            first_seen,
            last_changed,
            package,
        } => {
            assert!(location.ends_with("acme.base"));
            assert!(digest.starts_with("sha256:"));
            assert!(first_seen.is_some() && last_changed.is_some());
            assert_eq!(*package, None);
        }
        other => panic!("{other:?}"),
    }
    let child = ExtensionDetails::build(&r, "acme.child").unwrap();
    assert_eq!(child.requires.len(), 1);
    assert_eq!(child.requires[0].id, "acme.base");
    assert_eq!(child.requires[0].version.as_deref(), Some("^1"));
    assert!(child.requires[0].satisfied);
    assert_eq!(
        child.permissions,
        [("vcs.read".to_owned(), "Shows blame".to_owned())]
    );
    assert!(child.granted.is_empty());
    assert_eq!(child.row.status.status, Status::AwaitingPermissions);
    assert_eq!(child.platforms.as_ref().map(Vec::len), Some(3));
    assert!(
        child
            .activation
            .contains(&"onWorkspaceContains:go.mod".to_owned())
    );
    // Grants per workspace, the open one first.
    // (Not enabled yet, so taken from the record rather than install_of.)
    let install = r.get("acme.child").unwrap().install.clone().unwrap();
    r.grants_mut().grant(
        install.key(),
        "ws-b",
        BTreeSet::from(["vcs.read".to_owned()]),
    );
    r.grant(&install).unwrap();
    let child = ExtensionDetails::build(&r, "acme.child").unwrap();
    assert_eq!(child.granted[0].0, "ws-a");
    assert_eq!(child.granted[1].0, "ws-b");
    assert_eq!(child.row.status.status, Status::Inactive);
    // Bundled: built in, contributions by kind, activation events.
    let rust = ExtensionDetails::build(&r, "sorite.rust").unwrap();
    assert_eq!(rust.origin, Origin::BuiltIn);
    assert!(
        rust.contributions
            .iter()
            .any(|(k, n)| *k == "languages" && *n == 1)
    );
    // Lazy since EM-007: its language, a build marker or a project.
    assert!(!rust.activation.contains(&"onStartup".to_owned()));
    assert!(rust.activation.contains(&"onLanguage:rust".to_owned()));
    assert!(
        rust.activation
            .contains(&"onWorkspaceContains:Cargo.toml".to_owned())
    );
    assert!(rust.activation.contains(&"onProject:rust".to_owned()));
    assert!(ExtensionDetails::build(&r, "nobody.here").is_none());
    // A dependency that is not enabled is reported unsatisfied.
    r.set_enabled("acme.base", false).unwrap();
    let child = ExtensionDetails::build(&r, "acme.child").unwrap();
    assert!(!child.requires[0].satisfied);
}

#[test]
fn list_state_restores_selection_and_scroll_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let r = registry(dir.path());
    let state = ListState {
        query: "@publisher:acme".into(),
        selected: Some("acme.child".into()),
        anchor: Some("acme.base".into()),
    };
    let view = ExtensionsView::build(&r, &state.query);
    let (selected, anchor) = view.restore(&state);
    assert_eq!(selected.unwrap().id, "acme.child");
    assert_eq!(anchor.unwrap().id, "acme.base");
    // A selection that is no longer listed is dropped; the anchor falls
    // back to the first row.
    let gone = ListState {
        query: "@publisher:acme".into(),
        selected: Some("sorite.rust".into()),
        anchor: Some("sorite.rust".into()),
    };
    let (selected, anchor) = view.restore(&gone);
    assert!(selected.is_none());
    assert_eq!(anchor.unwrap().id, "acme.base");
}

/// Advisory: building the list over 256 records (printed only).
#[test]
fn building_the_view_over_256_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = ExtensionRegistry::new();
    for i in 0..256 {
        let folder = dir.path().join(format!("e{i}"));
        fs::create_dir_all(&folder).unwrap();
        r.add(
            ExtensionSource::User(folder),
            &ext(&format!("acme.e{i:03}"), "tags = [\"x\"]", ""),
            &BTreeSet::new(),
        );
    }
    let started = std::time::Instant::now();
    let view = ExtensionsView::build(&r, "");
    let elapsed = started.elapsed();
    assert_eq!(view.rows.len(), 256);
    println!("view over 256 records: {elapsed:?} (advisory)");
}
