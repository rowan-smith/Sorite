//! Phase 3 028: NuGet dependency graphs from a fixture solution (an app
//! referencing a library, central package versions, lockfiles made by
//! `dotnet restore`). Reading is pure; `ide-core`'s `dependencies_real.rs`
//! compares with what `dotnet list package` reports.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencyKind, DependencySource, Facts, FileRole, Place, ResolvedOutput,
};
use ide_language_api::prelude::{
    CancelToken, LanguageId, LanguageProvider, ProjectDescriptor, ProjectTarget, ProviderError,
    ProviderId, SnapshotLimits, WorkspaceSnapshot,
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dependencies/shop")
}

fn provider() -> Arc<dyn LanguageProvider> {
    ide_lang_dotnet::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.csharp/dependencies")
        .expect("the NuGet dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    let target = |p: &str| ProjectTarget {
        name: p.into(),
        package: Some(p.into()),
        ..Default::default()
    };
    ProjectDescriptor {
        id: "sorite.csharp/project#.".into(),
        provider: ProviderId::parse("sorite.csharp/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("csharp"),
        targets: vec![target("src/App/App.csproj"), target("src/Lib/Lib.csproj")],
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
                "{} -> {} {:?}{}",
                g.packages[e.from].id,
                g.packages[e.to].id,
                e.kind,
                if e.indirect { " indirect" } else { "" }
            )
        })
        .collect();
    out.sort();
    out
}

fn copy(to: &Path) {
    for rel in [
        "Directory.Build.props",
        "Directory.Packages.props",
        "Shop.slnx",
        "src/App/App.csproj",
        "src/App/packages.lock.json",
        "src/Lib/Lib.csproj",
        "src/Lib/packages.lock.json",
    ] {
        let path = to.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(fixture().join(rel), path).unwrap();
    }
}

#[test]
fn the_lockfiles_pin_the_solution_graph() {
    let t = texts(&fixture());
    let names: Vec<&str> = t.iter().map(|(p, ..)| p.as_str()).collect();
    assert_eq!(
        names,
        [
            "src/App/App.csproj",
            "src/Lib/Lib.csproj",
            "Directory.Packages.props",
            "src/App/packages.lock.json",
            "src/Lib/packages.lock.json"
        ]
    );
    let g = read_at(&fixture()).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked, "{:?}", g.notes);
    assert_eq!(
        edges(&g),
        [
            "App -> Lib Normal",
            "App -> Newtonsoft.Json@13.0.3 Normal",
            "Lib -> Microsoft.Extensions.Logging.Abstractions@8.0.0 Normal",
            "Microsoft.Extensions.Logging.Abstractions@8.0.0 -> Microsoft.Extensions.DependencyInjection.Abstractions@8.0.0 Normal",
        ]
    );
    assert!(g.missing.is_empty(), "{:?}", g.missing);
    // The requirement is placed on its PackageReference element.
    let app = g.find("App").unwrap();
    let json = g.find("Newtonsoft.Json@13.0.3").unwrap();
    let e = g
        .edges
        .iter()
        .find(|e| e.from == app && e.to == json)
        .unwrap();
    let text = std::fs::read_to_string(fixture().join("src/App/App.csproj")).unwrap();
    let Place::Bytes(r) = &e.location.as_ref().unwrap().place else {
        panic!("a byte range")
    };
    assert_eq!(
        &text[r.clone()],
        "<PackageReference Include=\"Newtonsoft.Json\" />"
    );
    assert_eq!(e.requested.as_deref(), Some("[13.0.3, )"));
}

#[test]
fn without_every_lockfile_the_project_files_declare_the_graph() {
    let dir = tempfile::tempdir().unwrap();
    copy(dir.path());
    std::fs::remove_file(dir.path().join("src/Lib/packages.lock.json")).unwrap();
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("Lib has no packages.lock.json")),
        "{:?}",
        g.notes
    );
    assert_eq!(
        edges(&g),
        [
            "App -> Lib Normal",
            "App -> newtonsoft.json Normal",
            "Lib -> microsoft.extensions.logging.abstractions Normal",
        ]
    );
    // Central versions fill the requirement.
    let lib = g.find("Lib").unwrap();
    let e = g.edges.iter().find(|e| e.from == lib).unwrap();
    assert_eq!(e.requested.as_deref(), Some("8.0.0"));
}

#[test]
fn a_reference_the_lockfile_lacks_is_missing_and_bad_files_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    copy(dir.path());
    let app = dir.path().join("src/App/App.csproj");
    let text = std::fs::read_to_string(&app).unwrap().replace(
        "<PackageReference Include=\"Newtonsoft.Json\" />",
        "<PackageReference Include=\"Newtonsoft.Json\" />\n    <PackageReference Include=\"Serilog\" Version=\"4.0.0\" PrivateAssets=\"all\" />",
    );
    std::fs::write(&app, text).unwrap();
    let g = read_at(dir.path()).unwrap();
    let missing: Vec<_> = g
        .missing
        .iter()
        .map(|m| (m.name.as_str(), m.kind))
        .collect();
    assert_eq!(missing, [("Serilog", DependencyKind::Build)]);

    std::fs::write(dir.path().join("src/Lib/packages.lock.json"), "{").unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes.iter().any(|n| n.contains("is not valid JSON")),
        "{:?}",
        g.notes
    );

    std::fs::write(&app, "<Project").unwrap();
    std::fs::write(dir.path().join("src/Lib/Lib.csproj"), "<Project").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("is not valid XML"), "{err}");
}

#[test]
fn dotnet_list_reads_as_the_resolved_graph() {
    let root = fixture();
    let cmd = provider()
        .resolve_dependencies(&project(&root), Path::new("/tmp"))
        .unwrap();
    assert_eq!(
        cmd.invocation.args,
        [
            "list",
            "Shop.slnx",
            "package",
            "--include-transitive",
            "--no-restore",
            "--format",
            "json"
        ]
    );
    let t = texts(&root);
    let output = r#"{"version": 1, "projects": [
      {"path": "/w/shop/src/App/App.csproj", "frameworks": [{"framework": "net10.0",
        "topLevelPackages": [{"id": "Newtonsoft.Json", "requestedVersion": "13.0.3", "resolvedVersion": "13.0.3"}],
        "transitivePackages": [{"id": "Microsoft.Extensions.DependencyInjection.Abstractions", "resolvedVersion": "8.0.0"},
                               {"id": "Microsoft.Extensions.Logging.Abstractions", "resolvedVersion": "8.0.0"}]}]},
      {"path": "/w/shop/src/Lib/Lib.csproj", "frameworks": [{"framework": "net10.0",
        "topLevelPackages": [{"id": "Microsoft.Extensions.Logging.Abstractions", "requestedVersion": "8.0.0", "resolvedVersion": "8.0.0"}],
        "transitivePackages": [{"id": "Microsoft.Extensions.DependencyInjection.Abstractions", "resolvedVersion": "8.0.0"}]}]}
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
            "App -> Lib Normal",
            "App -> Microsoft.Extensions.DependencyInjection.Abstractions@8.0.0 Normal indirect",
            "App -> Microsoft.Extensions.Logging.Abstractions@8.0.0 Normal indirect",
            "App -> Newtonsoft.Json@13.0.3 Normal",
            "Lib -> Microsoft.Extensions.DependencyInjection.Abstractions@8.0.0 Normal indirect",
            "Lib -> Microsoft.Extensions.Logging.Abstractions@8.0.0 Normal",
        ]
    );
}
