//! Phase 3 028: Conan and vcpkg dependency graphs from fixture projects
//! (a `conanfile.txt` with the `conan.lock` Conan wrote, a
//! `conanfile.py`, a `vcpkg.json`). Reading is pure; `ide-core`'s
//! `dependencies_real.rs` compares with what `conan graph info` and
//! `vcpkg depend-info` resolve.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_language_api::dependencies::{
    DependencyGraph, DependencySource, Facts, FileRole, KeySegment, Place, ResolvedOutput,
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
    ide_lang_cpp::providers()
        .into_iter()
        .find(|p| p.id().as_str() == "sorite.cpp/dependencies")
        .expect("the Conan and vcpkg dependencies provider")
}

fn project(root: &Path) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.cpp/project#.".into(),
        provider: ProviderId::parse("sorite.cpp/project").unwrap(),
        root: root.to_path_buf(),
        language: LanguageId::new("cpp"),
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

fn copy(name: &str, to: &Path) {
    for entry in std::fs::read_dir(fixture(name)).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

fn text_at(root: &Path, place: &Place, file: &str) -> String {
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    let Place::Bytes(r) = place else {
        panic!("a byte range")
    };
    text[r.clone()].to_owned()
}

#[test]
fn conan_lock_pins_what_conanfile_txt_declares() {
    let root = fixture("conan");
    let t = texts(&root);
    let names: Vec<&str> = t.iter().map(|(p, ..)| p.as_str()).collect();
    assert_eq!(names, ["conanfile.txt", "conan.lock"]);
    let g = read_at(&root).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Locked, "{:?}", g.notes);
    assert_eq!(
        edges(&g),
        [
            "conan -> cmake@3.30.1 Build",
            "conan -> fmt@10.2.1 Normal",
            "conan -> gtest@1.15.0 Dev",
            "conan -> spdlog@1.14.1 Normal",
        ]
    );
    assert!(g.missing.is_empty(), "{:?}", g.missing);
    let fmt = g.find("fmt@10.2.1").unwrap();
    let e = g.edges.iter().find(|e| e.to == fmt).unwrap();
    assert_eq!(e.requested.as_deref(), Some("10.2.1"));
    let at = e.location.as_ref().unwrap();
    assert_eq!(text_at(&root, &at.place, &at.file), "fmt/10.2.1");
    // The package is also placed on its lockfile entry.
    assert!(
        g.packages[fmt]
            .locations
            .iter()
            .any(|l| l.file == "conan.lock"
                && l.place
                    == Place::Key(vec![
                        KeySegment::Name("requires".into()),
                        KeySegment::Index(2)
                    ]))
    );
}

#[test]
fn without_a_lock_conanfile_txt_declares_and_a_stale_lock_misses() {
    let dir = tempfile::tempdir().unwrap();
    copy("conan", dir.path());
    let lock = dir.path().join("conan.lock");
    let pinned = std::fs::read_to_string(&lock).unwrap();
    std::fs::remove_file(&lock).unwrap();
    let g = read_at(dir.path()).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    let name = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(
        edges(&g),
        [
            format!("{name} -> conan:cmake Build"),
            format!("{name} -> conan:fmt Normal"),
            format!("{name} -> conan:gtest Dev"),
            format!("{name} -> conan:spdlog Normal"),
        ]
    );

    // A requirement added after the lock was written is missing from it.
    std::fs::write(&lock, &pinned).unwrap();
    let manifest = dir.path().join("conanfile.txt");
    // No line ending in the pattern: a Windows checkout has CRLF.
    let text = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("spdlog/1.14.1", "spdlog/1.14.1\nzlib/[>=1.3 <2]");
    assert!(text.contains("zlib/"), "the requirement was added");
    std::fs::write(&manifest, text).unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Locked);
    let missing: Vec<_> = g
        .missing
        .iter()
        .map(|m| (m.name.as_str(), m.requested.as_deref()))
        .collect();
    assert_eq!(missing, [("zlib", Some("[>=1.3 <2]"))]);

    // A broken lock: the manifest's graph, saying why.
    std::fs::write(&lock, "{").unwrap();
    let g = read_at(dir.path()).unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("conan.lock is not valid JSON")),
        "{:?}",
        g.notes
    );
}

#[test]
fn conanfile_py_is_read_as_text_not_run() {
    let root = fixture("conanpy");
    let g = read_at(&root).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    // The commented requirement is not one; the conditional one is listed;
    // the f-string one is computed, so only resolving sees it.
    assert_eq!(
        edges(&g),
        [
            "shop@1.0.0 -> conan:cmake Build",
            "shop@1.0.0 -> conan:fmt Normal",
            "shop@1.0.0 -> conan:gtest Dev",
            "shop@1.0.0 -> conan:spdlog Normal",
            "shop@1.0.0 -> conan:winflexbison Normal",
        ]
    );
    assert!(
        g.notes
            .iter()
            .any(|n| n.contains("computes some requirements")),
        "{:?}",
        g.notes
    );
    assert!(g.notes.iter().any(|n| n.contains("read as text, not run")));
    let spdlog = g.find("conan:spdlog").unwrap();
    let at = &g.packages[spdlog].locations[0];
    assert_eq!(text_at(&root, &at.place, &at.file), "\"spdlog/1.14.1\"");
}

#[test]
fn vcpkg_json_declares_with_host_tools_features_and_overrides() {
    let root = fixture("vcpkg");
    let g = read_at(&root).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Declared);
    assert_eq!(
        edges(&g),
        [
            "shop@1.0.0 -> vcpkg:fmt Normal",
            "shop@1.0.0 -> vcpkg:gtest Optional",
            "shop@1.0.0 -> vcpkg:spdlog Normal",
            "shop@1.0.0 -> vcpkg:vcpkg-cmake Build",
        ]
    );
    let gtest = g.find("vcpkg:gtest").unwrap();
    assert_eq!(
        g.packages[gtest].locations[0].place,
        Place::Key(vec![
            KeySegment::Name("features".into()),
            KeySegment::Name("tests".into()),
            KeySegment::Name("dependencies".into()),
            KeySegment::Index(0),
        ])
    );

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vcpkg.json"),
        r#"{"dependencies": [{"name": "fmt", "version>=": "10.0.0"}, {"name": "zlib", "version>=": "1.2"}],
            "overrides": [{"name": "zlib", "version": "1.3.1"}], "builtin-baseline": "abc123"}"#,
    )
    .unwrap();
    let g = read_at(dir.path()).unwrap();
    let requested: Vec<_> = g.edges.iter().map(|e| e.requested.as_deref()).collect();
    assert_eq!(requested, [Some(">=10.0.0"), Some("=1.3.1")]);
    assert!(g.notes.iter().any(|n| n.contains("baseline abc123")));

    std::fs::write(dir.path().join("vcpkg.json"), "[").unwrap();
    let err = read_at(dir.path()).unwrap_err().to_string();
    assert!(err.contains("vcpkg.json is not valid JSON"), "{err}");
}

#[test]
fn conan_and_vcpkg_resolve_with_their_own_tools() {
    let folder = Path::new("/host/folder");
    let cmd = provider()
        .resolve_dependencies(&project(&fixture("conan")), folder)
        .unwrap();
    assert_eq!(cmd.invocation.program, PathBuf::from("conan"));
    assert_eq!(cmd.invocation.args, ["graph", "info", ".", "--format=json"]);
    assert_eq!(cmd.output_file, None);
    let cmd = provider()
        .resolve_dependencies(&project(&fixture("vcpkg")), folder)
        .unwrap();
    assert_eq!(cmd.invocation.program, PathBuf::from("vcpkg"));
    assert_eq!(
        cmd.invocation.args,
        [
            "depend-info".to_owned(),
            "--format=json".to_owned(),
            format!("--x-install-root={}", folder.join("installed").display()),
        ]
    );
    let empty = tempfile::tempdir().unwrap();
    assert!(
        provider()
            .resolve_dependencies(&project(empty.path()), folder)
            .is_err()
    );
}

/// Small samples in the shape of each tool's JSON output; the real tools'
/// output is compared in `ide-core`'s `dependencies_real.rs`.
#[test]
fn resolved_output_keeps_direct_edges_and_kinds() {
    let root = fixture("conan");
    let t = texts(&root);
    let files = sources(&t);
    let conan = r#"{"graph": {"root": {"0": "None"}, "error": null, "nodes": {
        "0": {"ref": "conanfile", "name": null, "version": null, "recipe": "Consumer",
              "dependencies": {
                "1": {"ref": "fmt/10.2.1", "require": "fmt/10.2.1", "direct": true, "build": false, "test": false},
                "2": {"ref": "spdlog/1.14.1", "require": "spdlog/1.14.1", "direct": true, "build": false, "test": false},
                "3": {"ref": "cmake/3.30.1", "require": "cmake/3.30.1", "direct": true, "build": true, "test": false},
                "4": {"ref": "gtest/1.15.0", "require": "gtest/1.15.0", "direct": true, "build": false, "test": true}}},
        "1": {"ref": "fmt/10.2.1#r", "name": "fmt", "version": "10.2.1", "remote": "conancenter", "recipe": "Downloaded",
              "license": "MIT", "homepage": "https://github.com/fmtlib/fmt", "package_folder": null, "dependencies": {}},
        "2": {"ref": "spdlog/1.14.1#r", "name": "spdlog", "version": "1.14.1", "remote": "conancenter", "recipe": "Downloaded",
              "dependencies": {"1": {"ref": "fmt/10.2.1", "require": "fmt/[>=10 <11]", "direct": true, "build": false, "test": false}}},
        "3": {"ref": "cmake/3.30.1#r", "name": "cmake", "version": "3.30.1", "remote": "conancenter", "recipe": "Downloaded", "dependencies": {}},
        "4": {"ref": "gtest/1.15.0#r", "name": "gtest", "version": "1.15.0", "remote": "conancenter", "recipe": "Downloaded", "dependencies": {}}}}}"#;
    let out = ResolvedOutput {
        text: conan,
        files: &files,
        folder: Path::new("/host/folder"),
    };
    let g = provider().read_resolved(&project(&root), &out).unwrap();
    g.check().unwrap();
    assert_eq!(g.facts, Facts::Resolved);
    assert_eq!(
        edges(&g),
        [
            "conan -> cmake@3.30.1 Build",
            "conan -> fmt@10.2.1 Normal",
            "conan -> gtest@1.15.0 Dev",
            "conan -> spdlog@1.14.1 Normal",
            "spdlog@1.14.1 -> fmt@10.2.1 Normal",
        ]
    );
    let fmt = &g.packages[g.find("fmt@10.2.1").unwrap()].info;
    assert_eq!(
        (
            fmt.license.as_deref(),
            fmt.homepage.as_deref(),
            fmt.files.as_deref()
        ),
        (Some("MIT"), Some("https://github.com/fmtlib/fmt"), None)
    );
    let spdlog = g.find("spdlog@1.14.1").unwrap();
    let e = g.edges.iter().find(|e| e.from == spdlog).unwrap();
    assert_eq!(e.requested.as_deref(), Some("[>=10 <11]"));

    let root = fixture("vcpkg");
    let t = texts(&root);
    let files = sources(&t);
    let vcpkg = r#"{
        "fmt:x64-linux": {"name": "fmt", "version": "12.2.1", "port-version": 0, "license": "MIT",
            "dependencies": [{"name": "vcpkg-cmake", "triplet": "x64-linux", "host": true}]},
        "spdlog:x64-linux": {"name": "spdlog", "version": "1.17.0", "port-version": 1,
            "dependencies": [{"name": "fmt", "triplet": "x64-linux"}]},
        "vcpkg-cmake:x64-linux": {"name": "vcpkg-cmake", "version": "2026-11-09", "port-version": 0, "dependencies": []}}"#;
    let out = ResolvedOutput {
        text: vcpkg,
        files: &files,
        folder: Path::new("/host/folder"),
    };
    let g = provider().read_resolved(&project(&root), &out).unwrap();
    g.check().unwrap();
    assert_eq!(
        edges(&g),
        [
            "fmt@12.2.1 -> vcpkg-cmake@2026-11-09 Build",
            "shop@1.0.0 -> fmt@12.2.1 Normal",
            "shop@1.0.0 -> spdlog@1.17.0#1 Normal",
            "shop@1.0.0 -> vcpkg-cmake@2026-11-09 Build",
            "spdlog@1.17.0#1 -> fmt@12.2.1 Normal",
        ]
    );
    assert_eq!(
        g.packages[g.find("fmt@12.2.1").unwrap()]
            .info
            .license
            .as_deref(),
        Some("MIT")
    );
    // The optional feature's gtest was not asked for: not missing.
    assert!(g.missing.is_empty(), "{:?}", g.missing);
    assert_eq!(
        g.packages[g.find("fmt@12.2.1").unwrap()].origin,
        ide_language_api::dependencies::Origin::Registry(Some("vcpkg".into()))
    );
}
