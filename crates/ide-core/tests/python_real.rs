//! The Python vertical slice against a real interpreter and Pyright:
//! static discovery, a virtual environment chosen by the user (made by the
//! test itself, never committed or created by Sorite), tasks run with that
//! interpreter (module, pytest with JUnit results, unittest), a missing
//! test runner, untrusted folders, and Pyright's diagnostics, hover,
//! completion and definition with the chosen interpreter.
//!
//! The tests need `python3` (with the `venv` module and pytest installed
//! for that interpreter) on PATH; the language-server test also needs
//! `pyright-langserver`. They are opt-in:
//! `cargo test -p ide-core --test python_real -- --ignored`. CI runs them
//! in the real-toolchains job.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::provider::{OutputStream, TargetKind, TaskSeverity, TestOutcome};
use ide_core::tasks::{RunId, RunState, TaskId};
use ide_core::text::{Selection, TextPosition};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

const PYPROJECT: &str = "[project]
name = \"shop\"
version = \"1.0\"
requires-python = \">=3.10\"
";

const PRICING: &str = "def with_vat(net: float) -> float:
    \"\"\"Adds 20% VAT to a net price.\"\"\"
    return net * 1.2
";

/// `envmarker` exists only in the test's virtual environment, so the
/// program (and Pyright) can tell which interpreter is in use.
const MAIN: &str = "import envmarker
from shop import pricing

print(f\"total={pricing.with_vat(10):.1f} env={envmarker.NAME}\")
";

fn tests_module(expected: &str) -> String {
    format!(
        "import unittest

from shop.pricing import with_vat


class PricingTests(unittest.TestCase):
    def test_adds_vat(self):
        self.assertEqual(round(with_vat(10), 1), {expected})

    @unittest.skip(\"later\")
    def test_later(self):
        pass
"
    )
}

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

/// A `src`-layout package `shop` with a `__main__`, and a tests folder.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir_all(&root).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    };
    f.write("pyproject.toml", PYPROJECT);
    f.write("src/shop/__init__.py", "");
    f.write("src/shop/pricing.py", PRICING);
    f.write("src/shop/__main__.py", MAIN);
    f.write("tests/test_pricing.py", &tests_module("12.0"));
    f
}

fn python3() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// Explicit test setup: `python3 -m venv` (seeing the base interpreter's
/// packages when `system` is set, which is where pytest is), plus the
/// `envmarker` module in the environment's own site-packages.
fn make_venv(f: &Fixture, name: &str, system: bool) -> PathBuf {
    make_venv_with(python3(), f, name, system)
}

/// [`make_venv`] with the Python program `base`.
fn make_venv_with(base: &str, f: &Fixture, name: &str, system: bool) -> PathBuf {
    let venv = f.root.join(name);
    let mut command = Command::new(base);
    command.args(["-m", "venv", "--without-pip"]);
    if system {
        command.arg("--system-site-packages");
    }
    let status = command.arg(&venv).status().unwrap();
    assert!(status.success(), "{base} -m venv failed");
    let python = venv_python(&venv);
    let site = Command::new(&python)
        .args([
            "-c",
            "import sysconfig; print(sysconfig.get_paths()['purelib'])",
        ])
        .output()
        .unwrap();
    let site = PathBuf::from(String::from_utf8(site.stdout).unwrap().trim());
    fs::write(site.join("envmarker.py"), format!("NAME = {name:?}\n")).unwrap();
    python
}

fn ide(f: &Fixture, trusted: bool) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide.request_projects().unwrap();
    wait(
        &mut ide,
        "project discovery",
        Duration::from_secs(30),
        |ide| matches!(ide.projects(), ProjectsState::Ready(_)),
    );
    ide
}

const PROJECT: &str = "sorite.python/project#.";

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&Ide) -> bool) {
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
    wait(ide, suffix, Duration::from_secs(120), |ide| {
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

#[test]
#[ignore = "requires python3 with venv and pytest on PATH"]
fn the_chosen_interpreter_runs_the_package_and_its_tests() {
    let f = fixture();
    let python = make_venv(&f, ".venv", true);
    let mut ide = ide(&f, true);
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let project = report
        .projects
        .iter()
        .find(|p| p.id == PROJECT)
        .unwrap_or_else(|| panic!("{:?}", report.projects));
    let shape: Vec<(TargetKind, &str)> = project
        .targets
        .iter()
        .map(|t| (t.kind, t.name.as_str()))
        .collect();
    assert_eq!(
        shape,
        [
            (TargetKind::Package, "shop"),
            (TargetKind::Binary, "shop"),
            (TargetKind::Test, "tests"),
        ]
    );

    // An environment that lacks `envmarker` is chosen: it runs, although
    // the project's own one has the module, and the traceback becomes a
    // problem at the import.
    let bare = make_venv(&f, "bare-env", false);
    let marker = Command::new(&bare)
        .args(["-c", "import envmarker; print(envmarker.__file__)"])
        .output()
        .unwrap();
    fs::remove_file(String::from_utf8(marker.stdout).unwrap().trim()).unwrap();
    let _ = fs::remove_dir_all(bare.parent().unwrap().join("__pycache__"));
    ide.select_toolchain(PROJECT, Some(&bare)).unwrap();
    let (first, state) = run(&mut ide, "run:shop");
    assert!(failed(&state), "{state:?}\n{}", output(&ide, first));
    let view = ide.task_run(first).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error)
        .unwrap_or_else(|| panic!("{:?}\n{}", view.problems, output(&ide, first)));
    assert!(
        problem.diagnostic.message.contains("envmarker"),
        "{problem:?}"
    );
    assert_eq!(problem.diagnostic.line, 1);
    assert_eq!(
        problem.location.as_deref(),
        Some(f.root.join("src/shop/__main__.py").as_path())
    );

    // The environment is offered without running it, then chosen.
    let candidates = ide.toolchain_candidates(PROJECT);
    let offered = candidates
        .iter()
        .find(|c| c.path == python)
        .unwrap_or_else(|| panic!("{candidates:?}"));
    assert!(offered.label.starts_with(".venv (Python 3."), "{offered:?}");
    assert!(offered.problem.is_none());
    ide.select_toolchain(PROJECT, Some(&python)).unwrap();

    let (main, state) = run(&mut ide, "run:shop");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, main));
    assert!(
        output(&ide, main).contains("total=12.0 env=.venv"),
        "{}",
        output(&ide, main)
    );

    let (pytest, state) = run(&mut ide, "test:pytest");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, pytest));
    assert_eq!(
        results(&ide, pytest),
        [
            (
                "tests.test_pricing.PricingTests.test_adds_vat".into(),
                TestOutcome::Passed
            ),
            (
                "tests.test_pricing.PricingTests.test_later".into(),
                TestOutcome::Skipped
            ),
        ]
    );

    let (unittest, state) = run(&mut ide, "test:unittest");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, unittest));
    assert_eq!(
        results(&ide, unittest),
        [
            (
                "test_pricing.PricingTests.test_adds_vat".into(),
                TestOutcome::Passed
            ),
            (
                "test_pricing.PricingTests.test_later".into(),
                TestOutcome::Skipped
            ),
        ]
    );

    // A failing test, through both runners.
    f.write("tests/test_pricing.py", &tests_module("13.0"));
    for runner in ["test:pytest", "test:unittest"] {
        let (run_id, state) = run(&mut ide, runner);
        assert!(failed(&state), "{runner}: {state:?}");
        let view = ide.task_run(run_id).unwrap();
        let failure = view
            .tests
            .iter()
            .find(|t| t.result.outcome == TestOutcome::Failed)
            .unwrap_or_else(|| panic!("{runner}: {:?}\n{}", view.tests, output(&ide, run_id)));
        assert!(
            failure
                .result
                .name
                .ends_with("test_pricing.PricingTests.test_adds_vat"),
            "{runner}: {failure:?}"
        );
        assert!(
            failure
                .result
                .message
                .as_deref()
                .is_some_and(|m| m.contains("13.0")),
            "{runner}: {failure:?}"
        );
        assert_eq!(
            failure
                .location
                .as_deref()
                .map(|p| p.ends_with("tests/test_pricing.py")),
            Some(true),
            "{runner}: {failure:?}"
        );
        assert_eq!(
            failure.result.location.as_ref().map(|(_, line)| *line),
            Some(8),
            "{runner}: {failure:?}"
        );
    }
    // Nothing was written into the project by running it.
    assert!(!f.root.join(".pytest_cache").exists());
    assert!(!f.root.join("src/shop/__pycache__").exists());
}

#[test]
#[ignore = "requires python3 with venv on PATH"]
fn a_missing_runner_and_untrusted_folders_get_guidance_and_never_run() {
    let f = fixture();
    // No access to the base interpreter's packages: pytest is missing.
    let python = make_venv(&f, "venv", false);

    let mut ide = ide(&f, false);
    ide.select_toolchain(PROJECT, Some(&python)).unwrap();
    let pytest = task(&ide, "test:pytest");
    let err = ide.run_task(&pytest).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");
    assert!(ide.task_runs().is_empty());

    ide.set_workspace_trust(true).unwrap();
    let (run_id, state) = run(&mut ide, "test:pytest");
    assert!(failed(&state), "{state:?}");
    let view = ide.task_run(run_id).unwrap();
    assert!(view.tests.is_empty(), "no results are invented");
    assert!(
        view.problems
            .iter()
            .any(|p| p.diagnostic.message.contains("pytest is not installed")
                && p.diagnostic.message.contains("never installs")),
        "{:?}\n{}",
        view.problems,
        output(&ide, run_id)
    );
    // Nothing was installed into the environment.
    assert!(
        !Command::new(&python)
            .args(["-c", "import pytest"])
            .status()
            .unwrap()
            .success()
    );
    // The debug plan names debugpy as missing instead of installing it.
    let err = ide
        .debug_launch_plan_for_program(PROJECT, &f.root.join("src/shop/__main__.py"), Vec::new())
        .unwrap_err();
    assert!(err.contains("debugpy is not installed"), "{err}");
}

fn poll_for(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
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

#[test]
#[ignore = "requires python3 with venv and pyright-langserver on PATH"]
fn pyright_follows_the_chosen_interpreter() {
    let f = fixture();
    f.write(
        "src/shop/__main__.py",
        "import envmarker\nfrom shop import pricing\n\ntotal: int = \"text\"\npricing.\nprint(pricing.with_vat(10), envmarker.NAME)\n",
    );
    // A folder no convention names, so it is used only once chosen.
    let python = make_venv(&f, "tools-env", true);
    let mut ide = ide(&f, true);
    let main = ide.open_file(&f.root.join("src/shop/__main__.py")).unwrap();
    let pricing = ide.open_file(&f.root.join("src/shop/pricing.py")).unwrap();
    poll_for(&mut ide, "the server", |ide| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(main).semantic
        {
            panic!("pyright failed to start: {message}");
        }
        [main, pricing].iter().all(|d| {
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

    // Diagnostics: the type error, and `envmarker` unresolved with the
    // interpreter on PATH.
    poll_for(&mut ide, "diagnostics", |ide| {
        !diagnostics_on(ide, main, 3).is_empty() && !diagnostics_on(ide, main, 0).is_empty()
    });
    assert!(
        diagnostics_on(&ide, main, 0)
            .iter()
            .any(|m| m.contains("envmarker")),
        "{:?}",
        diagnostics_on(&ide, main, 0)
    );

    // Choosing the environment restarts Pyright with it: the import
    // resolves.
    let spawned = ide.services_spawned();
    ide.select_toolchain(PROJECT, Some(&python)).unwrap();
    poll_for(&mut ide, "the import to resolve", |ide| {
        ide.services_spawned() > spawned
            && matches!(
                ide.language_status(main).semantic,
                SemanticStatus::Service {
                    state: ServiceState::Running,
                    ..
                }
            )
            && diagnostics_on(ide, main, 0).is_empty()
            && !diagnostics_on(ide, main, 3).is_empty()
    });

    let at = caret(&mut ide, main, 5, 16);
    poll_for(&mut ide, "hover", |ide| {
        let _ = ide.request_hover(main, at);
        for _ in 0..20 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hover().is_some_and(|h| h.text.contains("Adds 20% VAT"))
    });

    caret(&mut ide, main, 4, 8);
    poll_for(&mut ide, "completion", |ide| {
        let _ = ide.request_completion(main, CompletionTrigger::Invoked);
        for _ in 0..20 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label == "with_vat"))
    });
    ide.completion_close();

    caret(&mut ide, main, 5, 16);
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
        navigated == Some(pricing)
            && ide
                .caret_display(pricing)
                .is_some_and(|(line, _)| line == 1)
    });
}

/// Removes the Poetry environments of a project folder when dropped.
struct PoetryEnvs(PathBuf);

impl Drop for PoetryEnvs {
    fn drop(&mut self) {
        let _ = Command::new("poetry")
            .args(["env", "remove", "--all"])
            .current_dir(&self.0)
            .status();
    }
}

#[test]
#[ignore = "requires python3 and poetry on PATH"]
fn a_poetry_environment_outside_the_project_is_offered_and_used() {
    let f = fixture();
    f.write(
        "pyproject.toml",
        &format!("{PYPROJECT}\n[tool.poetry]\npackage-mode = false\n"),
    );
    f.write("poetry.lock", "");
    let _cleanup = PoetryEnvs(f.root.clone());
    // Explicit test setup: Poetry creates the environment in its cache.
    let created = Command::new("poetry")
        .args(["env", "use", python3()])
        .current_dir(&f.root)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    let path = Command::new("poetry")
        .args(["env", "info", "--path"])
        .current_dir(&f.root)
        .output()
        .unwrap();
    let venv = PathBuf::from(String::from_utf8(path.stdout).unwrap().trim());
    assert!(!venv.starts_with(&f.root), "outside the project: {venv:?}");
    let python = venv_python(&venv);
    let site = Command::new(&python)
        .args([
            "-c",
            "import sysconfig; print(sysconfig.get_paths()['purelib'])",
        ])
        .output()
        .unwrap();
    let site = PathBuf::from(String::from_utf8(site.stdout).unwrap().trim());
    fs::write(site.join("envmarker.py"), "NAME = 'poetry'\n").unwrap();

    let mut ide = ide(&f, true);
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let facts = &report.projects[0].targets[0];
    assert_eq!(facts.kind, TargetKind::Package);
    assert_eq!(
        facts.frameworks,
        ["python>=3.10", "version 1.0", "lock poetry.lock"]
    );
    // Offered by its computed name, without running Poetry or Python.
    let candidates = ide.toolchain_candidates(PROJECT);
    let offered = candidates
        .iter()
        .find(|c| c.path == python)
        .unwrap_or_else(|| panic!("{python:?} in {candidates:?}"));
    let folder = venv.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        offered
            .label
            .starts_with(&format!("Poetry {folder} (Python 3.")),
        "{offered:?}"
    );
    ide.select_toolchain(PROJECT, Some(&python)).unwrap();
    let (main, state) = run(&mut ide, "run:shop");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, main));
    assert!(
        output(&ide, main).contains("total=12.0 env=poetry"),
        "{}",
        output(&ide, main)
    );
}

#[test]
#[ignore = "requires pyright-langserver on PATH"]
fn symbol_search_answers_from_syntax_then_pyright_replaces_it() {
    use ide_core::symbols::{Confidence, SymbolScope};
    let f = fixture();
    let mut ide = ide(&f, true);
    poll_for(&mut ide, "the symbol index", |ide| {
        ide.indexing_status().is_some() && ide.indexing_idle()
    });
    ide.request_symbols("with_vat", SymbolScope::All).unwrap();
    poll_for(&mut ide, "the index's answer", |ide| {
        ide.workspace_symbols().is_some_and(|s| !s.index_pending)
    });
    let s = ide.workspace_symbols().unwrap();
    let found = s
        .items
        .iter()
        .find(|i| i.name == "with_vat")
        .expect("with_vat from syntax");
    assert_eq!(found.confidence, Confidence::Approximate);

    let doc = ide.open_file(&f.root.join("src/shop/pricing.py")).unwrap();
    poll_for(&mut ide, "the server", |ide| {
        matches!(
            ide.language_status(doc).semantic,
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
                    .any(|i| i.name == "with_vat" && i.confidence == Confidence::Derived)
            })
        {
            return true;
        }
        if settled {
            std::thread::sleep(Duration::from_millis(500));
            ide.request_symbols("with_vat", SymbolScope::All).unwrap();
        }
        false
    });
    let s = ide.workspace_symbols().unwrap();
    let rows: Vec<_> = s
        .items
        .iter()
        .filter(|i| i.name == "with_vat" && i.path.ends_with("src/shop/pricing.py"))
        .collect();
    assert_eq!(rows.len(), 1, "one row: {rows:?}");
    assert_eq!(rows[0].confidence, Confidence::Derived);
}

#[test]
#[ignore = "requires python3 with venv on PATH"]
fn the_environment_evaluates_the_project_model_only_when_trusted() {
    let f = fixture();
    f.write("plugins/src/shop_plugins/__init__.py", "");
    let python = make_venv(&f, ".venv", false);
    let site = Command::new(&python)
        .args([
            "-c",
            "import sysconfig; print(sysconfig.get_paths()['purelib'])",
        ])
        .output()
        .unwrap();
    let site = PathBuf::from(String::from_utf8(site.stdout).unwrap().trim());
    // An editable install's root, and a sentinel that records each run of
    // the environment's interpreter (a `.pth` import line).
    let sentinel = f.config.with_file_name("python-ran");
    fs::write(
        site.join("_editable_plugins.pth"),
        format!(
            "{}\nimport pathlib; pathlib.Path({:?}).touch()\n",
            f.root.join("plugins/src").display(),
            sentinel.display().to_string()
        ),
    )
    .unwrap();

    let mut restricted = ide(&f, false);
    let model = restricted.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    assert_eq!(
        facts.origin,
        ide_core::languages::project_model::FactOrigin::Static
    );
    assert!(
        facts.variants.iter().any(|v| v.name == ".venv"),
        "{:?}",
        facts.variants
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == f.root.join("src"))
    );
    assert!(restricted.project_evaluation_consent(PROJECT).is_some());
    assert!(restricted.evaluate_project(PROJECT).is_err());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !sentinel.exists(),
        "sentinel: Python ran in a restricted folder"
    );
    drop(restricted);

    let mut ide = ide(&f, true);
    ide.evaluate_project(PROJECT).unwrap();
    wait(
        &mut ide,
        "the Python evaluation",
        Duration::from_secs(60),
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
    assert!(
        sentinel.exists(),
        "the environment's interpreter did not run"
    );
    let model = ide.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    assert!(matches!(
        facts.origin,
        ide_core::languages::project_model::FactOrigin::Evaluated(_)
    ));
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == f.root.join("plugins/src")),
        "{:?}",
        facts.source_sets
    );
    assert!(
        !facts
            .source_sets
            .iter()
            .any(|s| s.path.starts_with(f.root.join(".venv")))
    );
    assert!(facts.metadata.iter().any(|(k, _)| k == "python.version"));
    let venv = facts.variants.iter().find(|v| v.name == ".venv").unwrap();
    assert!(
        venv.defines.iter().any(|d| d.starts_with("python=3.")),
        "{:?}",
        venv.defines
    );
}

/// Two environments, of different Python versions where this machine has
/// two (P4-037): running, the evaluated model and the project's `python` on
/// PATH all move to the chosen one, what the other answered goes out of
/// date, and an environment that is gone is asked about, never replaced.
#[test]
#[ignore = "requires python3 with venv on PATH"]
fn another_environment_reaches_every_part_and_a_missing_one_is_not_replaced() {
    use ide_core::ToolchainReach;
    use ide_core::project_model::{EvaluationStatus, evaluation::Cause};
    let f = fixture();
    f.write(
        "src/shop/__main__.py",
        "import shutil, sys, envmarker\nprint('env=' + envmarker.NAME, 'version=%d.%d' % sys.version_info[:2])\nprint('path=' + str(shutil.which('python')))\n",
    );
    let own = make_venv(&f, ".venv", false);
    let version = |python: &Path| {
        let out = Command::new(python)
            .args(["-c", "import sys; print('%d.%d' % sys.version_info[:2])"])
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let base = version(&own).unwrap();
    let second = (10..20)
        .map(|minor| format!("3.{minor}"))
        .filter(|v| *v != base)
        .map(|v| format!("python{v}"))
        .find(|p| {
            Command::new(p)
                .args(["-c", "import venv"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .unwrap_or_else(|| python3().to_owned());
    println!("environments: {base} and {second}");
    let other = make_venv_with(&second, &f, "other-env", false);
    let other_version = version(&other).unwrap();

    let mut ide = ide(&f, true);
    let evaluate = |ide: &mut Ide| {
        ide.evaluate_project(PROJECT).unwrap();
        wait(ide, "the evaluation", Duration::from_secs(60), |ide| {
            !matches!(
                ide.project_evaluation(PROJECT),
                EvaluationStatus::Running { .. }
            )
        });
        let model = ide.project_model();
        let facts = model.project(PROJECT).unwrap().facts();
        facts
            .metadata
            .iter()
            .find(|(k, _)| k == "python.version")
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("{:?}", ide.project_evaluation(PROJECT)))
    };
    let check_run = |ide: &mut Ide, name: &str, version: &str, python: &Path| {
        let (id, state) = run(ide, "run:shop");
        let text = output(ide, id);
        assert!(succeeded(&state), "{state:?}\n{text}");
        assert!(
            text.contains(&format!("env={name} version={version}")),
            "{text}"
        );
        // Programs the project starts find the same Python.
        let folder = python.parent().unwrap().display().to_string();
        assert!(text.contains(&format!("path={folder}")), "{text}");
    };

    // Nothing chosen: the project's own environment, everywhere.
    assert_eq!(ide.selected_toolchain(PROJECT), None);
    assert_eq!(ide.default_toolchain(PROJECT).as_deref(), Some(&*own));
    check_run(&mut ide, ".venv", &base, &own);
    assert!(evaluate(&mut ide).starts_with(&base));
    let used = ide.toolchain_use(PROJECT).unwrap();
    assert!(!used.chosen);
    assert_eq!(used.model, ToolchainReach::Verified, "{used:?}");

    // The other one: the old answer is out of date at once.
    ide.select_toolchain(PROJECT, Some(&other)).unwrap();
    assert_eq!(
        ide.project_evaluation(PROJECT),
        EvaluationStatus::Stale {
            cause: Cause::Toolchain
        }
    );
    let used = ide.toolchain_use(PROJECT).unwrap();
    assert!(used.chosen);
    assert_eq!(used.path, other);
    assert_eq!(used.model, ToolchainReach::Outdated);
    check_run(&mut ide, "other-env", &other_version, &other);
    assert!(evaluate(&mut ide).starts_with(&other_version));
    assert_eq!(
        ide.toolchain_use(PROJECT).unwrap().model,
        ToolchainReach::Verified
    );

    // It is moved away: every start asks for another one. The project's
    // own environment is healthy and still not used behind one's back.
    fs::rename(f.root.join("other-env"), f.root.join("moved-env")).unwrap();
    let task = task(&ide, "run:shop");
    let err = ide.run_task(&task).unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    let err = ide.evaluate_project(PROJECT).unwrap_err();
    assert!(err.contains("no longer exists"), "{err}");
    let used = ide.toolchain_use(PROJECT).unwrap();
    assert!(used.problem.is_some());
    assert_eq!(ide.selected_toolchain(PROJECT), Some(&*other));

    // Trust taken away: neither environment runs.
    ide.select_toolchain(PROJECT, None).unwrap();
    ide.set_workspace_trust(false).unwrap();
    assert!(ide.run_task(&task).is_err());
    assert!(ide.evaluate_project(PROJECT).is_err());
}

/// P4-012: Pyright's call hierarchy as a tree, its type hierarchy refused
/// by name when not advertised, and source/test pairs by name.
#[test]
#[ignore = "requires pyright-langserver on PATH"]
fn pyright_call_hierarchy_and_test_pairs() {
    use ide_core::semantics::{Hierarchy, TreeStatus};
    let f = fixture();
    let mut ide = ide(&f, true);
    let doc = ide.open_file(&f.root.join("src/shop/pricing.py")).unwrap();
    poll_for(&mut ide, "the server", |ide| {
        matches!(
            ide.language_status(doc).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    caret(&mut ide, doc, 0, 6);
    let settled = |ide: &Ide| {
        ide.hierarchy()
            .is_some_and(|t| t.status != TreeStatus::Preparing && t.loading() == 0)
    };
    poll_for(&mut ide, "callers of with_vat", |ide| {
        if ide.open_hierarchy(doc, Hierarchy::IncomingCalls).is_err() {
            return false;
        }
        for _ in 0..100 {
            ide.poll(Instant::now());
            if settled(ide) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hierarchy().is_some_and(|t| {
            t.children(0)
                .iter()
                .any(|&i| t.nodes[i].name == "test_adds_vat")
        })
    });
    let tree = ide.hierarchy().unwrap();
    assert_eq!(tree.nodes[0].name, "with_vat");
    eprintln!(
        "P4-012 pyright callers: {:?}",
        tree.children(0)
            .iter()
            .map(|&i| tree.nodes[i].name.as_str())
            .collect::<Vec<_>>()
    );
    match ide.open_hierarchy(doc, Hierarchy::Subtypes) {
        Ok(()) => eprintln!("P4-012 pyright advertises a type hierarchy"),
        Err(err) => {
            assert!(err.contains("type hierarchy"), "{err}");
            eprintln!("P4-012 pyright type hierarchy: {err}");
        }
    }

    // pricing.py -> tests/test_pricing.py, and back.
    let tests = f.root.join("tests/test_pricing.py");
    ide.go_to_test_or_source(doc).unwrap();
    poll_for(&mut ide, "the tests file", |ide| {
        ide.poll(Instant::now());
        ide.documents().any(|d| d.path == tests)
    });
    let test_doc = ide.documents().find(|d| d.path == tests).unwrap().id;
    ide.go_to_test_or_source(test_doc).unwrap();
    let mut back = false;
    poll_for(&mut ide, "back to the source", |ide| {
        back |= ide
            .poll(Instant::now())
            .iter()
            .any(|e| matches!(e, IdeEvent::Navigate(d) if *d == doc));
        back
    });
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

/// P4E-072: a mode changes what Pyright checks by itself, never its answer
/// to a question. In Full it also reports a file that is not open.
#[test]
#[ignore = "requires python3 and pyright-langserver on PATH"]
fn pyright_finds_the_same_uses_in_every_mode() {
    for mode in modes_in_any_order() {
        let f = fixture();
        f.write("src/shop/wrong.py", "count: int = \"text\"\n");
        let mut ide = ide(&f, true);
        use_mode(&mut ide, mode);
        let pricing = ide.open_file(&f.root.join("src/shop/pricing.py")).unwrap();
        caret(&mut ide, pricing, 0, 5);
        let found = uses(&mut ide, pricing, &f.root);
        assert_eq!(found.len(), 4, "{mode}: {found:?}");
        let unopened = |ide: &Ide| {
            let files = ide.problems();
            files.iter().any(|p| p.path.ends_with("wrong.py"))
        };
        if mode == "full" {
            poll_for(&mut ide, "the problem in a closed file", |ide| {
                unopened(ide)
            });
        } else {
            assert!(!unopened(&ide), "{mode}");
        }
    }
}
