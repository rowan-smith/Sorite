use super::*;
use ide_language_api::LanguageId;
use ide_language_api::prelude::ProjectTarget;

fn parse(parser: &mut CppParser, text: &str) -> Vec<ParsedItem> {
    let mut out = Vec::new();
    for line in text.lines() {
        parser.line(OutputStream::Stderr, line, &mut out);
    }
    parser.finish(&mut out);
    out
}

fn diagnostics(items: &[ParsedItem]) -> Vec<(String, u32, Option<u32>, TaskSeverity, String)> {
    items
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Diagnostic(d) => Some((
                d.path.to_string_lossy().into_owned(),
                d.line,
                d.column,
                d.severity,
                d.message.clone(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn gcc_clang_and_msvc_problems_are_read() {
    let mut parser = CppParser::new(PathBuf::from("/w"));
    parser.cwd = PathBuf::from("/w/build");
    let items = parse(
        &mut parser,
        "In file included from ../src/main.cpp:1:\n../src/ops.h:3:12: error: expected ';' after expression\n/w/src/main.cpp:9:5: warning: unused variable 'x' [-Wunused-variable]\n/w/src/main.cpp:9:5: note: declared here\nmain.o: In function `main':\n/usr/bin/ld: main.c:(.text+0x5): undefined reference to `foo'\nC:\\w\\src\\main.cpp(12,7): error C2065: 'y': undeclared identifier [C:\\w\\build\\calc.vcxproj]\n  ops.c(4): warning C4100: 'b': unreferenced parameter\n",
    );
    let d = diagnostics(&items);
    assert_eq!(d.len(), 5, "{d:?}");
    assert_eq!(
        d[0].0,
        Path::new("/w/build").join("../src/ops.h").to_string_lossy()
    );
    assert_eq!((d[0].1, d[0].2, d[0].3), (3, Some(12), TaskSeverity::Error));
    assert_eq!(d[1].3, TaskSeverity::Warning);
    assert_eq!(d[2].3, TaskSeverity::Note);
    assert_eq!(d[3].0, "C:\\w\\src\\main.cpp");
    assert_eq!(d[3].4, "C2065 'y': undeclared identifier");
    assert_eq!((d[4].1, d[4].2), (4, None));
}

#[test]
fn make_directory_changes_move_relative_paths() {
    let mut parser = CppParser::new(PathBuf::from("/w"));
    let items = parse(
        &mut parser,
        "make[1]: Entering directory '/w/lib'\nops.c:2:1: error: unknown type name 'in'\n",
    );
    assert_eq!(
        diagnostics(&items)[0].0,
        Path::new("/w/lib").join("ops.c").to_string_lossy()
    );
}

#[test]
fn sanitizer_reports_point_at_the_first_frame_in_the_project() {
    let mut parser = CppParser::new(PathBuf::from("/w"));
    let items = parse(
        &mut parser,
        "=================================================================\n==4242==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x602000000014 at pc 0x1 bp 0x2 sp 0x3\nWRITE of size 4 at 0x602000000014 thread T0\n    #0 0x55 in memset /usr/src/libc/memset.c:10:3\n    #1 0x56 in fill /w/src/buf.c:7:12\n    #2 0x57 in main /w/src/main.c:4:5\nSUMMARY: AddressSanitizer: heap-buffer-overflow /w/src/buf.c:7:12 in fill\n/w/src/math.c:5:14: runtime error: signed integer overflow: 2147483647 + 1 cannot be represented in type 'int'\nWARNING: ThreadSanitizer: data race (pid=77)\n  Write of size 4 at 0x7b0400000000 by thread T1:\n    #0 worker /w/src/race.cpp:8:9 (app+0x1234)\nSUMMARY: ThreadSanitizer: data race /w/src/race.cpp:8:9 in worker\n",
    );
    let d = diagnostics(&items);
    assert_eq!(d.len(), 3, "{d:?}");
    assert_eq!(
        (d[0].0.as_str(), d[0].1, d[0].2),
        ("/w/src/buf.c", 7, Some(12))
    );
    assert_eq!(d[0].4, "AddressSanitizer: heap-buffer-overflow (in fill)");
    assert!(
        d[1].4
            .starts_with("UndefinedBehaviorSanitizer: signed integer overflow")
    );
    assert_eq!(
        (d[2].0.as_str(), d[2].4.as_str()),
        ("/w/src/race.cpp", "ThreadSanitizer: data race (in worker)")
    );
}

#[test]
fn googletest_output_becomes_results_for_direct_runs() {
    let mut parser = CppParser::new(PathBuf::from("/w"));
    parser.cwd = PathBuf::from("/w/build/tests");
    parser.tests_from_output = true;
    let items = parse(
        &mut parser,
        "[==========] Running 3 tests from 1 test suite.\n[ RUN      ] Ops.Adds\n[       OK ] Ops.Adds (0 ms)\n[ RUN      ] Ops.Subtracts\n/w/tests/ops_test.cpp:12: Failure\nExpected equality of these values:\n  sub(3, 1)\n    Which is: 1\n[  FAILED  ] Ops.Subtracts (0 ms)\n[ RUN      ] Ops.Later\n[  SKIPPED ] Ops.Later (0 ms)\n[  FAILED  ] Ops.Subtracts\n",
    );
    let tests: Vec<&TestResult> = items
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tests.len(), 3);
    assert_eq!(tests[0].outcome, TestOutcome::Passed);
    assert_eq!(tests[1].outcome, TestOutcome::Failed);
    assert_eq!(
        tests[1].location,
        Some((PathBuf::from("/w/tests/ops_test.cpp"), 12))
    );
    assert!(tests[1].message.as_deref().unwrap().contains("Which is: 1"));
    assert_eq!(tests[2].outcome, TestOutcome::Skipped);
    // Not a compiler diagnostic.
    assert!(diagnostics(&items).is_empty());
}

#[test]
fn ctest_junit_reports_are_read_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("r.xml");
    std::fs::write(
        &report,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="Linux" tests="3" failures="1">
  <testcase name="Ops.Adds" classname="Ops.Adds" time="0.01" status="run"><system-out>ok</system-out></testcase>
  <testcase name="Ops.Subtracts" classname="Ops.Subtracts" time="0.01" status="fail"><failure message="Failed"/><system-out>/w/tests/ops_test.cpp:12: Failure
Expected equality</system-out></testcase>
  <testcase name="Ops.Later" classname="Ops.Later" status="notrun"><skipped message="Disabled"/></testcase>
</testsuite>"#,
    )
    .unwrap();
    let mut parser = CppParser::new(PathBuf::from("/w"));
    parser.report = Some(Report {
        path: report.clone(),
        remove: true,
        since: None,
    });
    let items = parse(&mut parser, "");
    let outcomes: Vec<(String, TestOutcome)> = items
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some((t.name.clone(), t.outcome)),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("Ops.Adds".into(), TestOutcome::Passed),
            ("Ops.Subtracts".into(), TestOutcome::Failed),
            ("Ops.Later".into(), TestOutcome::Skipped)
        ]
    );
    let ParsedItem::Test(failed) = &items[1] else {
        panic!()
    };
    assert_eq!(
        failed.location,
        Some((PathBuf::from("/w/tests/ops_test.cpp"), 12))
    );
    assert!(!report.exists());
}

#[test]
fn a_stale_meson_log_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("testlog.junit.xml");
    std::fs::write(
        &log,
        "<testsuites><testsuite><testcase name=\"old\"/></testsuite></testsuites>",
    )
    .unwrap();
    let mut parser = CppParser::new(dir.path().to_path_buf());
    parser.report = Some(Report {
        path: log.clone(),
        remove: false,
        since: Some(SystemTime::now() + std::time::Duration::from_secs(60)),
    });
    assert!(parse(&mut parser, "").is_empty());
    assert!(log.exists());
}

fn project(root: &Path, targets: Vec<ProjectTarget>) -> ProjectDescriptor {
    ProjectDescriptor {
        id: "sorite.cpp/project#.".into(),
        provider: id("sorite.cpp/project"),
        root: root.to_path_buf(),
        language: LanguageId::new("cpp"),
        targets,
        model: Default::default(),
        toolchain: None,
    }
}

fn package(system: System) -> ProjectTarget {
    ProjectTarget {
        name: "p".into(),
        kind: TargetKind::Package,
        package: Some(".".into()),
        frameworks: vec![system.label().into()],
        ..ProjectTarget::default()
    }
}

fn find<'a>(tasks: &'a [TaskDescriptor], id: &str) -> &'a TaskDescriptor {
    tasks.iter().find(|t| t.id == id).unwrap_or_else(|| {
        panic!(
            "{id} missing: {:?}",
            tasks.iter().map(|t| &t.id).collect::<Vec<_>>()
        )
    })
}

#[test]
fn cmake_tasks_need_a_configure_and_ask_for_the_codemodel() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("CMakePresets.json"),
        r#"{"version":3,"configurePresets":[{"name":"dev"}],"buildPresets":[{"name":"dev","configurePreset":"dev"}]}"#,
    )
    .unwrap();
    let mut selected = project(
        root,
        vec![
            package(System::Cmake),
            ProjectTarget {
                name: "app".into(),
                kind: TargetKind::Binary,
                ..ProjectTarget::default()
            },
        ],
    );
    let provider = CppTasks::new();
    let tasks = provider.tasks(&selected).unwrap();
    for id in [
        "cmake:configure:Debug",
        "cmake:build:Release",
        "cmake:test:ASan",
        "cmake:target:Debug:app",
        "cmake:run:app",
        "cmake:preset:dev",
        "cmake:build-preset:dev",
    ] {
        find(&tasks, id);
    }
    // Building before configuring says what to do.
    let err = provider
        .resolve_task(&selected, find(&tasks, "cmake:build:Debug"))
        .unwrap_err();
    assert!(err.to_string().contains("configure Debug (build)"), "{err}");

    selected.toolchain = Some(PathBuf::from("/usr/bin/gcc-13"));
    let plan = provider
        .resolve_task(&selected, find(&tasks, "cmake:configure:ASan"))
        .unwrap();
    assert_eq!(plan.invocation.program, PathBuf::from("cmake"));
    let args = plan.invocation.args.join(" ");
    assert!(args.contains("-DCMAKE_BUILD_TYPE=Debug"), "{args}");
    assert!(args.contains("-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"));
    // CMake paths always use forward slashes (also on Windows).
    assert!(
        args.contains("-DCMAKE_CXX_COMPILER=/usr/bin/g++-13"),
        "{args}"
    );
    assert!(args.contains("-fsanitize=address,undefined"));
    // The question to CMake is asked when the task starts: resolving is
    // also done in folders nobody trusted.
    let query = model::file_api_query(&root.join("build-asan"));
    assert_eq!(plan.prepare, [Preparation::EmptyFile(query)]);
    assert!(!root.join("build-asan").exists());

    // Unknown targets and presets are refused.
    let mut bad = find(&tasks, "cmake:target:Debug:app").clone();
    bad.id = "cmake:target:Debug:other".into();
    assert!(provider.resolve_task(&selected, &bad).is_err());
    bad.id = "cmake:preset:nope".into();
    assert!(provider.resolve_task(&selected, &bad).is_err());
}

#[test]
fn make_and_standalone_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Makefile"), "all: app\ncheck: app\n\t./app\n").unwrap();
    let make = project(root, vec![package(System::Make)]);
    let provider = CppTasks::new();
    let tasks = provider.tasks(&make).unwrap();
    assert_eq!(find(&tasks, "make:check").action, TaskAction::Test);
    let plan = provider
        .resolve_task(&make, find(&tasks, "make:all"))
        .unwrap();
    assert_eq!(plan.invocation.args, ["all"]);
    // On Windows, MSVC's environment may be there.
    let env = &plan.invocation.env;
    assert!(!env.contains_key("CC") && !env.contains_key("CXX"));
    let chosen = ProjectDescriptor {
        toolchain: Some(PathBuf::from("/opt/x/clang")),
        ..make.clone()
    };
    let plan = provider
        .resolve_task(&chosen, find(&tasks, "make:all"))
        .unwrap();
    assert_eq!(plan.invocation.env["CC"], "/opt/x/clang");

    std::fs::write(root.join("hello.c"), "int main(void) { return 0; }\n").unwrap();
    let loose = project(
        root,
        vec![
            package(System::Standalone),
            ProjectTarget {
                name: "hello.c".into(),
                kind: TargetKind::Binary,
                package: Some(".".into()),
                ..ProjectTarget::default()
            },
        ],
    );
    let tasks = provider.tasks(&loose).unwrap();
    let err = provider
        .resolve_task(&loose, find(&tasks, "cc:run:hello.c"))
        .unwrap_err();
    assert!(err.to_string().contains("has not been compiled"));
    let plan = provider
        .resolve_task(&loose, find(&tasks, "cc:asan:hello.c"))
        .unwrap();
    let output = standalone_output(root, "hello.c", true);
    assert!(
        !output.starts_with(root),
        "outputs stay outside the workspace"
    );
    if !cfg!(windows) {
        assert_eq!(plan.invocation.program, PathBuf::from("cc"));
        assert!(plan.invocation.args.iter().any(|a| a == SANITIZE));
        assert!(
            plan.invocation
                .args
                .contains(&output.to_string_lossy().into_owned())
        );
    }
}

#[test]
fn a_compile_database_project_has_no_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), vec![package(System::Database)]);
    assert!(CppTasks::new().tasks(&p).unwrap().is_empty());
}

/// Meson 1.12 names a JUnit case `<project>:<test>` (seen on Windows and
/// macOS, MV-3); older Meson writes the bare test name. Both read the same.
#[test]
fn meson_junit_names_lose_the_project_prefix() {
    let new = r#"<testsuites><testsuite name="mcalc"><testcase name="mcalc:runs" classname="mcalc" time="0.01" /><testcase name="mcalc:fails" classname="mcalc"><failure /></testcase></testsuite></testsuites>"#;
    let old = r#"<testsuites><testsuite name="mcalc"><testcase name="runs" classname="mcalc" /><testcase name="fails" classname="mcalc"><failure /></testcase></testsuite></testsuites>"#;
    for text in [new, old] {
        let names: Vec<String> = super::parse_junit(text, std::path::Path::new("/w"))
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["runs", "fails"]);
    }
    // CTest: the class is the test's own name; nothing is stripped.
    let ctest = r#"<testsuite><testcase name="ops:adds" classname="ops:adds" /></testsuite>"#;
    assert_eq!(
        super::parse_junit(ctest, std::path::Path::new("/w")).unwrap()[0].name,
        "ops:adds"
    );
}

/// The SDK of the selected developer folder: `DEVELOPER_DIR` first, then
/// the `xcode-select` link; Xcode's and the Command Line Tools' layouts.
#[cfg(unix)]
#[test]
fn macos_sdk_follows_the_selected_developer_folder() {
    let dir = tempfile::tempdir().unwrap();
    let xcode = dir.path().join("Xcode.app/Contents/Developer");
    let xcode_sdk = xcode.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk");
    let clt = dir.path().join("CommandLineTools");
    let clt_sdk = clt.join("SDKs/MacOSX.sdk");
    std::fs::create_dir_all(&xcode_sdk).unwrap();
    std::fs::create_dir_all(&clt_sdk).unwrap();
    let link = dir.path().join("xcode_select_link");
    std::os::unix::fs::symlink(&clt, &link).unwrap();
    assert_eq!(super::macos_sdk(None, &link), Some(clt_sdk.clone()));
    assert_eq!(
        super::macos_sdk(Some(xcode.clone()), &link),
        Some(xcode_sdk)
    );
    // A developer folder without an SDK falls through to the link's.
    assert_eq!(
        super::macos_sdk(Some(dir.path().join("none")), &link),
        Some(clt_sdk)
    );
}

/// macOS sanitizer frames name only the file (`in fill overflow.c:5`):
/// it is the compiled file in the compiler's folder, when it exists there.
#[test]
fn sanitizer_frames_with_a_bare_file_name_resolve_in_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("loose")).unwrap();
    std::fs::write(root.join("loose/overflow.c"), "").unwrap();
    let mut parser = CppParser::new(root.clone());
    parser.cwd = root.join("loose");
    let items = parse(
        &mut parser,
        "==9834==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x602000000100 at pc 0x1 bp 0x2 sp 0x3\nWRITE of size 4 at 0x602000000100 thread T0\n    #0 0x000104728828 in fill overflow.c:5\n    #1 0x000104728948 in main overflow.c:12\n    #2 0x0001861eab4c  (<unknown module>)\nSUMMARY: AddressSanitizer: heap-buffer-overflow overflow.c:5 in fill\n",
    );
    let d = diagnostics(&items);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(
        (Path::new(&d[0].0), d[0].1),
        (root.join("loose/overflow.c").as_path(), 5)
    );
    assert_eq!(d[0].4, "AddressSanitizer: heap-buffer-overflow (in fill)");
}

#[test]
fn msvc_googletest_failures_name_their_line() {
    // MSVC builds of GoogleTest print `file(line): error: …` instead of
    // `file:line: Failure`.
    let text = "Running main()\n[ RUN      ] Cart.Wrong\nC:\\w\\tests\\cart_test.cpp(12): error: Expected equality of these values:\n  2 + 2\n[  FAILED  ] Cart.Wrong (0 ms)";
    assert_eq!(
        failure_line(text),
        Some("C:\\w\\tests\\cart_test.cpp(12): error: Expected equality of these values:")
    );
    #[cfg(windows)]
    assert_eq!(
        location_in(text, Path::new("C:\\w")),
        Some((PathBuf::from("C:\\w\\tests\\cart_test.cpp"), 12))
    );
    assert_eq!(
        location_in("tests/cart_test.cpp(12): error: Expected", Path::new("/w")),
        Some((PathBuf::from("/w/tests/cart_test.cpp"), 12))
    );
    // The Unix form is unchanged.
    let unix = "/w/tests/ops_test.cpp:12: Failure\nExpected equality";
    assert_eq!(
        failure_line(unix),
        Some("/w/tests/ops_test.cpp:12: Failure")
    );
    assert_eq!(
        location_in(unix, Path::new("/w")),
        Some((PathBuf::from("/w/tests/ops_test.cpp"), 12))
    );
}

#[test]
fn cmake_values_use_forward_slashes() {
    // CMake reads CMAKE_RC_COMPILER as code: `\P` would be an invalid escape.
    assert_eq!(
        super::cmake_path(Path::new(
            r"C:\Program Files (x86)\Windows Kits\10\bin\x64\rc.exe"
        )),
        "C:/Program Files (x86)/Windows Kits/10/bin/x64/rc.exe"
    );
    assert_eq!(super::cmake_path(Path::new("/usr/bin/cc")), "/usr/bin/cc");
}

/// Another compiler than the build folder was set up with (P4-037): CMake
/// would lose this command's settings, and Meson would keep the old one.
#[test]
fn another_compiler_starts_a_build_folder_over_with_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("CMakeLists.txt", "project(x)\n");
    let provider = CppTasks::new();
    let mut cmake = project(root, vec![package(System::Cmake)]);
    let mut configure = |toolchain: &str, config: &str| {
        cmake.toolchain = Some(PathBuf::from(toolchain));
        let tasks = provider.tasks(&cmake).unwrap();
        let task = find(&tasks, &format!("cmake:configure:{config}"));
        provider.resolve_task(&cmake, task).unwrap().invocation
    };
    let cache = "CMAKE_CXX_COMPILER:STRING=/usr/bin/g++\nCMAKE_C_COMPILER:STRING=/usr/bin/gcc\n";
    write("build-release/CMakeCache.txt", cache);
    write("build-asan/CMakeCache.txt", cache);
    // A machine's own additions may be there (the macOS SDK, MSVC's
    // environment); settings for a folder that starts over may not.
    let settings = |env: std::collections::BTreeMap<String, String>| -> Vec<String> {
        env.into_keys()
            .filter(|k| k.starts_with("CMAKE_") || k.ends_with("FLAGS"))
            .collect()
    };
    let none: [String; 0] = [];
    assert_eq!(
        settings(configure("/usr/bin/gcc", "Release").env),
        none,
        "same"
    );
    let env = configure("/usr/bin/clang", "Release").env;
    assert_eq!(env["CMAKE_BUILD_TYPE"], "Release");
    assert_eq!(env["CMAKE_EXPORT_COMPILE_COMMANDS"], "ON");
    let env = configure("/usr/bin/clang", "ASan").env;
    assert!(env["CXXFLAGS"].contains(SANITIZE) && env["LDFLAGS"].contains(SANITIZE));
    assert_eq!(
        settings(configure("/usr/bin/clang", "Debug").env),
        none,
        "fresh"
    );

    let mut meson = project(root, vec![package(System::Meson)]);
    let mut setup = |toolchain: &str| {
        meson.toolchain = Some(PathBuf::from(toolchain));
        let tasks = provider.tasks(&meson).unwrap();
        let plan = provider.resolve_task(&meson, find(&tasks, "meson:setup"));
        plan.unwrap().invocation
    };
    assert_eq!(setup("/opt/x/gcc").args, ["setup", "build"]);
    write(
        "build/meson-info/intro-compilers.json",
        r#"{"host":{"cpp":{"id":"gcc","exelist":["ccache","/opt/x/g++"]}},"build":{}}"#,
    );
    assert_eq!(
        setup("/opt/x/gcc").args,
        ["setup", "--reconfigure", "build"]
    );
    let other = setup("/opt/x/clang");
    assert_eq!(other.args, ["setup", "--wipe", "build"]);
    // Compared as paths: Windows joins the name with a backslash.
    assert_eq!(Path::new(&other.env["CXX"]), Path::new("/opt/x/clang++"));
}
