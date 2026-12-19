//! Phase 3 028: npm, pnpm and Yarn dependency graphs from fixtures. The
//! same workspace (a root package and one member, two versions of `ms` and
//! of `is-number`) was locked by npm, pnpm and Yarn 1 (and written in Yarn
//! 2+'s format); each lockfile must give the same graph. Reading is pure;
//! `ide-core`'s `dependencies_real.rs` compares with what each package
//! manager lists.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencyKind, DependencySource, Facts, Location, Origin,
};
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    SnapshotLimits, WorkspaceSnapshot,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dependencies")
        .join(name)
}

fn provider() -> Arc<dyn LanguageProvider> {
    ide_lang_javascript::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.javascript/dependencies")
        .expect("the Node dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.javascript/project#.".into(),
        provider: ProviderId::parse("sorite.javascript/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("javascript"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    }
}

fn read_at(root: &Path) -> Result<DependencyGraph, ProviderError> {
    let p = provider();
    let project = project(root);
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    let files = p.dependency_files(&project, &snapshot);
    let texts: Vec<(String, _, String)> = files
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                f.role,
                std::fs::read_to_string(root.join(&f.path)).unwrap(),
            )
        })
        .collect();
    let sources: Vec<DependencySource<'_>> = texts
        .iter()
        .map(|(path, role, text)| DependencySource {
            path,
            role: *role,
            text,
        })
        .collect();
    p.read_dependencies(&project, &sources)
}

fn edges(g: &DependencyGraph) -> Vec<String> {
    let mut out: Vec<String> = g
        .edges
        .iter()
        .map(|e| {
            format!(
                "{} -> {} {:?}",
                g.packages[e.from].id, g.packages[e.to].id, e.kind
            )
        })
        .collect();
    out.sort();
    out
}

const WANT: &[&str] = &[
    "debug@4.4.3 -> ms@2.1.3 Normal",
    "is-odd@3.0.1 -> is-number@6.0.0 Normal",
    "shop@1.0.0 -> debug@4.4.3 Normal",
    "shop@1.0.0 -> is-odd@3.0.1 Dev",
    "shop@1.0.0 -> util@0.1.0 Normal",
    "util@0.1.0 -> is-number@7.0.0 Normal",
    "util@0.1.0 -> ms@2.0.0 Normal",
];

#[test]
fn every_lockfile_pins_the_same_workspace_graph() {
    for name in ["npm", "pnpm", "yarn", "berry"] {
        let g = read_at(&fixture(name)).unwrap();
        g.check().unwrap();
        assert_eq!(g.facts, Facts::Locked, "{name}");
        assert_eq!(edges(&g), WANT, "{name}: {:?}", g.notes);
        assert!(g.missing.is_empty(), "{name}: {:?}", g.missing);
        let util = &g.packages[g.find("util@0.1.0").unwrap()];
        assert_eq!(util.origin, Origin::Member, "{name}");
        assert_eq!(
            g.packages[g.find("ms@2.0.0").unwrap()].origin,
            Origin::Registry(Some("npm".into())),
            "{name}"
        );
        // The member's edge carries its requirement and where it is written.
        let shop = g.find("shop@1.0.0").unwrap();
        let debug = g.find("debug@4.4.3").unwrap();
        let edge = g
            .edges
            .iter()
            .find(|e| e.from == shop && e.to == debug)
            .unwrap();
        assert_eq!(edge.requested.as_deref(), Some("^4.3.0"), "{name}");
        if name == "npm" {
            // package-lock.json says where it is installed, and its licence.
            let info = &g.packages[debug].info;
            assert_eq!(info.files.as_deref(), Some("node_modules/debug"));
            assert_eq!(info.license.as_deref(), Some("MIT"));
        }
        assert_eq!(
            edge.location,
            Some(Location::key("package.json", &["dependencies", "debug"])),
            "{name}"
        );
    }
}

#[test]
fn without_a_lockfile_the_manifests_declare_the_graph() {
    let dir = tempfile::tempdir().unwrap();
    for (rel, text) in [
        (
            "package.json",
            include_str!("fixtures/dependencies/npm/package.json"),
        ),
        (
            "packages/util/package.json",
            include_str!("fixtures/dependencies/npm/packages/util/package.json"),
        ),
    ] {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert_eq!(
        edges(&g),
        [
            "shop@1.0.0 -> debug Normal",
            "shop@1.0.0 -> is-odd Dev",
            "shop@1.0.0 -> util@0.1.0 Normal",
            "util@0.1.0 -> is-number Normal",
            "util@0.1.0 -> ms Normal",
        ]
    );
}

#[test]
fn a_declared_dependency_the_lockfile_lacks_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let root = fixture("npm");
    for rel in ["package-lock.json", "packages/util/package.json"] {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(root.join(rel), path).unwrap();
    }
    let manifest = std::fs::read_to_string(root.join("package.json"))
        .unwrap()
        .replace("\"debug\"", "\"left-pad\": \"^1.3.0\",\n    \"debug\"");
    std::fs::write(dir.path().join("package.json"), manifest).unwrap();
    let g = read_at(dir.path()).unwrap();
    let missing: Vec<_> = g.missing.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(missing, ["left-pad"]);
    assert_eq!(g.missing[0].kind, DependencyKind::Normal);
}

#[test]
fn invalid_files_are_reported_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("package.json"), "{ \"name\": ").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("package.json is not valid JSON"), "{err}");

    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"a","version":"1.0.0","dependencies":{"ms":"^2"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("pnpm-lock.yaml"), "importers: [\n").unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("pnpm-lock.yaml is not valid YAML")),
        "{:?}",
        g.notes
    );
    // npm 6 lockfiles (no `packages`): declared, with the reason.
    std::fs::remove_file(dir.path().join("pnpm-lock.yaml")).unwrap();
    std::fs::write(
        dir.path().join("package-lock.json"),
        r#"{"lockfileVersion":1,"dependencies":{}}"#,
    )
    .unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes.iter().any(|n| n.contains("lockfile version 1")),
        "{:?}",
        g.notes
    );
}

#[test]
fn a_huge_lockfile_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"a","version":"1.0.0","dependencies":{"p0":"1.0.0"}}"#,
    )
    .unwrap();
    let n = ide_language_api::dependencies::MAX_PACKAGES + 10;
    let mut packages = serde_json::Map::new();
    packages.insert(
        "".into(),
        serde_json::json!({"name": "a", "version": "1.0.0"}),
    );
    for i in 0..n {
        packages.insert(
            format!("node_modules/p{i}"),
            serde_json::json!({"version": "1.0.0", "dependencies": {format!("p{}", i + 1): "1.0.0"}}),
        );
    }
    let lock = serde_json::json!({"lockfileVersion": 3, "packages": packages});
    std::fs::write(dir.path().join("package-lock.json"), lock.to_string()).unwrap();
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert!(g.truncated);
    assert_eq!(
        g.packages.len(),
        ide_language_api::dependencies::MAX_PACKAGES
    );
}

#[test]
fn resolving_lists_what_is_installed_with_the_projects_manager() {
    let cases = [
        ("npm", "npm", vec!["ls", "--all", "--json"]),
        (
            "pnpm",
            "pnpm",
            vec!["list", "--recursive", "--depth", "Infinity", "--json"],
        ),
        ("yarn", "yarn", vec!["list", "--json", "--no-progress"]),
        (
            "berry",
            "yarn",
            vec!["info", "--all", "--recursive", "--json"],
        ),
    ];
    for (name, program, args) in cases {
        let root = fixture(name);
        let cmd = provider()
            .resolve_dependencies(&project(&root), Path::new("/tmp"))
            .unwrap();
        assert_eq!(cmd.invocation.program, PathBuf::from(program), "{name}");
        assert_eq!(cmd.invocation.args, args, "{name}");
        assert_eq!(cmd.invocation.cwd, root);
    }
}

/// Yarn 2+ cannot run here; its `yarn info --json` lines, as Yarn 4
/// prints them for the berry fixture, are read into the same graph.
#[test]
fn yarn_info_lines_read_as_the_resolved_graph() {
    let root = fixture("berry");
    let text = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    let (a, b) = (text("package.json"), text("packages/util/package.json"));
    let files = [
        DependencySource {
            path: "package.json",
            role: ide_language_api::dependencies::FileRole::Manifest,
            text: &a,
        },
        DependencySource {
            path: "packages/util/package.json",
            role: ide_language_api::dependencies::FileRole::Manifest,
            text: &b,
        },
    ];
    let lines = r#"{"value":"debug@npm:4.4.3","children":{"Version":"4.4.3","Dependencies":[{"descriptor":"ms@npm:^2.1.3","locator":"ms@npm:2.1.3"}]}}
{"value":"is-number@npm:6.0.0","children":{"Version":"6.0.0"}}
{"value":"is-number@npm:7.0.0","children":{"Version":"7.0.0"}}
{"value":"is-odd@npm:3.0.1","children":{"Version":"3.0.1","Dependencies":[{"descriptor":"is-number@npm:^6.0.0","locator":"is-number@npm:6.0.0"}]}}
{"value":"ms@npm:2.0.0","children":{"Version":"2.0.0"}}
{"value":"ms@npm:2.1.3","children":{"Version":"2.1.3"}}
{"value":"shop@workspace:.","children":{"Version":"0.0.0-use.local","Dependencies":[{"descriptor":"debug@npm:^4.3.0","locator":"debug@npm:4.4.3"},{"descriptor":"is-odd@npm:^3.0.1","locator":"is-odd@npm:3.0.1"},{"descriptor":"util@workspace:packages/util","locator":"util@workspace:packages/util"}]}}
{"value":"util@workspace:packages/util","children":{"Version":"0.0.0-use.local","Dependencies":[{"descriptor":"is-number@npm:^7.0.0","locator":"is-number@npm:7.0.0"},{"descriptor":"ms@npm:2.0.0","locator":"ms@npm:2.0.0"}]}}
"#;
    let g = provider()
        .read_resolved(
            &project(&root),
            &ide_language_api::dependencies::ResolvedOutput {
                text: lines,
                files: &files,
                folder: Path::new("/tmp"),
            },
        )
        .unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Resolved);
    assert_eq!(edges(&g), WANT);
}
