//! The Rust vertical slice against the real toolchain: Cargo discovery,
//! Cargo tasks (build, check, run, test, target selection, failures, a
//! missing tool, untrusted folders), build artifacts for debugging, and
//! rust-analyzer (completion, hover, diagnostics, definition, one server
//! per Cargo workspace).
//!
//! Every test needs `cargo` on PATH; the rust-analyzer test also needs
//! `rust-analyzer`. They are opt-in so a developer's toolchain is never
//! required: `cargo test -p ide-core --test rust_real -- --ignored`. CI runs
//! them in the real-toolchains job.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::provider::{
    DebugRequest, OutputStream, TargetKind, TaskSeverity, TestOutcome,
};
use ide_core::tasks::{EnvOverride, RunId, RunState, TaskId};
use ide_core::text::{Selection, TextPosition};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

const CALC_LIB: &str = "\
/// Adds two numbers.
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        assert_eq!(super::add(2, 3), 5);
    }
}
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// A Cargo workspace: library `calc` with a unit test and an integration
/// test, and package `app` with two binaries that use it.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir_all(&root).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    };
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"calc\", \"app\"]\nresolver = \"2\"\n",
    );
    f.write(
        "calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    f.write("calc/src/lib.rs", CALC_LIB);
    f.write(
        "calc/tests/math.rs",
        "#[test]\nfn sums() {\n    assert_eq!(calc::add(1, 1), 2);\n}\n",
    );
    f.write(
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ncalc = { path = \"../calc\" }\n",
    );
    f.write(
        "app/src/main.rs",
        "fn main() {\n    println!(\"sum={}\", calc::add(2, 3));\n}\n",
    );
    f.write(
        "app/src/bin/other.rs",
        "fn main() {\n    println!(\"other binary\");\n}\n",
    );
    f
}

fn ide(f: &Fixture, trusted: bool) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide
}

fn wait(
    ide: &mut Ide,
    what: &str,
    limit: Duration,
    mut done: impl FnMut(&Ide) -> bool,
) -> Vec<IdeEvent> {
    let deadline = Instant::now() + limit;
    let mut events = Vec::new();
    loop {
        events.extend(ide.poll(Instant::now()));
        if done(ide) {
            return events;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn discover(ide: &mut Ide) {
    ide.request_projects().unwrap();
    wait(ide, "project discovery", Duration::from_secs(30), |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
}

/// The provider task whose id ends with `#<suffix>`.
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
    wait(ide, suffix, Duration::from_secs(300), |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    (run, ide.task_run(run).unwrap().state)
}

fn succeeded(state: &RunState) -> bool {
    matches!(state, RunState::Exited { success: true, .. })
}

fn stdout(ide: &Ide, run: RunId) -> String {
    ide.task_output(run, OutputStream::Stdout).unwrap()
}

#[test]
#[ignore = "requires cargo on PATH"]
fn cargo_workspace_is_discovered_statically_with_its_targets() {
    let f = fixture();
    // Discovery never runs Cargo, so an untrusted folder can be listed.
    let mut ide = ide(&f, false);
    discover(&mut ide);
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    assert_eq!(report.projects.len(), 1, "{:?}", report.projects);
    let project = &report.projects[0];
    assert_eq!(project.root, f.root);
    let targets: Vec<(TargetKind, &str, Option<&str>)> = project
        .targets
        .iter()
        .map(|t| (t.kind, t.name.as_str(), t.package.as_deref()))
        .collect();
    for expected in [
        (TargetKind::Library, "calc", Some("calc")),
        (TargetKind::Test, "math", Some("calc")),
        (TargetKind::Binary, "app", Some("app")),
        (TargetKind::Binary, "other", Some("app")),
    ] {
        assert!(targets.contains(&expected), "{expected:?} in {targets:?}");
    }
    assert!(!f.root.join("Cargo.lock").exists(), "nothing was run");
    for id in [
        "build",
        "check",
        "test",
        "run:app/app",
        "run:app/other",
        "test:calc/math",
    ] {
        task(&ide, id);
    }
}

#[test]
#[ignore = "requires cargo on PATH"]
fn cargo_tasks_build_check_run_and_test_with_structured_results() {
    let f = fixture();
    let mut ide = ide(&f, true);
    discover(&mut ide);

    let (build, state) = run(&mut ide, "build");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, build));
    let view = ide.task_run(build).unwrap();
    assert!(view.problems.is_empty(), "{:?}", view.problems);
    // Executables come from Cargo's own artifact messages.
    let app = view
        .artifacts
        .iter()
        .find(|a| a.target == "app" && !a.test)
        .unwrap_or_else(|| panic!("{:?}", view.artifacts));
    assert!(app.executable.is_absolute() && app.executable.is_file());

    let (check, state) = run(&mut ide, "check");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, check));

    // Target selection: each binary runs on its own.
    let (main_bin, state) = run(&mut ide, "run:app/app");
    assert!(succeeded(&state), "{state:?}");
    assert!(stdout(&ide, main_bin).contains("sum=5"));
    assert!(!stdout(&ide, main_bin).contains("other binary"));
    let (other, state) = run(&mut ide, "run:app/other");
    assert!(succeeded(&state), "{state:?}");
    assert!(stdout(&ide, other).contains("other binary"));

    // Tests: structured outcomes from libtest's output.
    let (tests, state) = run(&mut ide, "test");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, tests));
    let names: Vec<(String, TestOutcome)> = ide
        .task_run(tests)
        .unwrap()
        .tests
        .iter()
        .map(|t| (t.result.name.clone(), t.result.outcome))
        .collect();
    assert!(
        names.contains(&("tests::adds".into(), TestOutcome::Passed)),
        "{names:?}"
    );
    assert!(
        names.contains(&("sums".into(), TestOutcome::Passed)),
        "{names:?}"
    );

    // One integration test target only.
    let (math, state) = run(&mut ide, "test:calc/math");
    assert!(succeeded(&state), "{state:?}");
    let only: Vec<String> = ide
        .task_run(math)
        .unwrap()
        .tests
        .iter()
        .map(|t| t.result.name.clone())
        .collect();
    assert_eq!(only, ["sums"]);

    // A debug launch plan uses the artifact Cargo reported, never a guess.
    match ide.debug_launch_plan(build, "app", Vec::new()) {
        Ok(plan) => match plan.request {
            DebugRequest::Launch { program, .. } => assert_eq!(program, app.executable),
            other => panic!("{other:?}"),
        },
        Err(err) => assert!(err.contains("lldb-dap was not found"), "{err}"),
    }
    assert!(ide.debug_launch_plan(build, "missing", Vec::new()).is_err());
}

#[test]
#[ignore = "requires cargo on PATH"]
fn cargo_failures_become_problems_and_failed_tests() {
    let f = fixture();
    let mut ide = ide(&f, true);
    discover(&mut ide);

    f.write(
        "app/src/main.rs",
        "fn main() {\n    let n: u32 = \"text\";\n    println!(\"{n}\");\n}\n",
    );
    let (check, state) = run(&mut ide, "check");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let view = ide.task_run(check).unwrap();
    let error = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error)
        .unwrap_or_else(|| panic!("{:?}", view.problems));
    assert!(
        error.diagnostic.message.contains("mismatched types"),
        "{error:?}"
    );
    assert_eq!(error.diagnostic.line, 2);
    assert_eq!(
        error.location.as_deref(),
        Some(f.root.join("app/src/main.rs").as_path())
    );

    f.write("app/src/main.rs", "fn main() {}\n");
    f.write(
        "calc/tests/math.rs",
        "#[test]\nfn sums() {\n    assert_eq!(calc::add(1, 1), 3, \"wrong sum\");\n}\n",
    );
    let (tests, state) = run(&mut ide, "test:calc/math");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let view = ide.task_run(tests).unwrap();
    let failed = view
        .tests
        .iter()
        .find(|t| t.result.name == "sums")
        .unwrap_or_else(|| panic!("{:?}", view.tests));
    assert_eq!(failed.result.outcome, TestOutcome::Failed);
    assert!(
        failed
            .result
            .message
            .as_deref()
            .is_some_and(|m| m.contains("wrong sum"))
    );
    assert_eq!(failed.result.location.as_ref().map(|(_, l)| *l), Some(3));
    assert_eq!(
        failed.location.as_deref(),
        Some(f.root.join("calc/tests/math.rs").as_path())
    );
}

#[test]
#[ignore = "requires cargo on PATH"]
fn missing_cargo_and_untrusted_folders_never_run() {
    let f = fixture();
    let mut ide = ide(&f, false);
    discover(&mut ide);
    let build = task(&ide, "build");
    let err = ide.run_task(&build).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");
    assert!(ide.task_runs().is_empty());
    assert!(!f.root.join("target").exists());

    // Trusted, but the task sets its own PATH without Cargo: the program
    // is looked up there, so the run fails before anything starts.
    ide.set_workspace_trust(true).unwrap();
    let empty = f._dir.path().join("empty-bin");
    fs::create_dir_all(&empty).unwrap();
    let mut config = ide.task_config(&build).unwrap().clone();
    config.env.push(EnvOverride {
        name: "PATH".into(),
        value: empty.to_string_lossy().into_owned(),
        secret: false,
    });
    ide.update_task(config).unwrap();
    let run = ide.run_task(&build).unwrap();
    wait(
        &mut ide,
        "the run to fail",
        Duration::from_secs(30),
        |ide| {
            ide.task_run(run)
                .is_some_and(|r| matches!(r.state, RunState::Failed(_)))
        },
    );
    let RunState::Failed(reason) = ide.task_run(run).unwrap().state else {
        unreachable!()
    };
    assert!(reason.contains("was not found on PATH"), "{reason}");
    assert!(!f.root.join("target").exists());

    // A machine where the toolchain service finds no Cargo: the toolchain
    // check refuses with setup guidance before anything runs.
    let machine = f._dir.path().join("machine");
    fs::create_dir_all(&machine).unwrap();
    let mut env = std::collections::BTreeMap::new();
    env.insert("PATH".to_owned(), empty.to_string_lossy().into_owned());
    let mut host = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(machine.clone()),
        env,
    );
    host.system_root = Some(machine);
    let mut options = IdeOptions::new(ConfigPaths::at(f._dir.path().join("config2")));
    options.toolchain_host = Some(host);
    let mut bare = Ide::new(options);
    bare.open_workspace(&f.root).unwrap();
    bare.set_workspace_trust(true).unwrap();
    discover(&mut bare);
    let err = bare.run_task(&build).unwrap_err();
    assert!(err.contains("Install Rust with rustup"), "{err}");
    assert!(err.contains("never installs"), "{err}");
    assert!(bare.task_runs().is_empty());
    assert!(!f.root.join("target").exists());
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

#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_serves_the_cargo_workspace_with_one_server() {
    let f = fixture();
    // A second, independent Cargo package gets its own server.
    f.write(
        "tools/lint/Cargo.toml",
        "[package]\nname = \"lint\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    f.write("tools/lint/src/main.rs", "fn main() {}\n");
    fs::write(
        f.root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"calc\", \"app\"]\nexclude = [\"tools\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let total = calc::add(2, 3);\n    let text: String = total;\n    calc::\n}\n",
    );
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("app/src/main.rs")).unwrap();
    let lib = ide.open_file(&f.root.join("calc/src/lib.rs")).unwrap();
    let lint = ide
        .open_file(&f.root.join("tools/lint/src/main.rs"))
        .unwrap();
    poll_for(&mut ide, "servers", |ide| {
        for d in [main, lib, lint] {
            if let SemanticStatus::Service {
                state: ServiceState::Failed { message },
                ..
            } = ide.language_status(d).semantic
            {
                panic!("rust-analyzer failed to start: {message}");
            }
        }
        [main, lib, lint].iter().all(|d| {
            matches!(
                ide.language_status(*d).semantic,
                SemanticStatus::Service {
                    state: ServiceState::Running,
                    ..
                }
            )
        })
    });
    assert_eq!(ide.service_root_of(main), Some(f.root.as_path()));
    assert_eq!(ide.service_root_of(lib), Some(f.root.as_path()));
    assert_eq!(
        ide.service_root_of(lint),
        Some(f.root.join("tools/lint").as_path())
    );
    assert_eq!(ide.services_spawned(), 2, "one server per Cargo workspace");

    // Diagnostics: the mismatched type on line 3.
    poll_for(&mut ide, "diagnostics", |ide| {
        let doc = ide.document(main).unwrap();
        doc.diagnostics
            .iter()
            .any(|d| doc.text.char_to_position(d.range.start).line == 2)
    });

    // Hover over `add` shows its documentation from the other crate.
    let at = caret(&mut ide, main, 1, 22);
    poll_for(&mut ide, "hover", |ide| {
        if ide.hover().is_none() {
            let _ = ide.request_hover(main, at);
            for _ in 0..20 {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(50));
                if ide.hover().is_some() {
                    break;
                }
            }
        }
        ide.hover()
            .is_some_and(|h| h.text.contains("Adds two numbers"))
    });

    // Completion after `calc::` offers `add`.
    caret(&mut ide, main, 3, 10);
    poll_for(&mut ide, "completion", |ide| {
        let ready = ide.completion().is_some_and(|c| !c.loading);
        if !ready {
            let _ = ide.request_completion(main, CompletionTrigger::Invoked);
            for _ in 0..20 {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label.starts_with("add")))
    });
    ide.completion_close();

    // Definition of `add` opens the library at its declaration.
    caret(&mut ide, main, 1, 22);
    poll_for(&mut ide, "definition", |ide| {
        let _ = ide.goto_definition(main);
        let mut navigated = None;
        for _ in 0..40 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    navigated = Some(doc);
                }
            }
            if navigated.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        navigated == Some(lib) && ide.caret_display(lib) == Some((2, 8))
    });
}

#[test]
#[ignore = "requires cargo on PATH"]
fn features_examples_and_package_facts_from_the_manifest() {
    let f = fixture();
    // `calc` gains features (one gating code), a build script, an example
    // and an inherited edition.
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"calc\", \"app\"]\nresolver = \"2\"\n\n[workspace.package]\nedition = \"2021\"\nrust-version = \"1.70\"\n",
    );
    f.write(
        "calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition.workspace = true\nrust-version.workspace = true\n\n[features]\ndefault = [\"double\"]\ndouble = []\nloud = []\n",
    );
    f.write(
        "calc/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n}\n",
    );
    f.write(
        "calc/src/lib.rs",
        &format!(
            "{CALC_LIB}
/// Twice `a`, only with feature `double`.
#[cfg(feature = \"double\")]
pub fn double(a: i32) -> i32 {{
    a * 2
}}

/// Fails to build on its own: `loud` without `double` uses it.
#[cfg(feature = \"loud\")]
pub fn shout(a: i32) -> i32 {{
    double(a)
}}
"
        ),
    );
    f.write(
        "calc/examples/tour.rs",
        "fn main() {\n    println!(\"tour={}\", calc::double(calc::add(1, 2)));\n}\n",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let facts = report.projects[0]
        .targets
        .iter()
        .find(|t| t.kind == TargetKind::Package && t.name == "calc")
        .unwrap_or_else(|| panic!("{:?}", report.projects[0].targets));
    assert_eq!(
        facts.frameworks,
        [
            "edition 2021",
            "rust 1.70",
            "build script",
            "feature double (default)",
            "feature loud"
        ]
    );
    assert!(!f.root.join("Cargo.lock").exists(), "nothing was run");

    let (example, state) = run(&mut ide, "example:calc/tour");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, example));
    assert!(stdout(&ide, example).contains("tour=6"));

    let (all, state) = run(&mut ide, "check:all-features");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, all));
    let (alone, state) = run(&mut ide, "feature:calc/double");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, alone));

    // `loud` on its own does not build: the error is the feature's.
    let (loud, state) = run(&mut ide, "feature:calc/loud");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let view = ide.task_run(loud).unwrap();
    let error = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error)
        .unwrap_or_else(|| panic!("{:?}", view.problems));
    assert!(error.diagnostic.message.contains("double"), "{error:?}");
    assert_eq!(
        error.location.as_deref(),
        Some(f.root.join("calc/src/lib.rs").as_path())
    );
    // Workspace-wide `--no-default-features` still builds: `app` depends
    // on `calc` with its default features, so Cargo unifies `double` in.
    let (none, state) = run(&mut ide, "check:no-default-features");
    assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, none));
}

#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn symbol_search_answers_from_syntax_then_rust_analyzer_replaces_it() {
    use ide_core::symbols::{Confidence, SymbolScope};
    let f = fixture();
    let mut ide = ide(&f, true);
    // Before any server: the symbol index answers, approximate.
    poll_for(&mut ide, "the symbol index", |ide| {
        ide.indexing_status().is_some() && ide.indexing_idle()
    });
    ide.request_symbols("add", SymbolScope::All).unwrap();
    poll_for(&mut ide, "the index's answer", |ide| {
        ide.workspace_symbols().is_some_and(|s| !s.index_pending)
    });
    let s = ide.workspace_symbols().unwrap();
    assert_eq!(s.servers, 0);
    let add = s
        .items
        .iter()
        .find(|i| i.name == "add")
        .expect("add from syntax");
    assert_eq!(add.confidence, Confidence::Approximate);

    // rust-analyzer starts; its answer replaces the approximate row.
    let lib = ide.open_file(&f.root.join("calc/src/lib.rs")).unwrap();
    poll_for(&mut ide, "rust-analyzer", |ide| {
        matches!(
            ide.language_status(lib).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    poll_for(&mut ide, "a derived answer", |ide| {
        let settled = ide
            .workspace_symbols()
            .is_some_and(|s| s.pending == 0 && !s.index_pending);
        if settled
            && ide.workspace_symbols().is_some_and(|s| {
                s.items
                    .iter()
                    .any(|i| i.name == "add" && i.confidence == Confidence::Derived)
            })
        {
            return true;
        }
        if settled {
            std::thread::sleep(Duration::from_millis(500));
            ide.request_symbols("add", SymbolScope::All).unwrap();
        }
        false
    });
    let s = ide.workspace_symbols().unwrap();
    let in_lib: Vec<_> = s
        .items
        .iter()
        .filter(|i| i.name == "add" && i.path.ends_with("calc/src/lib.rs"))
        .collect();
    assert_eq!(in_lib.len(), 1, "one row for add: {in_lib:?}");
    assert_eq!(in_lib[0].confidence, Confidence::Derived);
    assert_eq!(in_lib[0].server, "rust-analyzer");
}

/// P4-008: the static model is partial; `cargo metadata` under the
/// execution permission gives the evaluated one (features, build scripts,
/// proc-macro crates, path references), and nothing runs while restricted.
#[test]
#[ignore = "requires cargo on PATH"]
fn cargo_metadata_evaluates_the_project_model_only_when_trusted() {
    let f = fixture();
    f.write(
        "calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\ndefault = [\"double\"]\ndouble = []\nloud = [\"double\"]\n",
    );
    f.write("calc/build.rs", "fn main() {}\n");
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"calc\", \"app\", \"mac\"]\nresolver = \"2\"\n",
    );
    f.write(
        "mac/Cargo.toml",
        "[package]\nname = \"mac\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n",
    );
    f.write("mac/src/lib.rs", "");
    let id = "sorite.rust/project#.";

    // Restricted: static facts only, marked partial; evaluation refused
    // and Cargo never runs (no target folder or lock file appears).
    let mut restricted = ide(&f, false);
    discover(&mut restricted);
    let model = restricted.project_model();
    let project = model.project(id).unwrap();
    assert_eq!(
        project.origin(),
        &ide_core::languages::project_model::FactOrigin::Partial
    );
    assert_eq!(project.facts().meta("rust.build-scripts"), Some("calc"));
    assert_eq!(project.facts().meta("rust.proc-macros"), Some("mac"));
    assert!(restricted.evaluate_project(id).is_err());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!f.root.join("Cargo.lock").exists(), "sentinel: cargo ran");
    drop(restricted);

    let mut ide = ide(&f, true);
    discover(&mut ide);
    ide.evaluate_project(id).unwrap();
    wait(
        &mut ide,
        "the evaluation",
        Duration::from_secs(120),
        |ide| {
            !matches!(
                ide.project_evaluation(id),
                ide_core::project_model::EvaluationStatus::Running { .. }
            )
        },
    );
    assert!(
        matches!(
            ide.project_evaluation(id),
            ide_core::project_model::EvaluationStatus::Ready { .. }
        ),
        "{:?}",
        ide.project_evaluation(id)
    );
    let model = ide.project_model();
    let project = model.project(id).unwrap();
    let facts = project.facts();
    assert!(project.origin().is_evaluated());
    assert_eq!(facts.meta("rust.build-scripts"), Some("calc"));
    assert_eq!(facts.meta("rust.proc-macros"), Some("mac"));
    assert_eq!(facts.meta("rust.packages"), Some("3"));
    let default = facts
        .variants
        .iter()
        .find(|v| v.name == "calc: default features")
        .unwrap();
    assert!(default.defines.contains(&"feature=\"double\"".to_owned()));
    assert!(!default.defines.contains(&"feature=\"loud\"".to_owned()));
    assert!(
        facts
            .variants
            .iter()
            .any(|v| v.name == "calc: feature loud")
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == f.root.join("calc/tests"))
    );
    // `--no-deps --offline`: nothing was built.
    assert!(
        !f.root.join("target").exists(),
        "cargo metadata built something"
    );
}

/// P4-012: rust-analyzer's call hierarchy as a tree across the two crates,
/// its type hierarchy where it advertises one (else refused by name), and
/// a definition in the standard library opening read-only.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_hierarchies_and_library_sources() {
    use ide_core::semantics::{Children, Hierarchy, SourceOrigin, TreeStatus};
    let f = fixture();
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let s: String = String::new();\n    println!(\"{}{s}\", twice(2));\n}\n\nfn twice(n: i32) -> i32 {\n    calc::add(n, n)\n}\n",
    );
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("app/src/main.rs")).unwrap();
    let lib = ide.open_file(&f.root.join("calc/src/lib.rs")).unwrap();
    poll_for(&mut ide, "the server", |ide| {
        [main, lib].iter().all(|d| {
            matches!(
                ide.language_status(*d).semantic,
                SemanticStatus::Service {
                    state: ServiceState::Running,
                    ..
                }
            )
        })
    });
    let settled = |ide: &Ide| {
        ide.hierarchy()
            .is_some_and(|t| t.status != TreeStatus::Preparing && t.loading() == 0)
    };
    // Callers of `add`: `twice` in the other crate; its caller `main` when
    // expanded. While the server indexes it may answer `content modified`
    // or with fewer callers: open the tree again until it has finished.
    caret(&mut ide, lib, 1, 8);
    let wait_settled = |ide: &mut Ide| {
        for _ in 0..100 {
            ide.poll(Instant::now());
            if settled(ide) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let mut twice = 0;
    poll_for(&mut ide, "callers of add, then of twice", |ide| {
        if ide.open_hierarchy(lib, Hierarchy::IncomingCalls).is_err() {
            return false;
        }
        wait_settled(ide);
        let tree = ide.hierarchy().unwrap().clone();
        let Some(&t) = tree
            .children(0)
            .iter()
            .find(|&&i| tree.nodes[i].name == "twice")
        else {
            return false;
        };
        twice = t;
        ide.expand_hierarchy_node(t).unwrap();
        wait_settled(ide);
        let tree = ide.hierarchy().unwrap();
        tree.children(t)
            .iter()
            .any(|&i| tree.nodes[i].name == "main")
    });
    let tree = ide.hierarchy().unwrap();
    assert_eq!(tree.nodes[twice].path, Some(f.root.join("app/src/main.rs")));
    assert_eq!(
        tree.nodes[twice].children.clone(),
        Children::Ready(tree.children(twice).to_vec())
    );
    eprintln!(
        "P4-012 rust-analyzer call hierarchy: {} nodes",
        tree.nodes.len()
    );

    match ide.open_hierarchy(lib, Hierarchy::Supertypes) {
        Ok(()) => eprintln!("P4-012 rust-analyzer advertises a type hierarchy"),
        Err(err) => {
            assert!(err.contains("type hierarchy"), "{err}");
            eprintln!("P4-012 rust-analyzer type hierarchy: {err}");
        }
    }

    // `String` is defined in the toolchain's library: read-only there.
    caret(&mut ide, main, 1, 13);
    let mut opened = None;
    poll_for(&mut ide, "the library source", |ide| {
        let _ = ide.goto_definition(main);
        for _ in 0..40 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event
                    && doc != main
                {
                    opened = Some(doc);
                }
            }
            if opened.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        opened.is_some()
    });
    let doc = opened.unwrap();
    let path = ide.document(doc).unwrap().path.clone();
    assert_eq!(
        ide.source_origin(&path),
        SourceOrigin::Dependency {
            kind: "Rust toolchain source",
            read_only: true
        },
        "{path:?}"
    );
    assert!(ide.is_read_only(doc));
    assert!(ide.save(doc).is_err());
}

/// Workspace analysis runs `cargo check` once for the Cargo workspace:
/// rustc's findings arrive with their tool and lint, are confirmed, and
/// follow the inspection settings (P4-016).
#[test]
#[ignore = "requires cargo on PATH"]
fn workspace_analysis_runs_cargo_check_with_rule_codes() {
    use ide_core::documents::Severity;
    use ide_core::inspections::Level;
    use ide_core::workspace_analysis::{AnalysisScope, UnitState};
    let f = fixture();
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let unused = 1;\n    println!(\"{}\", calc::add(2, 3));\n}\n",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    let started = ide.start_workspace_analysis(AnalysisScope::All).unwrap();
    assert!(started >= 1);
    wait(&mut ide, "the analysis", Duration::from_secs(300), |ide| {
        !ide.workspace_analysis_running()
    });
    let status = ide.workspace_analysis_status();
    assert!(
        status
            .iter()
            .all(|u| matches!(u.state, UnitState::Done { success: true, .. })),
        "{status:?}"
    );
    let page = ide.workspace_analysis_page(None, 0, 100);
    let unused = page
        .findings
        .iter()
        .find(|x| x.code.as_deref() == Some("unused_variables"))
        .unwrap_or_else(|| panic!("{page:?}"));
    assert_eq!(unused.source.as_deref(), Some("rustc"));
    assert_eq!(unused.severity, Severity::Warning);
    assert_eq!(unused.line, 2);
    assert_eq!(
        unused.certainty,
        Some(ide_core::languages::inspections::Certainty::Confirmed)
    );
    ide.set_inspection_level("rustc/unused_variables", Some(Level::Off))
        .unwrap();
    assert!(
        ide.workspace_analysis_page(None, 0, 100)
            .findings
            .iter()
            .all(|x| x.code.as_deref() != Some("unused_variables"))
    );
}

#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_structural_search_and_replace_by_meaning() {
    use ide_core::structural_search::{MatchOrigin, StructuralQuery, StructuralState};
    let f = fixture();
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let a = calc::add(1, 2);\n    let b = add(3, 4);\n    // calc::add(5, 6)\n    println!(\"{a}{b}\");\n}\n\nfn add(x: i32, y: i32) -> i32 {\n    x - y\n}\n",
    );
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("app/src/main.rs")).unwrap();
    poll_for(&mut ide, "the server", |ide| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    poll_for(&mut ide, "structural search to be offered", |ide| {
        ide.semantic_structural_available(main)
    });
    caret(&mut ide, main, 1, 4);
    // By meaning: `calc::add($a, $b)` names the library function, so the
    // local `add` (another function) and the comment are not matches.
    let search = StructuralQuery {
        language: "rust".into(),
        pattern: "calc::add($a, $b)".into(),
        replacement: None,
    };
    let mut hits = Vec::new();
    poll_for(&mut ide, "rust-analyzer's matches", |ide| {
        if ide.semantic_structural(main, &search).is_err() {
            return false;
        }
        for _ in 0..200 {
            ide.poll(Instant::now());
            if ide
                .structural_results()
                .is_some_and(|r| r.state != StructuralState::Running)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let Some(r) = ide.structural_results() else {
            return false;
        };
        if r.state != StructuralState::Done || r.hits.is_empty() {
            return false;
        }
        hits = r.hits.clone();
        true
    });
    // The same function wherever it is called, however it is named
    // (`super::add` in the library's own test), never the local `add`
    // or the comment.
    let found: Vec<(String, usize, String)> = hits
        .iter()
        .map(|h| {
            assert!(matches!(h.origin, MatchOrigin::Semantic { .. }));
            (
                h.path
                    .strip_prefix(&f.root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                h.line,
                h.text.clone(),
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("app/src/main.rs".into(), 1, "calc::add(1, 2)".into()),
            ("calc/src/lib.rs".into(), 9, "super::add(2, 3)".into()),
            ("calc/tests/math.rs".into(), 2, "calc::add(1, 1)".into()),
        ]
    );
    assert!(hits.iter().all(|h| h.replacement.is_none()));
    // A replace is proposed for review, labelled as the server's.
    let replace = StructuralQuery {
        replacement: Some("calc::add($b, $a)".into()),
        ..search
    };
    ide.semantic_structural(main, &replace).unwrap();
    let events = wait(&mut ide, "the proposal", Duration::from_secs(60), |ide| {
        ide.structural_results()
            .is_some_and(|r| r.state != StructuralState::Running)
    });
    let proposal = events
        .into_iter()
        .find_map(|e| match e {
            IdeEvent::Review(p) => Some(p),
            _ => None,
        })
        .expect("a proposal to review");
    assert_eq!(proposal.kind, ide_core::transaction::ChangeKind::Semantic);
    let edits: Vec<_> = proposal
        .changes
        .iter()
        .flat_map(|c| c.edits.iter().map(|e| e.new_text.clone()))
        .collect();
    assert_eq!(edits.len(), 3, "{edits:?}");
    assert!(edits.contains(&"calc::add(2, 1)".to_owned()), "{edits:?}");
}

/// P4-022: rust-analyzer follows the selected feature variant: code behind
/// a feature that is off is faded (its "inactive code" hint is tagged
/// unnecessary) until that feature is selected, which restarts the server
/// with it. Macro expansion comes from the same server.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_follows_the_selected_feature_variant() {
    let f = fixture();
    f.write(
        "calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nloud = []\n",
    );
    f.write(
        "calc/src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(feature = \"loud\")]\npub fn shout(a: i32) -> i32 {\n    a * 10\n}\n\npub fn show() -> String {\n    format!(\"{}\", add(1, 2))\n}\n\n#[cfg(not(feature = \"loud\"))]\npub fn quiet() {}\n",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    let lib = ide.open_file(&f.root.join("calc/src/lib.rs")).unwrap();
    // Line 5 holds `shout` (inactive while `loud` is off), line 14
    // `quiet` (inactive while it is on).
    let inactive_on = |ide: &Ide, line: usize| {
        let doc = ide.document(lib).unwrap();
        let span = doc.text.line_to_char(line)..doc.text.line_to_char(line + 1);
        doc.diagnostics
            .iter()
            .any(|d| d.unnecessary && d.range.start < span.end && d.range.end > span.start)
    };
    let shout_inactive = |ide: &Ide| inactive_on(ide, 5);
    poll_for(&mut ide, "inactive code", |ide| shout_inactive(ide));
    assert!(!inactive_on(&ide, 14));
    let faded = ide
        .decorations(lib, 0..12)
        .into_iter()
        .any(|d| d.kind == ide_core::decorations::DecorationKind::Inactive);
    assert!(faded, "the inactive function is faded");

    // Macro expansion: `format!` on line 10.
    let at = caret(&mut ide, lib, 10, 6);
    assert!(at > 0);
    assert!(ide.server_extension_available(lib, ide_core::commands::ids::EXPAND_MACRO));
    // Asked again every few seconds while rust-analyzer still indexes
    // (each request replaces the one before).
    let mut asked = Instant::now() - Duration::from_secs(10);
    let mut notices = Vec::new();
    poll_for(&mut ide, "macro expansion", |ide| {
        if asked.elapsed() > Duration::from_secs(5) {
            ide.expand_macro(lib).unwrap();
            asked = Instant::now();
        }
        notices.extend(ide.poll(Instant::now()));
        ide.hover()
            .is_some_and(|h| h.text.contains("Expansion of `format!`"))
    });
    let hover = ide.hover().unwrap().text.clone();
    assert!(
        hover.contains("```rust") && hover.contains("format_args!"),
        "{hover}"
    );
    assert!(!hover.contains("format!!"), "{hover}");
    ide.clear_hover();

    // Variants come from `cargo metadata` (evaluation, with consent).
    discover(&mut ide);
    let id = ide.projects_of(&f.root.join("calc/src/lib.rs")).remove(0);
    let id = id.as_str();
    ide.evaluate_project(id).unwrap();
    wait(
        &mut ide,
        "the evaluation",
        Duration::from_secs(120),
        |ide| {
            matches!(
                ide.project_evaluation(id),
                ide_core::project_model::EvaluationStatus::Ready { .. }
            )
        },
    );
    let before = ide.service_statuses()[0].pid;
    ide.set_project_setting(id, "project.variant", Some("calc: feature loud"))
        .unwrap();
    assert!(ide.semantic_context(id).applied, "rust-analyzer honours it");
    poll_for(&mut ide, "the restart with `loud`", |ide| {
        let restarted = ide
            .service_statuses()
            .iter()
            .any(|s| s.pid.is_some() && s.pid != before);
        restarted && inactive_on(ide, 14)
    });
    assert!(
        !shout_inactive(&ide),
        "`loud` is selected, so `shout` is compiled"
    );
}

/// P4-023 postfix completion where the provider offers it: rust-analyzer's
/// `.if` item replaces the receiver and the suffix (an additional edit and
/// the item's own edit) as one change.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_postfix_completion_rewrites_the_receiver() {
    let f = fixture();
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let ready = true;\n    ready.if\n}\n",
    );
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("app/src/main.rs")).unwrap();
    poll_for(&mut ide, "server", |ide| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    caret(&mut ide, main, 2, 12);
    poll_for(&mut ide, "postfix completion", |ide| {
        let ready = ide.completion().is_some_and(|c| !c.loading);
        if !ready {
            let _ = ide.request_completion(main, CompletionTrigger::Invoked);
            for _ in 0..20 {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let found = ide
            .completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label == "if"));
        if !found && ready {
            ide.completion_close();
        }
        found
    });
    let view = ide.completion().unwrap();
    let at = view.entries.iter().position(|e| e.label == "if").unwrap();
    ide.completion_select(at as isize - view.selected as isize);
    // The item is inserted once its details are resolved, which may
    // still be on the way.
    ide.completion_accept().unwrap();
    poll_for(&mut ide, "the accepted item", |ide| {
        ide.completion().is_none()
    });
    let text = ide.document(main).unwrap().text.text();
    assert!(text.contains("    if ready {"), "{text}");
    assert!(!text.contains("ready.if"), "{text}");
}

/// P4-034B, found by using Sorite on its own crates: another program (an
/// agent) renames a function on disk, and the waiting question must not be
/// answered "No problems." before `cargo check` has seen it. No editor has
/// any of the files open.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_and_cargo_check_answer_for_files_changed_by_an_agent() {
    use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
    use serde_json::{Value, json};
    let f = fixture();
    let mut ide = ide(&f, true);
    ide.set_workspace_sharing(true).unwrap();
    let cx = CallContext::new(
        Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    );
    let ask = |ide: &mut Ide, tool: &str, args: Value| -> String {
        let ticket = ide.call_capability(&cx, tool, args).unwrap();
        let mut answer = None;
        poll_for(ide, tool, |ide| {
            answer = ide.poll_capability(ticket);
            answer.is_some()
        });
        answer.unwrap().unwrap().content
    };
    let lib = json!({"path": "calc/src/lib.rs", "wait": true});
    let main = json!({"path": "app/src/main.rs", "wait": true});
    let mut open = ask(&mut ide, "sorite.open_for_analysis", lib.clone());
    for _ in 0..5 {
        if open.contains("is ready") {
            break;
        }
        open = ask(&mut ide, "sorite.open_for_analysis", lib.clone());
    }
    assert!(open.contains("rust-analyzer is ready"), "{open}");
    ask(&mut ide, "sorite.open_for_analysis", main.clone());
    assert_eq!(
        ask(&mut ide, "sorite.diagnostics", main.clone()),
        "No problems."
    );

    f.write(
        "calc/src/lib.rs",
        &CALC_LIB.replace("pub fn add(", "pub fn plus("),
    );
    ask(&mut ide, "sorite.diagnostics", lib);
    let broken = ask(&mut ide, "sorite.diagnostics", main.clone());
    assert!(
        broken.contains("add") && broken.contains("Error"),
        "{broken}"
    );
    f.write(
        "app/src/main.rs",
        "fn main() {\n    println!(\"sum={}\", calc::plus(2, 3));\n}\n",
    );
    assert_eq!(ask(&mut ide, "sorite.diagnostics", main), "No problems.");
    assert_eq!(ide.editor_documents().count(), 0);
}

/// A Rust compiler chosen for a project builds it and answers for
/// rust-analyzer, whose standard library then is that toolchain's (P4-037).
#[test]
#[ignore = "requires rustup with two toolchains, each with rust-src, and rust-analyzer"]
fn a_chosen_rust_compiler_reaches_builds_and_rust_analyzer() {
    // `cargo test` makes its own toolchain's libraries load first, and a
    // compiler takes its sysroot from them. Sorite is not started so.
    let loader = ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"];
    if loader.iter().any(|v| std::env::var_os(v).is_some()) {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["a_chosen_rust_compiler_reaches", "--ignored", "--nocapture"]);
        for variable in loader {
            again.env_remove(variable);
        }
        assert!(again.status().unwrap().success());
        return;
    }
    let f = fixture();
    f.write(
        "app/build.rs",
        "fn main() {\n    let rustc = std::env::var(\"RUSTC\").unwrap();\n    let out = std::process::Command::new(rustc).args([\"--print\", \"sysroot\"]).output().unwrap();\n    println!(\"cargo:rustc-env=BUILT_BY={}\", String::from_utf8(out.stdout).unwrap().trim());\n}\n",
    );
    f.write(
        "app/src/main.rs",
        "fn main() {\n    let name = String::new();\n    println!(\"built by {}{name}\", env!(\"BUILT_BY\"));\n}\n",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    wait(&mut ide, "the toolchains", Duration::from_secs(60), |ide| {
        ide.toolchains()
            .is_some_and(|s| !s.of("rustc").is_empty() && !ide.toolchains_discovering())
    });
    let compilers: Vec<PathBuf> = ide
        .toolchains()
        .unwrap()
        .of("rustc")
        .iter()
        .map(|i| i.executable.clone())
        .filter(|p| p.components().any(|c| c.as_os_str() == "toolchains"))
        .collect();
    assert!(compilers.len() > 1, "two toolchains: {compilers:?}");
    let main = ide.open_file(&f.root.join("app/src/main.rs")).unwrap();
    for rustc in compilers[..2].iter().rev() {
        // The build wrote Cargo.lock, which is read again. Toolchains of
        // one version would reuse each other's output.
        discover(&mut ide);
        let _ = fs::remove_dir_all(f.root.join("target"));
        ide.select_project_tool("sorite.rust/project#.", "rustc", Some(rustc))
            .unwrap();
        let home = rustc.parent().unwrap().parent().unwrap();
        let (id, state) = run(&mut ide, "run:app/app");
        assert!(succeeded(&state), "{state:?}\n{}", stdout(&ide, id));
        let text = stdout(&ide, id);
        assert!(
            text.contains(&format!("built by {}", home.display())),
            "{home:?}: {text}"
        );
        caret(&mut ide, main, 1, 17);
        let mut library = None;
        poll_for(&mut ide, "the library source", |ide| {
            let _ = ide.goto_definition(main);
            for _ in 0..40 {
                for event in ide.poll(Instant::now()) {
                    if let IdeEvent::Navigate(doc) = event
                        && doc != main
                    {
                        library = ide.document(doc).map(|d| d.path.clone());
                    }
                }
                if library.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            library.is_some()
        });
        let library = library.unwrap();
        eprintln!("{home:?}: {library:?}");
        assert!(library.starts_with(home), "{home:?}: {library:?}");
    }
}

/// The modes of the language servers in an order that differs from run to
/// run (printed, to repeat it).
fn modes_in_any_order() -> Vec<&'static str> {
    let mut modes = vec!["economy", "adaptive", "full"];
    let seed = std::process::id() as usize;
    let first = modes.remove(seed % 3);
    modes.insert(seed / 3 % 3, first);
    println!("modes: {modes:?}");
    modes
}

fn use_mode(ide: &mut Ide, mode: &str) {
    ide.set_setting(
        "language_servers.mode",
        &ide_core::settings_catalogue::SettingScope::Application,
        serde_json::Value::from(mode),
    )
    .unwrap();
}

/// Every use of the name at the caret once the server answers in full, as
/// file, line and column.
fn uses(ide: &mut Ide, doc: DocumentId, root: &Path) -> Vec<(String, u32, u32)> {
    poll_for(ide, "the uses", |ide| {
        let _ = ide.find_references(doc);
        let until = Instant::now() + Duration::from_secs(5);
        while ide.locations().is_none_or(|l| l.searching > 0) && Instant::now() < until {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        ide.locations()
            .is_some_and(|l| l.searching == 0 && !l.items.is_empty() && l.partial.is_empty())
    });
    let mut found: Vec<_> = ide
        .locations()
        .unwrap()
        .items
        .iter()
        .map(|i| {
            let file = i.path.strip_prefix(root).unwrap();
            let file = file.to_string_lossy().replace('\\', "/");
            (file, i.position.line, i.position.character)
        })
        .collect();
    found.sort();
    found
}

/// P4E-072: a mode changes when rust-analyzer works, never its answer.
#[test]
#[ignore = "requires cargo and rust-analyzer on PATH"]
fn rust_analyzer_finds_the_same_uses_in_every_mode() {
    for mode in modes_in_any_order() {
        let f = fixture();
        let mut ide = ide(&f, true);
        use_mode(&mut ide, mode);
        discover(&mut ide);
        let lib = ide.open_file(&f.root.join("calc/src/lib.rs")).unwrap();
        caret(&mut ide, lib, 1, 8);
        let at = |file: &str, line, column| (file.to_owned(), line, column);
        assert_eq!(
            uses(&mut ide, lib, &f.root),
            [
                at("app/src/main.rs", 1, 29),
                at("calc/src/lib.rs", 1, 7),
                at("calc/src/lib.rs", 9, 26),
                at("calc/tests/math.rs", 2, 21),
            ],
            "{mode}"
        );
    }
}
