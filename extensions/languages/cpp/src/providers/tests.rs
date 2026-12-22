use super::*;
use ide_language_api::prelude::{ResolvedTools, SnapshotLimits};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    CppProjects::new()
        .discover_projects(&snapshot, &CancelToken::new())
        .unwrap()
}

fn target<'a>(p: &'a ProjectDescriptor, name: &str) -> &'a ProjectTarget {
    p.targets
        .iter()
        .skip(1)
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("{name} missing: {:?}", p.targets))
}

#[test]
fn cmake_projects_are_read_statically_until_configured() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "CMakeLists.txt",
        "project(calc LANGUAGES C CXX)\nenable_testing()\nadd_subdirectory(src)\nadd_subdirectory(tests)\n",
    );
    write(
        root,
        "src/CMakeLists.txt",
        "add_library(ops ops.c)\nadd_executable(calc main.cpp)\n",
    );
    write(root, "src/main.cpp", "int main() {}\n");
    write(
        root,
        "src/ops.c",
        "int add(int a, int b) { return a + b; }\n",
    );
    write(
        root,
        "tests/CMakeLists.txt",
        "add_executable(ops_test t.cpp)\ntarget_link_libraries(ops_test GTest::gtest_main ops)\ngtest_discover_tests(ops_test)\n",
    );
    // A configured build folder and fetched sources are not projects.
    write(root, "build/CMakeCache.txt", "");
    write(
        root,
        "build/_deps/googletest-src/CMakeLists.txt",
        "project(googletest)\n",
    );
    let projects = discover(root);
    assert_eq!(projects.len(), 1, "{projects:?}");
    let p = &projects[0];
    assert_eq!(p.id, "sorite.cpp/project#.");
    assert_eq!(p.language.as_str(), "cpp");
    assert_eq!(System::of(p), Some(System::Cmake));
    let package = &p.targets[0];
    assert_eq!(package.name, "calc");
    assert!(
        package
            .unresolved
            .iter()
            .any(|u| u.contains("configure to see exactly"))
    );
    assert!(
        package
            .unresolved
            .iter()
            .any(|u| u.contains("no compile_commands.json"))
    );
    assert_eq!(target(p, "calc").kind, TargetKind::Binary);
    assert_eq!(target(p, "ops").kind, TargetKind::Library);
    assert_eq!(target(p, "ops").package.as_deref(), Some("src"));
    let test = target(p, "ops_test");
    assert_eq!(test.kind, TargetKind::Test);
    assert_eq!(test.frameworks, ["GoogleTest"]);
}

#[test]
fn a_codemodel_replaces_the_static_reading() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "CMakeLists.txt",
        "project(demo C)\nadd_executable(app main.c)\nif(X)\nadd_executable(extra x.c)\nendif()\n",
    );
    write(root, "main.c", "int main(void) { return 0; }\n");
    write(root, "build/CMakeCache.txt", "");
    let build = root.join("build");
    write(
        root,
        "build/.cmake/api/v1/reply/index-1.json",
        r#"{"objects":[{"kind":"codemodel","jsonFile":"cm.json"}]}"#,
    );
    write(
        root,
        "build/.cmake/api/v1/reply/cm.json",
        &format!(
            r#"{{"paths":{{"build":{:?}}},"configurations":[{{"name":"Debug","targets":[{{"name":"app","jsonFile":"t.json"}}]}}]}}"#,
            build.to_string_lossy()
        ),
    );
    write(
        root,
        "build/.cmake/api/v1/reply/t.json",
        r#"{"name":"app","type":"EXECUTABLE","artifacts":[{"path":"app"}],"compileGroups":[{"language":"C"}]}"#,
    );
    write(
        root,
        "build/compile_commands.json",
        &format!(
            r#"[{{"directory":{:?},"command":"/usr/bin/cc -std=c11 -c ../main.c","file":"../main.c"}}]"#,
            build.to_string_lossy()
        ),
    );
    let projects = discover(root);
    let p = &projects[0];
    assert_eq!(p.language.as_str(), "c");
    assert!(
        p.targets[0]
            .frameworks
            .iter()
            .any(|f| f == "configured (build)")
    );
    assert!(
        p.targets[0]
            .frameworks
            .iter()
            .any(|f| f.starts_with("compile_commands.json (1 files, c11, cc")),
        "{:?}",
        p.targets[0].frameworks
    );
    assert_eq!(target(p, "app").kind, TargetKind::Binary);
    assert!(p.targets.iter().all(|t| t.name != "extra"));
}

#[test]
fn conditional_targets_say_so() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "CMakeLists.txt",
        "project(x C)\nif(WIN32)\nadd_executable(win w.c)\nendif()\n",
    );
    let p = &discover(dir.path())[0];
    assert!(target(p, "win").unresolved[0].contains("if()"));
}

#[test]
fn meson_make_database_and_loose_projects() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "mes/meson.build",
        "project('m', 'c')\nexecutable('m', 'm.c')\ntest('t', exe)\n",
    );
    write(root, "mes/m.c", "int main(void) { return 0; }\n");
    write(
        root,
        "mk/Makefile",
        "all: app\napp: app.cpp\n\tc++ -o app app.cpp\n",
    );
    write(root, "mk/app.cpp", "int main() {}\n");
    // A Makefile without C or C++ sources belongs to another language.
    write(root, "py/Makefile", "test:\n\tpytest\n");
    write(root, "py/x.py", "");
    write(root, "db/compile_commands.json", "[]");
    write(root, "db/a.c", "");
    write(
        root,
        "loose/hello.c",
        "#include <stdio.h>\nint main(void) { return 0; }\n",
    );
    write(root, "loose/util.c", "int util(void) { return 1; }\n");
    let projects = discover(root);
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "sorite.cpp/project#db",
            "sorite.cpp/project#loose",
            "sorite.cpp/project#mes",
            "sorite.cpp/project#mk"
        ]
    );
    let systems: Vec<Option<System>> = projects.iter().map(System::of).collect();
    assert_eq!(
        systems,
        [
            Some(System::Database),
            Some(System::Standalone),
            Some(System::Meson),
            Some(System::Make)
        ]
    );
    let loose = &projects[1];
    let runnable: Vec<&str> = loose
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Binary)
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(runnable, ["hello.c"]);
    assert_eq!(projects[3].language.as_str(), "cpp");
    let meson = &projects[2];
    assert_eq!(target(meson, "m").kind, TargetKind::Binary);
    assert_eq!(target(meson, "meson tests").frameworks, ["t"]);
}

#[test]
fn compilers_are_chosen_from_resolved_tools_only() {
    let project = ProjectDescriptor {
        id: "p".into(),
        provider: id("sorite.cpp/project"),
        root: PathBuf::from("/w"),
        language: LanguageId::new("c"),
        targets: Vec::new(),
        model: Default::default(),
        toolchain: None,
    };
    let provider = CppToolchain::new();
    let none = provider
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project.clone()),
                tools: ResolvedTools::new(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert!(matches!(none, ToolchainStatus::Missing { .. }));
    let mut tools = ResolvedTools::new();
    tools.push("clang", PathBuf::from("/usr/bin/clang"), "18.1.3, system");
    tools.push("gcc", PathBuf::from("/usr/bin/gcc"), "13.3.0, system");
    let found = provider
        .discover_toolchain(
            &ToolchainRequest {
                project: Some(project.clone()),
                tools: tools.clone(),
            },
            &CancelToken::new(),
        )
        .unwrap();
    let ToolchainStatus::Found { path, .. } = found else {
        panic!("{found:?}");
    };
    // GCC first on Linux; Clang first on macOS and (with no MSVC) Windows.
    let expected = if cfg!(target_os = "linux") {
        "/usr/bin/gcc"
    } else {
        "/usr/bin/clang"
    };
    assert_eq!(path, PathBuf::from(expected));
    assert_eq!(provider.toolchain_candidates(&project, &tools).len(), 2);
}

#[test]
fn the_cxx_driver_sits_beside_the_c_compiler() {
    assert_eq!(
        cxx_for(Path::new("/usr/bin/gcc-13")),
        Path::new("/usr/bin/g++-13")
    );
    assert_eq!(
        cxx_for(Path::new("/usr/bin/clang")),
        Path::new("/usr/bin/clang++")
    );
    assert_eq!(
        cxx_for(Path::new("/usr/bin/clang++")),
        Path::new("/usr/bin/clang++")
    );
    assert_eq!(cxx_for(Path::new("/usr/bin/cc")), Path::new("/usr/bin/c++"));
    assert!(is_compiler_name("cl.exe"));
    assert!(!is_compiler_name("clangd"));
    assert!(!is_compiler_name("python3"));
}

#[test]
fn main_functions_are_recognised() {
    assert!(has_main("int main(void) {"));
    assert!(has_main("\nint main(int argc, char **argv)"));
    assert!(!has_main("int domain(void);"));
}

#[test]
fn the_selected_configuration_points_clangd_at_its_compile_database() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(app CXX)\nadd_executable(app main.cpp)\n",
    );
    write(root, "main.cpp", "int main() {}\n");
    write(
        root,
        "CMakePresets.json",
        r#"{"version": 6, "configurePresets": [
            {"name": "base", "hidden": true, "binaryDir": "${sourceDir}/out/${presetName}"},
            {"name": "dev", "inherits": "base"},
            {"name": "odd", "binaryDir": "$env{OUT}/odd"}
        ]}"#,
    );
    let project = discover(root).remove(0);
    let clangd = Clangd::new();
    let pick = |c: &str| vec![("project.configuration".to_owned(), c.to_owned())];
    let mut server = crate::clangd();
    let before = server.clone();
    // No compile database yet: not honoured, the launch is untouched.
    assert!(
        clangd
            .apply_selection(&project, &pick("dev"), &mut server)
            .is_empty()
    );
    assert_eq!(server, before);
    write(root, "out/dev/compile_commands.json", "[]");
    assert_eq!(
        clangd.apply_selection(&project, &pick("dev"), &mut server),
        ["project.configuration"]
    );
    let flag = format!(
        "--compile-commands-dir={}",
        root.join("out").join("dev").display()
    );
    assert_eq!(
        server
            .args
            .iter()
            .filter(|a| a.starts_with("--compile-commands-dir"))
            .collect::<Vec<_>>(),
        [&flag]
    );
    // A macro that is not expanded is not guessed; a built-in
    // configuration's folder is used when it has a database.
    let mut other = crate::clangd();
    assert!(
        clangd
            .apply_selection(&project, &pick("odd"), &mut other)
            .is_empty()
    );
    write(root, "build-release/compile_commands.json", "[]");
    assert_eq!(
        clangd.apply_selection(&project, &pick("Release"), &mut other),
        ["project.configuration"]
    );
    assert!(other.args.contains(&format!(
        "--compile-commands-dir={}",
        root.join("build-release").display()
    )));
    // A variant is not something clangd follows.
    let variant = vec![("project.variant".to_owned(), "x".to_owned())];
    assert!(
        clangd
            .apply_selection(&project, &variant, &mut crate::clangd())
            .is_empty()
    );
}
