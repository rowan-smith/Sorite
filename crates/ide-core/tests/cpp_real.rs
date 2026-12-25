//! The C and C++ vertical slice against real tools: a mixed C and C++
//! CMake project configured (compile database and File API codemodel),
//! built, tested with GoogleTest through CTest and run; a compiler error;
//! AddressSanitizer and UndefinedBehaviorSanitizer reports at the source
//! line; a Meson project set up, compiled, tested and run; explicit Make
//! targets; untrusted folders and a missing compiler; and clangd
//! diagnostics, cross-file completion and navigation from the compile
//! database.
//!
//! The tests need GCC or Clang, CMake 3.21+, Ninja or Make, Meson, the
//! GoogleTest development package (CMake's `GTest` package) and, for the
//! language-server test, clangd. They are opt-in:
//! `cargo test -p ide-core --test cpp_real -- --ignored --test-threads=1`.
//! CI runs them in the real-toolchains job (Linux).

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::provider::{OutputStream, TargetKind, TaskSeverity, TestOutcome};
use ide_core::tasks::{RunId, RunState, TaskId};
use ide_core::text::{Selection, TextPosition};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

const OPS_H: &str = "#ifndef OPS_H
#define OPS_H
#ifdef __cplusplus
extern \"C\" {
#endif
/* Adds two integers. */
int ops_add(int a, int b);
int ops_sub(int a, int b);
#ifdef __cplusplus
}
#endif
#endif
";

const OPS_C: &str = "#include \"ops.h\"

int ops_add(int a, int b) { return a + b; }
int ops_sub(int a, int b) { return a - b; }
";

const MAIN_CPP: &str = "#include <iostream>
#include \"ops.h\"

int main() {
    int value = ops_add(2, 3);
    std::cout << \"calc \" << value << std::endl;
    return 0;
}
";

const TEST_CPP: &str = "#include <gtest/gtest.h>
#include \"ops.h\"

TEST(Ops, Adds) { EXPECT_EQ(ops_add(2, 2), 4); }

TEST(Ops, BrokenOnPurpose) {
    EXPECT_EQ(ops_sub(3, 1), 1);
}
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        fs::create_dir_all(&root).unwrap();
        Fixture {
            root: ide_core::workspace::canonicalize(&root).unwrap(),
            config: dir.path().join("config"),
            _dir: dir,
        }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn calc() -> Fixture {
    let f = Fixture::new("calc");
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(calc LANGUAGES C CXX)\nenable_testing()\nadd_subdirectory(src)\nadd_subdirectory(tests)\n",
    );
    f.write(
        "src/CMakeLists.txt",
        "add_library(ops STATIC ops.c)\ntarget_include_directories(ops PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})\nadd_executable(calc main.cpp)\ntarget_link_libraries(calc PRIVATE ops)\n",
    );
    f.write("src/ops.h", OPS_H);
    f.write("src/ops.c", OPS_C);
    f.write("src/main.cpp", MAIN_CPP);
    f.write(
        "tests/CMakeLists.txt",
        "find_package(GTest REQUIRED)\nadd_executable(ops_test ops_test.cpp)\ntarget_link_libraries(ops_test PRIVATE ops GTest::gtest_main)\ninclude(GoogleTest)\ngtest_discover_tests(ops_test)\n",
    );
    f.write("tests/ops_test.cpp", TEST_CPP);
    f
}

fn ide(f: &Fixture, trusted: bool) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    discovered(&mut ide);
    ide
}

/// Discovery as a consumer drives it: a manifest change (the build files
/// `meson setup` writes, reported by the watcher whenever it gets to them)
/// stops discovery and leaves it to be asked for again, as the tasks view
/// does.
fn discovered(ide: &mut Ide) {
    ide.request_projects().unwrap();
    wait(ide, "project discovery", Duration::from_secs(60), |ide| {
        if matches!(ide.projects(), ProjectsState::NotRequested) {
            ide.request_projects().unwrap();
        }
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
}

const PROJECT: &str = "sorite.cpp/project#.";

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + limit;
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn task(ide: &Ide, suffix: &str) -> TaskId {
    let ids: Vec<TaskId> = ide.task_configs().iter().map(|c| c.id.clone()).collect();
    ids.iter()
        .find(|id| id.0.ends_with(&format!("#{suffix}")))
        .unwrap_or_else(|| panic!("no task `{suffix}` in {ids:?}"))
        .clone()
}

fn run(ide: &mut Ide, suffix: &str) -> (RunId, RunState) {
    let id = task(ide, suffix);
    let run = ide.run_task(&id).unwrap();
    wait(ide, suffix, Duration::from_secs(600), |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    (run, ide.task_run(run).unwrap().state)
}

fn succeeded(state: &RunState) -> bool {
    matches!(state, RunState::Exited { success: true, .. })
}

fn failed(state: &RunState) -> bool {
    matches!(state, RunState::Exited { success: false, .. })
}

fn output(ide: &Ide, run: RunId) -> String {
    format!(
        "{}\n{}",
        ide.task_output(run, OutputStream::Stdout).unwrap(),
        ide.task_output(run, OutputStream::Stderr).unwrap()
    )
}

fn ok(ide: &mut Ide, suffix: &str) -> RunId {
    let (run, state) = run(ide, suffix);
    assert!(
        succeeded(&state),
        "{suffix}: {state:?}\n{}",
        output(ide, run)
    );
    run
}

fn results(ide: &Ide, run: RunId) -> Vec<(String, TestOutcome)> {
    let mut results: Vec<(String, TestOutcome)> = ide
        .task_run(run)
        .unwrap()
        .tests
        .iter()
        .map(|t| (t.result.name.clone(), t.result.outcome))
        .collect();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    results
}

fn shape(ide: &Ide, project: &str) -> Vec<(TargetKind, String)> {
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let p = report
        .projects
        .iter()
        .find(|p| p.id == project)
        .unwrap_or_else(|| panic!("{:?}", report.projects));
    p.targets.iter().map(|t| (t.kind, t.name.clone())).collect()
}

fn frameworks(ide: &Ide, project: &str) -> Vec<String> {
    let ProjectsState::Ready(report) = ide.projects() else {
        return Vec::new();
    };
    report
        .projects
        .iter()
        .find(|p| p.id == project)
        .map(|p| p.targets[0].frameworks.clone())
        .unwrap_or_default()
}

/// A successful configure makes discovery run again (when asked, as the
/// tasks view does), now with the exact targets.
fn configured(ide: &mut Ide, project: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !frameworks(ide, project)
        .iter()
        .any(|x| x == "configured (build)")
    {
        assert!(Instant::now() < deadline, "no rediscovery after configure");
        ide.request_projects().unwrap();
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn first_error(ide: &Ide, run: RunId) -> (PathBuf, u32, Option<u32>, String) {
    let view = ide.task_run(run).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error)
        .unwrap_or_else(|| {
            panic!(
                "{:?}\n{:?}\n{}",
                view.problems,
                view.state,
                output(ide, run)
            )
        });
    (
        problem.location.clone().unwrap_or_default(),
        problem.diagnostic.line,
        problem.diagnostic.column,
        problem.diagnostic.message.clone(),
    )
}

#[test]
#[ignore = "requires a C/C++ compiler, CMake and GoogleTest"]
fn a_cmake_project_configures_builds_tests_and_runs() {
    let f = calc();
    let mut ide = ide(&f, true);
    // Read from the listfiles before any configure.
    assert_eq!(
        shape(&ide, PROJECT),
        [
            (TargetKind::Package, "calc".to_owned()),
            (TargetKind::Library, "ops".to_owned()),
            (TargetKind::Binary, "calc".to_owned()),
            (TargetKind::Test, "ops_test".to_owned()),
        ]
    );

    ok(&mut ide, "cmake:configure:Debug");
    assert!(f.root.join("build/compile_commands.json").is_file());
    configured(&mut ide, PROJECT);
    let known = frameworks(&ide, PROJECT);
    assert!(known.iter().any(|f| f == "configured (build)"), "{known:?}");
    assert!(
        known
            .iter()
            .any(|f| f.starts_with("compile_commands.json (3 files")),
        "{known:?}"
    );

    let build = ok(&mut ide, "cmake:build:Debug");
    let artifacts = &ide.task_run(build).unwrap().artifacts;
    let calc = artifacts.iter().find(|a| a.target == "calc").unwrap();
    assert!(calc.executable.is_file() && !calc.test);
    assert!(artifacts.iter().any(|a| a.target == "ops_test" && a.test));

    // GoogleTest through CTest's JUnit report: one fails at its line.
    let (test, state) = run(&mut ide, "cmake:test:Debug");
    assert!(failed(&state), "{state:?}");
    assert_eq!(
        results(&ide, test),
        [
            ("Ops.Adds".into(), TestOutcome::Passed),
            ("Ops.BrokenOnPurpose".into(), TestOutcome::Failed),
        ],
        "{}",
        output(&ide, test)
    );
    let view = ide.task_run(test).unwrap();
    let failure = view
        .tests
        .iter()
        .find(|t| t.result.outcome == TestOutcome::Failed)
        .unwrap();
    assert_eq!(
        failure.result.location,
        Some((f.root.join("tests/ops_test.cpp"), 7)),
        "{failure:?}"
    );

    let main = ok(&mut ide, "cmake:run:calc");
    assert!(output(&ide, main).contains("calc 5"));

    // The same target in the release folder, chosen by a run
    // configuration's build configuration (P4-037).
    ok(&mut ide, "cmake:configure:Release");
    configured(&mut ide, PROJECT);
    {
        use ide_core::run_sessions::{ComponentState, RunMode};
        use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
        let mut build = RunConfiguration::new("release", "Release", RunKind::Build);
        build.project = Some(PROJECT.into());
        build.build_configuration = Some("Release".into());
        let mut launch = RunConfiguration::new("calc", "Calc", RunKind::Launch);
        launch.project = Some(PROJECT.into());
        launch.target = Some("calc".into());
        launch.build_configuration = Some("Release".into());
        launch.before = vec!["release".into()];
        for config in [build, launch] {
            ide.save_run_configuration(config, Scope::Private, None)
                .unwrap();
        }
        let session = ide.start_run_configuration("calc", RunMode::Run).unwrap();
        let deadline = Instant::now() + Duration::from_secs(300);
        while !ide.run_session(&session).unwrap().is_finished() {
            assert!(Instant::now() < deadline, "the release run");
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        let component = ide.run_session(&session).unwrap().components[0].clone();
        assert_eq!(component.state, ComponentState::Exited, "{component:?}");
        let run = *component.runs.last().unwrap();
        assert!(output(&ide, run).contains("calc 5"));
        assert!(f.root.join("build-release/CMakeCache.txt").is_file());
    }

    // A compile error is a problem at its line and column.
    f.write(
        "src/main.cpp",
        &MAIN_CPP.replace("ops_add(2, 3)", "ops_mul(2, 3)"),
    );
    let (broken, state) = run(&mut ide, "cmake:build:Debug");
    assert!(failed(&state), "{state:?}");
    let (path, line, column, message) = first_error(&ide, broken);
    assert_eq!(
        ide_core::workspace::canonicalize(&path).unwrap(),
        f.root.join("src/main.cpp")
    );
    assert_eq!(line, 5, "{message}");
    assert!(column.is_some());
}

const OVERFLOW_C: &str = "#include <stdlib.h>

int fill(int *buffer, int count) {
    for (int i = 0; i <= count; i++) {
        buffer[i] = i;
    }
    return buffer[0];
}

int main(void) {
    int *buffer = malloc(4 * sizeof(int));
    int first = fill(buffer, 4);
    free(buffer);
    return first;
}
";

const OVERFLOW_INT_C: &str = "#include <limits.h>
#include <stdio.h>

int main(int argc, char **argv) {
    (void)argv;
    int big = INT_MAX;
    int sum = big + argc;
    printf(\"%d\\n\", sum);
    return 0;
}
";

#[test]
#[ignore = "requires GCC or Clang with sanitizers"]
fn sanitizer_reports_point_at_the_source_line() {
    let f = Fixture::new("loose");
    f.write("overflow.c", OVERFLOW_C);
    f.write("ub.c", OVERFLOW_INT_C);
    let mut ide = ide(&f, true);
    let build = ok(&mut ide, "cc:asan:overflow.c");
    assert_eq!(ide.task_run(build).unwrap().artifacts.len(), 1);
    let (asan, state) = run(&mut ide, "cc:run:overflow.c");
    assert!(failed(&state), "{state:?}");
    let (path, line, _, message) = first_error(&ide, asan);
    assert_eq!(path, f.root.join("overflow.c"));
    assert_eq!(line, 5, "{message}");
    assert!(
        message.starts_with("AddressSanitizer: heap-buffer-overflow"),
        "{message}"
    );

    if cfg!(windows) {
        // MSVC (the Windows compiler) has AddressSanitizer only: no
        // UndefinedBehaviorSanitizer. Recorded as unsupported in the MV-3
        // matrix rather than tested here.
        return;
    }
    ok(&mut ide, "cc:asan:ub.c");
    let ub = ok(&mut ide, "cc:run:ub.c");
    let (path, line, _, message) = first_error(&ide, ub);
    assert_eq!((path, line), (f.root.join("ub.c"), 7), "{message}");
    assert!(message.contains("signed integer overflow"), "{message}");
}

#[test]
#[ignore = "requires a C compiler, Meson, Ninja and Make"]
fn meson_and_make_projects_build_test_and_run() {
    let f = Fixture::new("both");
    f.write(
        "mes/meson.build",
        "project('mcalc', 'c')\nexe = executable('mcalc', 'main.c')\ntest('runs', exe)\ntest('fails', exe, args : ['fail'])\n",
    );
    f.write(
        "mes/main.c",
        "#include <stdio.h>\n#include <string.h>\nint main(int argc, char **argv) {\n    if (argc > 1 && strcmp(argv[1], \"fail\") == 0) return 1;\n    printf(\"mcalc ok\\n\");\n    return 0;\n}\n",
    );
    f.write(
        "mk/Makefile",
        "all: app\napp: app.c\n\tcc -Wall -o app app.c\ncheck: app\n\t./app\n",
    );
    f.write(
        "mk/app.c",
        "#include <stdio.h>\nint main(void) { puts(\"make ok\"); return 0; }\n",
    );
    let mut ide = ide(&f, true);
    ok(&mut ide, "meson:setup");
    discovered(&mut ide);
    configured(&mut ide, "sorite.cpp/project#mes");
    let compile = ok(&mut ide, "meson:compile");
    assert!(
        ide.task_run(compile)
            .unwrap()
            .artifacts
            .iter()
            .any(|a| a.target == "mcalc")
    );
    let (test, state) = run(&mut ide, "meson:test");
    assert!(failed(&state), "{state:?}");
    assert_eq!(
        results(&ide, test),
        [
            ("fails".into(), TestOutcome::Failed),
            ("runs".into(), TestOutcome::Passed),
        ],
        "{}",
        output(&ide, test)
    );
    let main = ok(&mut ide, "meson:run:mcalc");
    assert!(output(&ide, main).contains("mcalc ok"));

    let check = ok(&mut ide, "make:check");
    assert!(output(&ide, check).contains("make ok"));
    // macOS ships GNU Make 3.81, which compares whole seconds: a source
    // written in the same second as the build looks up to date.
    std::thread::sleep(Duration::from_millis(1100));
    f.write("mk/app.c", "int main(void) { return undeclared; }\n");
    let (broken, state) = run(&mut ide, "make:all");
    assert!(failed(&state), "{state:?}");
    let (path, line, _, _) = first_error(&ide, broken);
    assert_eq!((path, line), (f.root.join("mk/app.c"), 1));
}

#[test]
#[ignore = "requires a C compiler"]
fn untrusted_folders_refuse_tasks_and_a_missing_compiler_is_reported() {
    let f = Fixture::new("hello");
    f.write(
        "hello.c",
        "#include <stdio.h>\nint main(void) { puts(\"hello\"); return 0; }\n",
    );
    let mut ide = ide(&f, false);
    let build = task(&ide, "cc:build:hello.c");
    let err = ide.run_task(&build).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");
    assert!(ide.task_runs().is_empty());

    ide.set_workspace_trust(true).unwrap();
    ok(&mut ide, "cc:build:hello.c");
    let hello = ok(&mut ide, "cc:run:hello.c");
    assert!(output(&ide, hello).contains("hello"));

    // A compiler that is chosen and then removed.
    let project = "sorite.cpp/project#.";
    let gone = f.config.parent().unwrap().join("gone/bin");
    fs::create_dir_all(&gone).unwrap();
    fs::write(gone.join("gcc"), "").unwrap();
    ide.select_toolchain(project, Some(&gone.join("gcc")))
        .unwrap();
    fs::remove_dir_all(gone.parent().unwrap()).unwrap();
    match ide.toolchain_status(project).unwrap() {
        Ok(ide_core::languages::provider::ToolchainStatus::Missing { guidance, .. }) => {
            assert!(guidance.contains("no longer exists"), "{guidance}")
        }
        other => panic!("{other:?}"),
    }
    let err = ide.run_task(&build).unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    let err = ide
        .select_toolchain(project, Some(&f.root.join("hello.c")))
        .unwrap_err();
    assert!(err.contains("not a GCC, Clang or MSVC"), "{err}");
}

fn poll_for(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(180);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn caret(ide: &mut Ide, doc: DocumentId, line: usize, column: usize) -> usize {
    let offset = ide
        .document(doc)
        .unwrap()
        .text
        .position_to_char(TextPosition::new(line, column));
    ide.set_selection(doc, Selection::caret(offset));
    offset
}

fn diagnostics_on(ide: &Ide, doc: DocumentId, line: usize) -> Vec<String> {
    let doc = ide.document(doc).unwrap();
    doc.diagnostics
        .iter()
        .filter(|d| doc.text.char_to_position(d.range.start).line == line)
        .map(|d| d.message.clone())
        .collect()
}

fn running(ide: &mut Ide, doc: DocumentId) {
    poll_for(ide, "clangd", |ide| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(doc).semantic
        {
            panic!("clangd failed to start: {message}");
        }
        matches!(
            ide.language_status(doc).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
}

#[test]
#[ignore = "requires a C/C++ compiler, CMake, GoogleTest and clangd"]
fn clangd_reads_the_compile_database_across_files() {
    let f = calc();
    f.write(
        "src/main.cpp",
        &MAIN_CPP.replace(
            "    return 0;",
            "    std::string wrong = ops_add(1, 1);\n    ops_\n    return 0;",
        ),
    );
    let mut ide = ide(&f, true);
    ok(&mut ide, "cmake:configure:Debug");
    configured(&mut ide, PROJECT);

    let main = ide.open_file(&f.root.join("src/main.cpp")).unwrap();
    running(&mut ide, main);
    assert_eq!(ide.service_root_of(main), Some(f.root.as_path()));
    // A C file of the same project shares the server's root.
    let ops = ide.open_file(&f.root.join("src/ops.c")).unwrap();
    running(&mut ide, ops);
    assert_eq!(ide.service_root_of(ops), Some(f.root.as_path()));

    // The include path comes from the compile database: the error is
    // about the type, not a missing header.
    poll_for(&mut ide, "diagnostics", |ide| {
        !diagnostics_on(ide, main, 6).is_empty()
    });
    let messages = diagnostics_on(&ide, main, 6);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("std::string") || m.contains("no viable conversion")),
        "{messages:?}"
    );
    assert!(diagnostics_on(&ide, main, 1).is_empty(), "ops.h was found");

    // Completion offers the other file's declarations.
    caret(&mut ide, main, 7, 8);
    poll_for(&mut ide, "completion", |ide| {
        let _ = ide.request_completion(main, CompletionTrigger::Invoked);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label.contains("ops_sub")))
    });
    ide.completion_close();

    // Hover shows the header's comment; definition reaches the C source.
    let at = caret(&mut ide, main, 4, 18);
    poll_for(&mut ide, "hover", |ide| {
        let _ = ide.request_hover(main, at);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hover()
            .is_some_and(|h| h.text.contains("Adds two integers"))
    });
    caret(&mut ide, main, 4, 18);
    let mut target = None;
    poll_for(&mut ide, "definition", |ide| {
        let _ = ide.goto_definition(main);
        for _ in 0..60 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    target = Some(doc);
                }
            }
            if target.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        target.is_some_and(|d| {
            ide.document(d).is_some_and(|doc| {
                doc.path.ends_with("src/ops.c") || doc.path.ends_with("src/ops.h")
            })
        })
    });
}

#[test]
#[ignore = "requires a C compiler and CMake"]
fn cmake_configure_evaluates_the_project_model_only_when_trusted() {
    let f = Fixture::new("model");
    let sentinel = f.config.with_file_name("cmake-ran");
    f.write(
        "CMakeLists.txt",
        &format!(
            "cmake_minimum_required(VERSION 3.16)\nproject(model C)\n\
             file(TOUCH \"{}\")\n\
             add_subdirectory(lib)\n\
             if(CMAKE_VERSION VERSION_GREATER_EQUAL 3.14)\n  add_executable(tool app/main.c)\n  target_link_libraries(tool PRIVATE core)\nendif()\n",
            sentinel.display().to_string().replace('\\', "/")
        ),
    );
    f.write(
        "lib/CMakeLists.txt",
        "add_library(core STATIC core.c)\ntarget_include_directories(core PUBLIC include)\n\
         target_compile_definitions(core PUBLIC CORE_LEVEL=2)\n",
    );
    f.write(
        "lib/core.c",
        "#include \"core.h\"\nint core_level(void) { return CORE_LEVEL; }\n",
    );
    f.write("lib/include/core.h", "int core_level(void);\n");
    f.write(
        "app/main.c",
        "#include \"core.h\"\nint main(void) { return core_level() - 2; }\n",
    );

    let mut restricted = ide(&f, false);
    let model = restricted.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    assert_eq!(
        facts.origin,
        ide_core::languages::project_model::FactOrigin::Partial,
        "{:?}",
        facts.unresolved
    );
    assert!(restricted.project_evaluation_consent(PROJECT).is_some());
    assert!(restricted.evaluate_project(PROJECT).is_err());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !sentinel.exists(),
        "sentinel: CMake ran in a restricted folder"
    );
    drop(restricted);

    let mut ide = ide(&f, true);
    ide.evaluate_project(PROJECT).unwrap();
    wait(
        &mut ide,
        "the CMake evaluation",
        Duration::from_secs(180),
        |ide| {
            !matches!(
                ide.project_evaluation(PROJECT),
                ide_core::project_model::EvaluationStatus::Running { .. }
            )
        },
    );
    assert!(
        matches!(
            ide.project_evaluation(PROJECT),
            ide_core::project_model::EvaluationStatus::Ready { .. }
        ),
        "{:?}",
        ide.project_evaluation(PROJECT)
    );
    assert!(sentinel.exists(), "CMake did not run");
    let model = ide.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    assert!(matches!(
        facts.origin,
        ide_core::languages::project_model::FactOrigin::Evaluated(_)
    ));
    assert!(
        facts.unresolved.iter().all(|u| !u.contains("condition")),
        "{:?}",
        facts.unresolved
    );
    let core = facts
        .variants
        .iter()
        .find(|v| v.target.as_deref() == Some("core"))
        .unwrap();
    assert!(
        core.defines.contains(&"CORE_LEVEL=2".to_owned()),
        "{:?}",
        core.defines
    );
    let tool = facts
        .variants
        .iter()
        .find(|v| v.target.as_deref() == Some("tool"))
        .unwrap();
    assert!(
        tool.defines.contains(&"CORE_LEVEL=2".to_owned()),
        "{:?}",
        tool.defines
    );
    assert_eq!(tool.references, [f.root.join("lib")]);
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| { s.target.as_deref() == Some("tool") && s.path == f.root.join("app") }),
        "{:?}",
        facts.source_sets
    );
    // Nothing was configured or built inside the project.
    assert!(!f.root.join("build").exists());
    assert!(!f.root.join("CMakeCache.txt").exists());
}

/// P4-022: the selected configuration points clangd at its own compile
/// database, so branches its defines skip are faded (clangd's inactive
/// regions); header and source switching and the include list come from
/// the same server. The databases are written by hand: one without and
/// one with `-DFAST`.
#[test]
#[ignore = "requires clangd"]
fn clangd_follows_the_selected_configuration() {
    let f = Fixture::new("speed");
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(speed LANGUAGES CXX)\nadd_executable(speed main.cpp)\n",
    );
    f.write("main.h", "#pragma once\nint pick();\n");
    f.write(
        "main.cpp",
        "#include \"main.h\"\n#ifdef FAST\nint pick() { return 1; }\n#else\nint pick() { return 0; }\n#endif\n",
    );
    // `arguments`, not a `command` string: Windows paths would need shell
    // quoting rules that differ between platforms.
    let database = |dir: &str, flags: &[&str]| {
        let main = f.root.join("main.cpp").display().to_string();
        let mut arguments = vec!["c++".to_owned()];
        arguments.extend(flags.iter().map(|s| s.to_string()));
        arguments.push(format!("-I{}", f.root.display()));
        arguments.extend(["-c".to_owned(), main.clone()]);
        let entry = serde_json::json!([{
            "directory": f.root.join(dir).display().to_string(),
            "file": main,
            "arguments": arguments,
        }]);
        f.write(&format!("{dir}/compile_commands.json"), &entry.to_string());
    };
    database("build", &[]);
    database("build-release", &["-DFAST"]);
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("main.cpp")).unwrap();
    running(&mut ide, main);
    // Which line is faded: line 2 (FAST) under Debug, line 4 under Release.
    let inactive_line = |ide: &Ide| {
        let doc = ide.document(main).unwrap();
        let lines: Vec<usize> = doc
            .inactive
            .iter()
            .map(|r| doc.text.char_to_position(r.start).line)
            .collect();
        lines
    };
    poll_for(&mut ide, "Debug's inactive region", |ide| {
        inactive_line(ide).contains(&2)
    });
    assert!(!inactive_line(&ide).contains(&4));
    assert!(
        ide.decorations(main, 0..7)
            .iter()
            .any(|d| d.kind == ide_core::decorations::DecorationKind::Inactive)
    );

    // Includes and the header, from clangd.
    use ide_core::commands::ids;
    assert!(ide.server_extension_available(main, ids::SWITCH_SOURCE_HEADER));
    assert!(ide.server_extension_available(main, ids::SHOW_INCLUDES));
    poll_for(&mut ide, "the include list", |ide| {
        if ide.locations().is_none() {
            let _ = ide.show_includes(main);
            for _ in 0..20 {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        ide.locations().is_some()
    });
    let includes: Vec<PathBuf> = ide
        .locations()
        .unwrap()
        .items
        .iter()
        .map(|i| i.path.clone())
        .collect();
    assert_eq!(includes, [f.root.join("main.h")]);
    ide.close_locations();
    let mut header = None;
    poll_for(&mut ide, "the header", |ide| {
        let _ = ide.switch_source_header(main);
        for _ in 0..40 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    header = Some(doc);
                }
            }
            if header.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        header.is_some()
    });
    assert_eq!(
        ide.document(header.unwrap()).unwrap().path,
        f.root.join("main.h")
    );

    // Release: clangd restarts on build-release's database.
    let project = ide.projects_of(&f.root.join("main.cpp")).remove(0);
    ide.set_project_setting(&project, "project.configuration", Some("Release"))
        .unwrap();
    assert!(ide.semantic_context(&project).applied);
    poll_for(&mut ide, "Release's inactive region", |ide| {
        let lines = inactive_line(ide);
        lines.contains(&4) && !lines.contains(&2)
    });
    // ASan has no database: not honoured, said so.
    ide.set_project_setting(&project, "project.configuration", Some("ASan"))
        .unwrap();
    assert!(!ide.semantic_context(&project).applied);
}

/// GCC and Clang one after the other in the same folders (P4-037): each
/// build system really changes to the chosen compiler, also in a build
/// folder that was set up with the other one, and the evaluated model
/// reports it.
// On macOS `gcc` is Clang under another name.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires GCC, Clang, CMake, Meson, Ninja and Make"]
fn another_compiler_reaches_every_build_system() {
    use ide_core::ToolchainReach;
    use ide_core::project_model::EvaluationStatus;
    let compilers: Vec<PathBuf> = ["gcc", "clang"]
        .iter()
        .map(|name| {
            let path = std::env::var_os("PATH").unwrap();
            let mut found = std::env::split_paths(&path).map(|d| d.join(name));
            found.find(|p| p.is_file()).expect("both are on PATH")
        })
        .collect();
    let who = "#include <stdio.h>\nint main(void) {\n#ifdef __clang__\n    puts(\"by clang\");\n#else\n    puts(\"by gcc\");\n#endif\n#ifdef NDEBUG\n    puts(\"optimised\");\n#endif\n    return 0;\n}\n";
    let f = Fixture::new("who");
    f.write(
        "cm/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(cm C)\nadd_executable(cm main.c)\n",
    );
    f.write("cm/main.c", who);
    f.write(
        "mes/meson.build",
        "project('mes', 'c')\nexecutable('mes', 'main.c')\n",
    );
    f.write("mes/main.c", who);
    f.write(
        "mk/Makefile",
        "check:\n\trm -f main\n\t$(MAKE) main\n\t./main\n",
    );
    f.write("mk/main.c", who);
    let projects = ["cm", "mes", "mk"].map(|p| format!("sorite.cpp/project#{p}"));
    let mut ide = ide(&f, true);
    // There and back: the second and third round change a build folder.
    for (compiler, name) in [(0, "gcc"), (1, "clang"), (0, "gcc")] {
        for project in &projects {
            ide.select_toolchain(project, Some(&compilers[compiler]))
                .unwrap();
        }
        let by = format!("by {name}");
        ok(&mut ide, "cmake:configure:Release");
        let database = fs::read_to_string(f.root.join("cm/build-release/compile_commands.json"));
        let database = database.expect("still written after a change");
        assert!(database.contains(name), "clangd reads this: {database}");
        ok(&mut ide, "cmake:build:Release");
        let program = f.root.join("cm/build-release/cm");
        let out = std::process::Command::new(program).output().unwrap();
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.contains(&by) && out.contains("optimised"), "{out}");

        ok(&mut ide, "meson:setup");
        discovered(&mut ide);
        ok(&mut ide, "meson:compile");
        let main = ok(&mut ide, "meson:run:mes");
        assert!(output(&ide, main).contains(&by), "{}", output(&ide, main));

        let check = ok(&mut ide, "make:check");
        assert!(output(&ide, check).contains(&by), "{}", output(&ide, check));

        for project in &projects[..2] {
            ide.evaluate_project(project).unwrap();
            wait(
                &mut ide,
                "the evaluation",
                Duration::from_secs(120),
                |ide| {
                    !matches!(
                        ide.project_evaluation(project),
                        EvaluationStatus::Running { .. }
                    )
                },
            );
            let used = ide.toolchain_use(project).unwrap();
            assert_eq!(used.model, ToolchainReach::Verified, "{used:?}");
        }
    }
}
