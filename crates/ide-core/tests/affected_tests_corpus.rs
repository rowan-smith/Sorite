//! P4-024 measurement: how many failing tests the affected-tests
//! suggestion misses on a real Python project, by fault injection.
//!
//! For each source file under `SORITE_AFFECTED_SOURCES` (relative to the
//! project), up to `SORITE_AFFECTED_MUTANTS` functions (default 3, evenly
//! spread) get `raise RuntimeError(...)` as their first statement, one at
//! a time. The project's whole pytest suite runs for each mutant; tests
//! that passed before and fail now are the ones the change affects. The
//! suggestion for the changed file is compared with them: a failing test
//! not covered by a suggested test or suite is a miss. Mutants no test
//! notices are left out. The project is copied first; the original is
//! never changed.
//!
//! Opt-in: `SORITE_AFFECTED_CORPUS=<project> SORITE_AFFECTED_PYTHON=<python
//! with pytest and the project's dependencies> SORITE_AFFECTED_SOURCES=src/pkg
//! cargo test -p ide-core --features testing --release --test
//! affected_tests_corpus -- --ignored --nocapture`. Advisory; no gate.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::test_explorer::{AffectedState, ImpactBasis};
use ide_core::{Ide, IdeOptions, ProjectsState};

const MUTATE: &str = r#"
import ast, json, sys
path, k = sys.argv[1], int(sys.argv[2])
src = open(path, encoding="utf-8").read()
tree = ast.parse(src)
funcs = [n for n in ast.walk(tree) if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)) and n.body]
funcs.sort(key=lambda n: n.lineno)
if len(funcs) > k:
    step = len(funcs) / k
    funcs = [funcs[int(i * step)] for i in range(k)]
lines = src.splitlines(keepends=True)
out = []
for f in funcs:
    first = f.body[0]
    if first.lineno == f.lineno:
        continue  # one-line function: no room for a statement of its own
    indent = " " * first.col_offset
    mutated = lines[: first.lineno - 1] + [indent + "raise RuntimeError('sorite-mutation')\n"] + lines[first.lineno - 1 :]
    out.append({"function": f.name, "line": f.lineno, "text": "".join(mutated)})
print(json.dumps(out))
"#;

fn copy_tree(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        let n = name.to_string_lossy();
        if n == ".git" || n == ".venv" || n == "__pycache__" || n == ".pytest_cache" {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_tree(&entry.path(), &target);
        } else if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let at = tag.find(&key)? + key.len();
    let end = tag[at..].find('"')?;
    Some(&tag[at..at + end])
}

/// Failed or errored test ids in a JUnit report (xunit1: with `file`).
fn failures(report: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for chunk in report.split("<testcase ").skip(1) {
        // Attributes start after the element name: keep their leading space.
        let tag = format!(" {}", &chunk[..chunk.find('>').unwrap_or(chunk.len())]);
        let tag = tag.as_str();
        // A self-closing test case has no body.
        let body_end = if tag.ends_with('/') {
            0
        } else {
            chunk.find("</testcase>").unwrap_or(chunk.len())
        };
        let failed = chunk[..body_end].contains("<failure") || chunk[..body_end].contains("<error");
        if !failed {
            continue;
        }
        let (Some(file), Some(class), Some(name)) =
            (attr(tag, "file"), attr(tag, "classname"), attr(tag, "name"))
        else {
            continue;
        };
        let module = file.trim_end_matches(".py").replace('/', ".");
        let classes = class
            .strip_prefix(&module)
            .unwrap_or("")
            .trim_start_matches('.');
        let name = name.split('[').next().unwrap_or(name);
        let mut id = file.to_owned();
        for c in classes.split('.').filter(|c| !c.is_empty()) {
            id.push_str("::");
            id.push_str(c);
        }
        id.push_str("::");
        id.push_str(name);
        out.insert(id);
    }
    out
}

fn pytest(python: &str, root: &Path, report: &Path) -> BTreeSet<String> {
    let status = Command::new(python)
        .args([
            "-m",
            "pytest",
            "-q",
            "-p",
            "no:cacheprovider",
            "-o",
            "junit_family=xunit1",
        ])
        .arg(format!("--junitxml={}", report.display()))
        .arg("tests")
        .env("PYTHONPATH", root.join("src"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir(root)
        .output()
        .expect("pytest runs");
    let text = std::fs::read_to_string(report).unwrap_or_default();
    if text.is_empty() {
        eprintln!(
            "no report: {}",
            String::from_utf8_lossy(&status.stdout)
                .lines()
                .last()
                .unwrap_or("")
        );
    }
    failures(&text)
}

#[test]
#[ignore = "measurement: needs a Python corpus and pytest"]
fn measure() {
    let (Ok(corpus), Ok(python)) = (
        std::env::var("SORITE_AFFECTED_CORPUS"),
        std::env::var("SORITE_AFFECTED_PYTHON"),
    ) else {
        eprintln!("SORITE_AFFECTED_CORPUS and SORITE_AFFECTED_PYTHON are not set");
        return;
    };
    let sources = std::env::var("SORITE_AFFECTED_SOURCES").unwrap_or_else(|_| "src".into());
    let per_file: usize = std::env::var("SORITE_AFFECTED_MUTANTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("project");
    std::fs::create_dir_all(&root).unwrap();
    copy_tree(Path::new(&corpus), &root);
    let report = dir.path().join("report.xml");
    let baseline = pytest(&python, &root, &report);
    println!("baseline failures: {baseline:?}");

    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "projects", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    wait(&mut ide, "static test discovery", |ide| {
        ide.test_projects().iter().any(|p| p.scanned && p.tests > 0)
    });
    let total_tests: usize = ide.test_projects().iter().map(|p| p.tests).sum();

    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(&sources))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "py"))
        .collect();
    files.sort();
    let (mut mutants, mut noticed, mut detected, mut failing, mut missed) = (0, 0, 0, 0, 0);
    let mut selected_sum = 0usize;
    let mut by_basis = std::collections::BTreeMap::<&str, usize>::new();
    let started = Instant::now();
    for file in &files {
        let original = std::fs::read_to_string(file).unwrap();
        let out = Command::new(&python)
            .args(["-c", MUTATE])
            .arg(file)
            .arg(per_file.to_string())
            .output()
            .unwrap();
        let list: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap_or_default();
        // The suggestion depends on the file, not on the mutant's text.
        ide.request_affected_tests(vec![file.clone()]).unwrap();
        wait(&mut ide, "the affected tests", |ide| {
            matches!(ide.affected_tests(), Some(AffectedState::Ready(_)))
        });
        let Some(AffectedState::Ready(answer)) = ide.affected_tests() else {
            unreachable!()
        };
        let chosen: Vec<String> = answer.tests.iter().map(|t| t.id.clone()).collect();
        for t in &answer.tests {
            *by_basis
                .entry(match t.basis {
                    ImpactBasis::Changed => "changed",
                    ImpactBasis::Build => "build",
                    ImpactBasis::Reference => "reference",
                    ImpactBasis::Naming => "naming",
                })
                .or_default() += 1;
        }
        let covers = |id: &str| {
            chosen
                .iter()
                .any(|c| id == c || id.starts_with(&format!("{c}::")))
        };
        let selected = ide
            .test_nodes(
                &answer
                    .tests
                    .first()
                    .map(|t| t.project.clone())
                    .unwrap_or_default(),
            )
            .iter()
            .filter(|n| n.item.kind == ide_core::languages::testing::TestKind::Test)
            .filter(|n| covers(&n.item.id))
            .count();
        for m in list {
            mutants += 1;
            std::fs::write(file, m["text"].as_str().unwrap()).unwrap();
            let failed: BTreeSet<String> = pytest(&python, &root, &report)
                .difference(&baseline)
                .cloned()
                .collect();
            std::fs::write(file, &original).unwrap();
            if failed.is_empty() {
                continue;
            }
            noticed += 1;
            selected_sum += selected;
            let miss: Vec<&String> = failed.iter().filter(|id| !covers(id)).collect();
            failing += failed.len();
            missed += miss.len();
            if miss.len() < failed.len() {
                detected += 1;
            }
            println!(
                "{}:{} {}: {} failing, {} missed{}",
                file.strip_prefix(&root).unwrap().display(),
                m["line"],
                m["function"].as_str().unwrap_or("?"),
                failed.len(),
                miss.len(),
                miss.first()
                    .map(|m| format!(" (e.g. {m})"))
                    .unwrap_or_default()
            );
        }
    }
    println!(
        "\nfiles {} | mutants {mutants} | noticed by a test {noticed} | detected by the suggestion {detected} | failing tests {failing} | missed {missed} ({:.1}%) | tests {total_tests} | mean selected per noticed mutant {:.0} ({:.0}%) | bases {by_basis:?} | baseline failures {} | {:.0} s",
        files.len(),
        if failing == 0 {
            0.0
        } else {
            100.0 * missed as f64 / failing as f64
        },
        if noticed == 0 {
            0.0
        } else {
            selected_sum as f64 / noticed as f64
        },
        if noticed == 0 || total_tests == 0 {
            0.0
        } else {
            100.0 * selected_sum as f64 / noticed as f64 / total_tests as f64
        },
        baseline.len(),
        started.elapsed().as_secs_f64()
    );
}
