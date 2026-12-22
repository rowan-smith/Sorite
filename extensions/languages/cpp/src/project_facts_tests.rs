use super::*;
use crate::model::{CmakeKind, CmakeTarget};

fn descriptor(root: &Path, model: ProjectFacts) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.cpp/project#.".into(),
        provider: ide_language_api::prelude::ProviderId::parse("sorite.cpp/project").unwrap(),
        root: root.to_path_buf(),
        language: ide_language_api::prelude::LanguageId::new("cpp"),
        model,
        toolchain: None,
        targets: Vec::new(),
    }
}

fn listfiles() -> CmakeProject {
    let target = |name: &str, kind, dir: &str, conditional| CmakeTarget {
        name: name.into(),
        kind,
        dir: dir.into(),
        sources: Vec::new(),
        frameworks: Vec::new(),
        conditional,
    };
    CmakeProject {
        name: Some("calc".into()),
        languages: vec!["CXX".into()],
        targets: vec![
            target("core", CmakeKind::Library, "lib", false),
            target("calc_tests", CmakeKind::Executable, "tests", true),
        ],
        tests: vec!["calc_tests".into()],
        testing: true,
        dirs: vec![String::new(), "lib".into(), "tests".into()],
        unresolved: Vec::new(),
    }
}

#[test]
fn cmake_static_facts_have_presets_targets_and_tests() {
    let root = Path::new("/w/calc");
    let presets = Presets {
        configure: vec![("debug".into(), None, None), ("release".into(), None, None)],
        ..Presets::default()
    };
    let facts = cmake_facts(root, &listfiles(), Some(&presets));
    let group = facts.group.as_ref().unwrap();
    assert_eq!(group.kind, GroupKind::CMakeProject);
    assert_eq!(group.name, "calc");
    assert_eq!(facts.configurations, ["debug", "release"]);
    assert!(facts.source_sets.iter().any(|s| {
        s.kind == SourceSetKind::Test
            && s.path == root.join("tests")
            && s.target.as_deref() == Some("calc_tests")
    }));
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == root.join("lib") && s.kind == SourceSetKind::Main)
    );
    assert!(facts.exclusions.contains(&root.join("build")));
    assert_eq!(facts.origin, FactOrigin::Partial);
    assert!(facts.unresolved.iter().any(|u| u.contains("calc_tests")));
}

#[test]
fn the_first_step_asks_for_the_file_api_in_a_private_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("calc");
    let presets = Presets {
        configure: vec![("debug".into(), None, None)],
        ..Presets::default()
    };
    // Without the presets file, the built-in configuration names are
    // build folders, never passed as `--preset`.
    let without = descriptor(&root, cmake_facts(&root, &listfiles(), None));
    let step = next_step(&without, &[]).unwrap().unwrap();
    assert!(!step.invocation.args.iter().any(|a| a == "--preset"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("CMakePresets.json"),
        r#"{"version": 6, "configurePresets": [{"name": "debug"}]}"#,
    )
    .unwrap();
    let project = descriptor(&root, cmake_facts(&root, &listfiles(), Some(&presets)));
    let step = next_step(&project, &[]).unwrap().unwrap();
    let build = private_build(&project);
    assert!(!build.starts_with(&root));
    assert_eq!(
        step.invocation.args[..2],
        ["--preset".to_owned(), "debug".to_owned()]
    );
    assert!(
        step.invocation
            .args
            .contains(&build.to_string_lossy().into_owned())
    );
    let query = build.join(".cmake/api/v1/query");
    assert!(query.join("codemodel-v2").is_file());
    assert!(query.join("cmakeFiles-v1").is_file());
    let done = EvaluationOutput {
        label: step.label,
        success: true,
        status: "exit status: 0".into(),
        stdout: String::new(),
        stderr_tail: Vec::new(),
    };
    assert!(next_step(&project, &[done]).unwrap().is_none());
    std::fs::remove_dir_all(build).unwrap();
}

fn write_json(dir: &Path, name: &str, value: serde_json::Value) {
    std::fs::write(dir.join(name), value.to_string()).unwrap();
}

#[test]
fn a_file_api_reply_gives_targets_defines_dependencies_and_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("calc");
    let build = dir.path().join("private");
    let reply = build.join(".cmake/api/v1/reply");
    std::fs::create_dir_all(&reply).unwrap();
    write_json(
        &reply,
        "index-1.json",
        serde_json::json!({
            "cmake": { "version": { "string": "3.28.3" } },
            "objects": [
                { "kind": "codemodel", "jsonFile": "codemodel-v2-a.json" },
                { "kind": "cmakeFiles", "jsonFile": "cmakeFiles-v1-b.json" }
            ]
        }),
    );
    write_json(
        &reply,
        "codemodel-v2-a.json",
        serde_json::json!({
            "paths": { "source": root, "build": build },
            "configurations": [{ "name": "Debug", "targets": [
                { "id": "core::@1", "jsonFile": "target-core.json" },
                { "id": "calc_tests::@2", "jsonFile": "target-tests.json" },
                { "id": "evil", "jsonFile": "../escape.json" }
            ]}]
        }),
    );
    write_json(
        &reply,
        "target-core.json",
        serde_json::json!({
            "name": "core", "type": "STATIC_LIBRARY", "paths": { "source": "lib" },
            "sources": [
                { "path": "lib/core.cpp" },
                { "path": "lib/detail/x.cpp" },
                { "path": build.join("gen/version.cpp"), "isGenerated": true }
            ],
            "compileGroups": [{ "language": "CXX", "languageStandard": { "standard": "20" },
                "defines": [{ "define": "CORE=1" }], "includes": [{ "path": root.join("lib/include") }, { "path": "/usr/include/gtest" }] }]
        }),
    );
    write_json(
        &reply,
        "target-tests.json",
        serde_json::json!({
            "name": "calc_tests", "type": "EXECUTABLE", "paths": { "source": "tests" },
            "sources": [{ "path": "tests/t.cpp" }],
            "dependencies": [{ "id": "core::@1" }]
        }),
    );
    write_json(
        &reply,
        "cmakeFiles-v1-b.json",
        serde_json::json!({
            "inputs": [
                { "path": "CMakeLists.txt" },
                { "path": "lib/CMakeLists.txt" },
                { "path": "cmake/Options.cmake" },
                { "path": "/usr/share/cmake/Modules/CTest.cmake", "isCMake": true, "isExternal": true },
                { "path": build.join("gen.cmake"), "isGenerated": true }
            ]
        }),
    );
    let project = descriptor(&root, cmake_facts(&root, &listfiles(), None));
    let error = read_cmake_reply(&project, &build);
    let error = error.err();
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("unexpected File API file name")),
        "{error:?}"
    );
    // Without the escaping entry the reply reads.
    write_json(
        &reply,
        "codemodel-v2-a.json",
        serde_json::json!({
            "paths": { "source": root, "build": build },
            "configurations": [{ "name": "Debug", "targets": [
                { "id": "core::@1", "jsonFile": "target-core.json" },
                { "id": "calc_tests::@2", "jsonFile": "target-tests.json" }
            ]}]
        }),
    );
    let model = read_cmake_reply(&project, &build).unwrap();
    let facts = model.facts;
    let FactOrigin::Evaluated(e) = &facts.origin else {
        panic!("{:?}", facts.origin)
    };
    assert_eq!(e.version.as_deref(), Some("3.28.3"));
    assert!(facts.unresolved.is_empty(), "{:?}", facts.unresolved);
    // The choosable configurations stay the built-in ones (each has its
    // own build folder); the reply describes the build folder it read.
    assert_eq!(facts.configurations, ["Debug", "Release", "ASan"]);
    let core = facts
        .variants
        .iter()
        .find(|v| v.target.as_deref() == Some("core"))
        .unwrap();
    assert_eq!(core.defines, ["CORE=1", "std=CXX20"]);
    let tests = facts
        .variants
        .iter()
        .find(|v| v.target.as_deref() == Some("calc_tests"))
        .unwrap();
    assert_eq!(tests.references, [root.join("lib")]);
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.kind == SourceSetKind::Test && s.path == root.join("tests"))
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == root.join("lib/detail"))
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.kind == SourceSetKind::Generated && s.path == build.join("gen"))
    );
    assert!(facts.metadata.contains(&(
        "cmake.includes.core".into(),
        "2 (1 outside the project)".into()
    )));
    assert_eq!(
        model.inputs,
        [
            root.join("CMakeLists.txt"),
            root.join("lib/CMakeLists.txt"),
            root.join("cmake/Options.cmake")
        ]
    );
}

#[test]
fn meson_introspection_gives_targets_and_build_files() {
    let root = Path::new("/w/m");
    let files = MesonProject {
        name: Some("m".into()),
        ..MesonProject::default()
    };
    let project = descriptor(root, meson_facts(root, &files));
    assert!(consent(&project).unwrap().contains("meson setup"));
    let step = next_step(&project, &[]).unwrap().unwrap();
    assert_eq!(step.invocation.args[0], "setup");
    let setup = EvaluationOutput {
        label: step.label,
        success: true,
        status: "exit status: 0".into(),
        stdout: String::new(),
        stderr_tail: Vec::new(),
    };
    let step = next_step(&project, std::slice::from_ref(&setup))
        .unwrap()
        .unwrap();
    assert_eq!(step.invocation.args[0], "introspect");
    let stdout = serde_json::json!({
        "projectinfo": { "version": "1.0" },
        "targets": [{ "name": "app", "type": "executable", "defined_in": "/w/m/src/meson.build",
            "target_sources": [{ "language": "c", "parameters": ["-I../src", "-DAPP=1", "-std=c11"], "sources": [] }] }],
        "buildsystem_files": ["/w/m/meson.build", "/w/m/src/meson.build", "/usr/share/x"]
    })
    .to_string();
    let model = read_meson_introspection(&project, &stdout).unwrap();
    let app = model
        .facts
        .variants
        .iter()
        .find(|v| v.target.as_deref() == Some("app"))
        .unwrap();
    assert_eq!(app.defines, ["APP=1", "std=c11"]);
    assert!(
        model
            .facts
            .source_sets
            .iter()
            .any(|s| s.path == root.join("src"))
    );
    assert_eq!(
        model.inputs,
        [root.join("meson.build"), root.join("src/meson.build")]
    );
    let failed = EvaluationOutput {
        label: "meson setup".into(),
        success: false,
        status: "exit status: 1".into(),
        stdout: String::new(),
        stderr_tail: vec!["ERROR: no compiler".into()],
    };
    let err = read_evaluation(&project, &[failed]).unwrap_err();
    assert!(err.contains("no compiler"), "{err}");
}

#[test]
fn makefile_projects_offer_no_evaluation() {
    let project = descriptor(Path::new("/w/mk"), other_facts(Path::new("/w/mk")));
    assert!(consent(&project).is_none());
    assert!(next_step(&project, &[]).unwrap().is_none());
}
