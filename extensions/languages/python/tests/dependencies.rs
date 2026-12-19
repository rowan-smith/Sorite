//! Phase 3 028: Python dependency graphs from fixtures. The same project
//! was locked by uv (which split `iniconfig` by Python version) and by
//! Poetry; a requirements-only project has no lockfile. Reading is pure;
//! `ide-core`'s `dependencies_real.rs` compares with what an interpreter
//! has installed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencySource, Facts, FileRole, Location, Place, ResolvedOutput,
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
    ide_lang_python::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.python/dependencies")
        .expect("the Python dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.python/project#.".into(),
        provider: ProviderId::parse("sorite.python/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("python"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    }
}

fn texts(root: &Path) -> Vec<(String, FileRole, String)> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    provider()
        .dependency_files(&project(root), &snapshot)
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                f.role,
                std::fs::read_to_string(root.join(&f.path)).unwrap(),
            )
        })
        .collect()
}

fn sources(texts: &[(String, FileRole, String)]) -> Vec<DependencySource<'_>> {
    texts
        .iter()
        .map(|(path, role, text)| DependencySource {
            path,
            role: *role,
            text,
        })
        .collect()
}

fn read_at(root: &Path) -> Result<DependencyGraph, ProviderError> {
    let t = texts(root);
    provider().read_dependencies(&project(root), &sources(&t))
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

#[test]
fn uv_lock_pins_the_graph_with_its_version_split() {
    let g = read_at(&fixture("uv")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked);
    assert_eq!(
        edges(&g),
        [
            "python-dateutil@2.9.0.post0 -> six@1.17.0 Normal",
            "shop@1.0.0 -> attrs@26.1.0 Normal",
            "shop@1.0.0 -> iniconfig@2.1.0 Dev",
            "shop@1.0.0 -> iniconfig@2.3.1 Dev",
            "shop@1.0.0 -> python-dateutil@2.9.0.post0 Normal",
            "shop@1.0.0 -> six@1.17.0 Optional",
        ]
    );
    assert!(g.missing.is_empty(), "{:?}", g.missing);
    let shop = g.find("shop@1.0.0").unwrap();
    let attrs = g.find("attrs@26.1.0").unwrap();
    let e = g
        .edges
        .iter()
        .find(|e| e.from == shop && e.to == attrs)
        .unwrap();
    assert_eq!(e.requested.as_deref(), Some(">=23"));
    assert_eq!(
        e.location,
        Some(Location::key(
            "pyproject.toml",
            &["project", "dependencies", "1"]
        ))
    );
}

#[test]
fn poetry_lock_pins_the_graph() {
    let g = read_at(&fixture("poetry")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked);
    assert_eq!(
        edges(&g),
        [
            "python-dateutil@2.9.0.post0 -> six@1.17.0 Normal",
            "shop@1.0.0 -> attrs@26.1.0 Normal",
            "shop@1.0.0 -> iniconfig@2.1.0 Dev",
            "shop@1.0.0 -> python-dateutil@2.9.0.post0 Normal",
        ]
    );
    let shop = g.find("shop@1.0.0").unwrap();
    let e = g
        .edges
        .iter()
        .find(|e| e.from == shop && g.packages[e.to].name == "iniconfig")
        .unwrap();
    assert_eq!(
        e.location,
        Some(Location::key(
            "pyproject.toml",
            &[
                "tool",
                "poetry",
                "group",
                "dev",
                "dependencies",
                "iniconfig"
            ]
        ))
    );
}

#[test]
fn requirements_files_declare_the_graph() {
    let g = read_at(&fixture("req")).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    let e: Vec<String> = edges(&g);
    assert_eq!(
        e,
        [
            "(project) -> attrs Normal",
            "(project) -> iniconfig Dev",
            "(project) -> python-dateutil Normal",
        ]
    );
    let text = std::fs::read_to_string(fixture("req/requirements.txt")).unwrap();
    let attrs = g
        .edges
        .iter()
        .find(|e| g.packages[e.to].name == "attrs")
        .unwrap();
    let Place::Bytes(r) = &attrs.location.as_ref().unwrap().place else {
        panic!("a byte range")
    };
    assert_eq!(&text[r.clone()], "attrs>=23");
}

#[test]
fn a_declaration_the_lockfile_lacks_is_missing_and_bad_files_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fixture("uv/uv.lock"), dir.path().join("uv.lock")).unwrap();
    let manifest = std::fs::read_to_string(fixture("uv/pyproject.toml"))
        .unwrap()
        .replace("\"attrs>=23\",", "\"attrs>=23\",\n    \"requests>=2\",");
    std::fs::write(dir.path().join("pyproject.toml"), manifest).unwrap();
    let g = read_at(dir.path()).unwrap();
    let missing: Vec<_> = g.missing.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(missing, ["requests"]);

    std::fs::write(dir.path().join("uv.lock"), "[[package]\n").unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("uv.lock is not valid TOML")),
        "{:?}",
        g.notes
    );

    std::fs::write(dir.path().join("pyproject.toml"), "[project\n").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("pyproject.toml is not valid TOML"), "{err}");
}

#[test]
fn a_huge_lockfile_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"a\"\nversion = \"1\"\ndependencies = [\"p0\"]\n",
    )
    .unwrap();
    let n = ide_language_api::dependencies::MAX_PACKAGES + 10;
    let mut lock = String::from(
        "version = 1\n[[package]]\nname = \"a\"\nversion = \"1\"\nsource = { virtual = \".\" }\ndependencies = [{ name = \"p0\" }]\n",
    );
    for i in 0..n {
        lock += &format!(
            "[[package]]\nname = \"p{i}\"\nversion = \"1\"\nsource = {{ registry = \"https://pypi.org/simple\" }}\ndependencies = [{{ name = \"p{}\" }}]\n",
            i + 1
        );
    }
    std::fs::write(dir.path().join("uv.lock"), lock).unwrap();
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert!(g.truncated);
}

#[test]
fn the_interpreters_installed_packages_read_as_the_resolved_graph() {
    let root = fixture("uv");
    let cmd = provider()
        .resolve_dependencies(&project(&root), Path::new("/tmp"))
        .unwrap();
    assert_eq!(cmd.invocation.args[0], "-I");
    let t = texts(&root);
    let output = r#"{"python": "3.13.1", "installed": [
        {"name": "attrs", "version": "26.1.0", "requires": ["cloudpickle; extra == 'tests'"]},
        {"name": "python_dateutil", "version": "2.9.0.post0", "requires": ["six>=1.5"]},
        {"name": "six", "version": "1.17.0", "requires": []},
        {"name": "iniconfig", "version": "2.3.1", "requires": []},
        {"name": "pip", "version": "24.0", "requires": []}
    ]}"#;
    let g = provider()
        .read_resolved(
            &project(&root),
            &ResolvedOutput {
                text: output,
                files: &sources(&t),
                folder: Path::new("/tmp"),
            },
        )
        .unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Resolved);
    assert_eq!(
        edges(&g),
        [
            "python-dateutil@2.9.0.post0 -> six@1.17.0 Normal",
            "shop@1.0.0 -> attrs@26.1.0 Normal",
            "shop@1.0.0 -> iniconfig@2.3.1 Dev",
            "shop@1.0.0 -> python-dateutil@2.9.0.post0 Normal",
            "shop@1.0.0 -> six@1.17.0 Optional",
        ]
    );
    // Only what the project reaches: pip is not part of its graph.
    assert!(g.packages.iter().all(|p| p.name != "pip"));
}
