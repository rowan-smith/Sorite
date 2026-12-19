//! Phase 3 028: the Cargo dependency graph from fixtures. Reading is pure
//! (no process, no network); `dependencies_real.rs` compares it with what
//! `cargo metadata` resolves.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencyKind, DependencySource, Facts, Location, Origin,
};
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProviderError, SnapshotLimits,
    WorkspaceSnapshot,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dependencies")
        .join(name)
}

fn provider() -> Arc<dyn LanguageProvider> {
    ide_lang_rust::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.rust/dependencies")
        .expect("the Cargo dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.rust/project#.".into(),
        provider: ide_language_api::prelude::ProviderId::parse("sorite.rust/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("rust"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    }
}

/// What the host does: list, read, and pass the text.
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

fn edges_of<'a>(g: &'a DependencyGraph, from: &str) -> Vec<(&'a str, DependencyKind)> {
    let i = g.find(from).unwrap_or_else(|| panic!("no package {from}"));
    let mut out: Vec<_> = g
        .edges
        .iter()
        .filter(|e| e.from == i)
        .map(|e| (g.packages[e.to].id.as_str(), e.kind))
        .collect();
    out.sort();
    out
}

#[test]
fn the_lockfile_pins_the_workspace_graph() {
    let g = read_at(&fixture("locked")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked);
    assert_eq!(
        g.packages[g.find("app@0.2.0").unwrap()].origin,
        Origin::Member
    );
    assert_eq!(
        edges_of(&g, "app@0.2.0"),
        [
            ("rand@0.8.5", DependencyKind::Normal),
            ("serde@1.0.210", DependencyKind::Normal),
            ("tempfile@3.12.0", DependencyKind::Dev),
            ("util@0.2.0", DependencyKind::Normal),
        ]
    );
    // The member's edge carries what its manifest asks for and where.
    let app = g.find("app@0.2.0").unwrap();
    let serde = g.find("serde@1.0.210").unwrap();
    let edge = g
        .edges
        .iter()
        .find(|e| e.from == app && e.to == serde)
        .unwrap();
    assert_eq!(
        edge.requested.as_deref(),
        Some("1.0"),
        "workspace = true inherits"
    );
    assert_eq!(
        edge.location,
        Some(Location::key(
            "crates/app/Cargo.toml",
            &["dependencies", "serde"]
        ))
    );
    // Two versions of rand and rand_core: both kept, so duplicates show.
    for name in ["rand", "rand_core"] {
        assert_eq!(
            g.packages.iter().filter(|p| p.name == name).count(),
            2,
            "{name}"
        );
    }
    assert_eq!(
        g.packages[g.find("rand@0.7.3").unwrap()].origin,
        Origin::Registry(Some("crates.io".into()))
    );
    // The dev-dependency cycle util -> app -> util is in the graph.
    assert!(edges_of(&g, "util@0.2.0").contains(&("app@0.2.0", DependencyKind::Dev)));
    // Transitive edges come from the lockfile.
    assert_eq!(
        edges_of(&g, "tempfile@3.12.0"),
        [("fastrand@2.1.0", DependencyKind::Normal)]
    );
    // Declared but not locked: reported, with where it is written.
    let missing: Vec<_> = g.missing.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(missing, ["missing-one"]);
    assert_eq!(
        g.missing[0].location,
        Some(Location::key(
            "crates/app/Cargo.toml",
            &["dependencies", "missing-one"]
        ))
    );
}

#[test]
fn without_a_lockfile_the_manifests_declare_the_graph() {
    let g = read_at(&fixture("paths")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert_eq!(
        edges_of(&g, "cli@1.0.0"),
        [
            ("core-lib@1.0.0", DependencyKind::Normal),
            ("macros@0.1.0", DependencyKind::Dev),
        ]
    );
    assert_eq!(
        edges_of(&g, "core-lib@1.0.0"),
        [("macros@0.1.0", DependencyKind::Build)]
    );
    assert!(g.packages.iter().all(|p| p.origin == Origin::Member));
}

#[test]
fn invalid_files_are_reported_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "[package\nname = ").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("Cargo.toml is not valid TOML"), "{err}");

    // A broken lockfile: the declared graph, with a note.
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[dependencies]\nserde = \"1\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("Cargo.lock"), "[[package]\n").unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("Cargo.lock is not valid")),
        "{:?}",
        g.notes
    );
}

#[test]
fn a_huge_lockfile_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let n = ide_language_api::dependencies::MAX_PACKAGES + 10;
    let mut lock = String::from(
        "version = 4\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\ndependencies = [\"p0\"]\n",
    );
    for i in 0..n {
        lock += &format!(
            "[[package]]\nname = \"p{i}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"p{}\"]\n",
            i + 1
        );
    }
    std::fs::write(dir.path().join("Cargo.lock"), lock).unwrap();
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert!(g.truncated);
    assert_eq!(
        g.packages.len(),
        ide_language_api::dependencies::MAX_PACKAGES
    );
}

#[test]
fn resolving_asks_cargo_never_to_rewrite_the_lockfile() {
    let root = fixture("locked");
    let cmd = provider()
        .resolve_dependencies(&project(&root), Path::new("/tmp"))
        .unwrap();
    assert_eq!(cmd.invocation.program, PathBuf::from("cargo"));
    assert_eq!(
        cmd.invocation.args,
        ["metadata", "--format-version", "1", "--locked"]
    );
    assert_eq!(cmd.invocation.cwd, root);
    assert!(cmd.output_file.is_none());
}
