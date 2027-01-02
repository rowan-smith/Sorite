//! JavaScript and TypeScript tests (Phase 3 026): Jest and Vitest, run
//! with the package's own installed runner.
//!
//! **Ids.** A test's id is its file (project-relative), `::`, then its
//! titles from the outermost `describe` to the test, joined with ` > `
//! (`src/cart.test.ts::Cart > totals > adds`). The file alone is its
//! suite, and `{file}::{describe titles}` a block's suite. Tests with
//! computed titles (`test.each`, template literals with substitutions)
//! are not found statically; their results still arrive with their own
//! names.
//!
//! Both runners write Jest's JSON report (Vitest's `json` reporter is
//! compatible): each result carries its file, its ancestor titles and its
//! own title, so ids agree with static discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::model::{self, Package};
use crate::providers::installed_package;
use crate::read_small;
use crate::tasks::{JsParser, bin_path};
use ide_language_api::build_definition::{
    AgentTests, BuildDefinition, BuildVariables, definition_plan,
};
use ide_language_api::prelude::*;
use ide_language_api::testing::{CodeSyntax, TestFile, TestRef, code_only, string_at};

const JAVASCRIPT: CodeSyntax = CodeSyntax {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: false,
    quotes: &['"', '\'', '`'],
    triple_quotes: false,
    rust: false,
};

const SEPARATOR: &str = " > ";
/// Longest `-t` pattern before a selection runs whole files.
const MAX_PATTERN: usize = 8 * 1024;
/// Test results kept per run.
const MAX_RESULTS: usize = 20_000;
/// Largest report read.
const MAX_REPORT: u64 = 16 * 1024 * 1024;

/// The test runner a package uses, by declared dependency.
fn runner(package: &Package) -> Option<&'static str> {
    model::TEST_RUNNERS
        .iter()
        .find(|(d, _)| package.depends_on(d))
        .map(|(_, n)| *n)
}

/// Packages with a test runner: (folder, runner).
fn tested_packages(project: &ProjectDescriptor) -> Vec<(String, &'static str)> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Package)
        .filter_map(|t| t.package.clone())
        .filter_map(|rel| {
            let dir = if rel == "." {
                project.root.clone()
            } else {
                project.root.join(&rel)
            };
            let package = model::parse_package(&read_small(&dir.join("package.json"))?).ok()?;
            Some((rel, runner(&package)?))
        })
        .collect()
}

/// Jest's and Vitest's default test file names.
fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let script = [".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs", ".mts", ".cts"]
        .iter()
        .any(|e| name.ends_with(e));
    script
        && (name.contains(".test.")
            || name.contains(".spec.")
            || path.split('/').any(|p| p == "__tests__"))
}

/// The test files of each package that has a runner, with the package
/// folder as context.
pub(crate) fn test_files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<TestFile> {
    let packages = tested_packages(project);
    snapshot
        .files()
        .filter(|e| is_test_file(&e.path))
        .filter(|e| {
            !e.path
                .split('/')
                .any(|p| p == "node_modules" || p.starts_with('.'))
        })
        .filter_map(|e| {
            let (rel, _) = packages
                .iter()
                .filter(|(rel, _)| rel == "." || e.path.starts_with(&format!("{rel}/")))
                .max_by_key(|(rel, _)| if rel == "." { 0 } else { rel.len() })?;
            Some(TestFile {
                path: e.path.clone(),
                context: rel.clone(),
            })
        })
        .collect()
}

/// The call a word starts: `describe`, `test`/`it`, or neither. Modifiers
/// (`.only`, `.skip`, `.todo`, `.concurrent`) keep it; `.each` makes the
/// titles computed.
fn call_kind(word: &str) -> Option<(TestKind, bool)> {
    let mut parts = word.split('.');
    let head = parts.next()?;
    let kind = match head {
        "describe" | "suite" | "fdescribe" | "xdescribe" => TestKind::Suite,
        "test" | "it" | "fit" | "xit" | "xtest" => TestKind::Test,
        _ => return None,
    };
    let mut each = false;
    for part in parts {
        match part {
            "only" | "skip" | "todo" | "concurrent" | "sequential" | "fails" | "failing" => {}
            "each" | "for" => each = true,
            _ => return None,
        }
    }
    Some((kind, each))
}

/// The tests `text` declares.
pub(crate) fn discover(file: &str, text: &str) -> Vec<TestItem> {
    let code = code_only(text, &JAVASCRIPT, false);
    let original: Vec<&str> = text.lines().collect();
    // Open describe blocks: (title, or None when computed; brace depth).
    let mut blocks: Vec<(Option<String>, usize)> = Vec::new();
    let mut pending_block: Option<(Option<String>, u32)> = None;
    let mut depth = 0usize;
    let mut found: Vec<(TestKind, Vec<String>, u32)> = Vec::new();
    for (number, line) in code.lines().enumerate() {
        let line_no = number as u32 + 1;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_alphabetic() || c == '_' || c == '$' {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '$' | '.'))
                {
                    i += 1;
                }
                // A member (`foo.test(`) is not a test call.
                let member = start > 0 && chars[start - 1] == '.';
                let word: String = chars[start..i].iter().collect();
                let Some((kind, each)) = call_kind(&word).filter(|_| !member) else {
                    continue;
                };
                let mut j = i;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if each {
                    // `.each([...])(title, fn)` / `` .each`table`(title) ``:
                    // computed titles.
                    if kind == TestKind::Suite {
                        pending_block = Some((None, line_no));
                    }
                    continue;
                }
                if chars.get(j) != Some(&'(') {
                    continue;
                }
                let mut k = j + 1;
                while k < chars.len() && chars[k].is_whitespace() {
                    k += 1;
                }
                // The title from the source text at the same character.
                let title = original.get(number).and_then(|source| {
                    let byte = source.char_indices().nth(k)?.0;
                    let (title, _) = string_at(source, byte)?;
                    let computed = source[byte..].starts_with('`') && title.contains("${");
                    (!computed).then_some(title)
                });
                let path: Option<Vec<String>> = blocks
                    .iter()
                    .map(|b| b.0.clone())
                    .collect::<Option<Vec<_>>>();
                match kind {
                    TestKind::Suite => pending_block = Some((title, line_no)),
                    TestKind::Test => {
                        if let (Some(title), Some(mut path)) = (title, path) {
                            path.push(title);
                            found.push((TestKind::Test, path, line_no));
                        }
                    }
                }
                i = j;
                continue;
            }
            match c {
                '{' => {
                    depth += 1;
                    if let Some((title, at)) = pending_block.take() {
                        if let (Some(title), Some(mut path)) = (
                            title.clone(),
                            blocks
                                .iter()
                                .map(|b| b.0.clone())
                                .collect::<Option<Vec<_>>>(),
                        ) {
                            path.push(title);
                            found.push((TestKind::Suite, path, at));
                        }
                        blocks.push((title, depth));
                    }
                }
                '}' => {
                    if blocks.last().is_some_and(|b| b.1 == depth) {
                        blocks.pop();
                    }
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            i += 1;
        }
    }
    let mut items = Vec::new();
    if !found.iter().any(|f| f.0 == TestKind::Test) {
        return items;
    }
    let label = file.rsplit('/').next().unwrap_or(file);
    items.push(TestItem::suite(file, label, None));
    let id_of = |path: &[String]| {
        if path.is_empty() {
            file.to_owned()
        } else {
            format!("{file}::{}", path.join(SEPARATOR))
        }
    };
    let mut seen = BTreeSet::new();
    for (kind, path, line) in found {
        let id = id_of(&path);
        if !seen.insert(id.clone()) {
            continue;
        }
        let parent = Some(id_of(&path[..path.len() - 1]));
        let label = path.last().cloned().unwrap_or_default();
        let item = match kind {
            TestKind::Suite => TestItem::suite(id, label, parent),
            TestKind::Test => TestItem::test(id, label, parent),
        };
        items.push(item.at(file, line));
    }
    items
}

/// Split an id into its file and titles, refusing paths outside the
/// project.
fn split_id(id: &str) -> Option<(&str, Vec<&str>)> {
    let (file, titles) = id.split_once("::").unwrap_or((id, ""));
    let ok = !file.is_empty()
        && !file.starts_with('/')
        && !file.starts_with('-')
        && !file.contains('\\')
        && !file.split('/').any(|p| p == ".." || p.is_empty());
    let titles: Vec<&str> = if titles.is_empty() {
        Vec::new()
    } else {
        titles.split(SEPARATOR).collect()
    };
    ok.then_some((file, titles))
}

/// A regular expression matching `text` literally.
fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\^$.|?*+()[]{}/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The package a selection runs in, the files and the name pattern.
type Plan = (String, &'static str, Vec<String>, Option<String>);

fn selection_plan(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<Plan, ProviderError> {
    let packages = tested_packages(project);
    let invalid = || ProviderError::Invalid("not a test of this project".into());
    let package_of = |file: &str| {
        packages
            .iter()
            .filter(|(rel, _)| rel == "." || file.starts_with(&format!("{rel}/")))
            .max_by_key(|(rel, _)| if rel == "." { 0 } else { rel.len() })
            .cloned()
    };
    let refs = match selection {
        TestSelection::All => {
            let [(rel, runner)] = packages.as_slice() else {
                return Err(ProviderError::Invalid(if packages.is_empty() {
                    "no package here declares Jest or Vitest".into()
                } else {
                    "several packages have tests; run one package's tests at a time".into()
                }));
            };
            return Ok((rel.clone(), runner, Vec::new(), None));
        }
        TestSelection::Items(refs) => refs,
    };
    let mut package: Option<(String, &'static str)> = None;
    let mut files = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut whole_files = BTreeSet::new();
    for TestRef { id, kind } in refs {
        let (file, titles) = split_id(id).ok_or_else(invalid)?;
        if !std::fs::symlink_metadata(project.root.join(file)).is_ok_and(|m| m.is_file()) {
            return Err(invalid());
        }
        let this = package_of(file).ok_or_else(invalid)?;
        if package.as_ref().is_some_and(|p| p.0 != this.0) {
            return Err(ProviderError::Invalid(
                "run one package's tests at a time".into(),
            ));
        }
        package = Some(this);
        files.insert(file.to_owned());
        if titles.is_empty() {
            whole_files.insert(file.to_owned());
        } else {
            // Runners match `-t` against the titles joined with spaces.
            let full = literal(&titles.join(" "));
            names.insert(match kind {
                TestKind::Test => format!("^{full}$"),
                TestKind::Suite => format!("^{full} "),
            });
        }
    }
    let (rel, runner) = package.ok_or_else(invalid)?;
    let pattern = names.into_iter().collect::<Vec<_>>().join("|");
    let pattern = (whole_files.is_empty() && !pattern.is_empty() && pattern.len() <= MAX_PATTERN)
        .then_some(pattern);
    // Paths relative to the package folder, matched literally.
    let files = files
        .into_iter()
        .map(|f| {
            let inside = if rel == "." {
                f.as_str()
            } else {
                &f[rel.len() + 1..]
            };
            // Jest takes them as exact paths (`--runTestsByPath`), not
            // patterns: an escaped pattern's `\/` never matched a
            // Windows path.
            inside.to_owned()
        })
        .collect();
    Ok((rel, runner, files, pattern))
}

/// The runner's script, installed in the package or the workspace.
fn runner_script(dir: &Path, root: &Path, runner: &str) -> Result<PathBuf, ProviderError> {
    let missing = || {
        ProviderError::Failed(format!(
            "{runner} is declared but not installed. Run the package manager's install first; Sorite never installs packages."
        ))
    };
    let (folder, package) = installed_package(dir, root, runner).ok_or_else(missing)?;
    let bin = package.bin.get(runner).ok_or_else(missing)?;
    Ok(bin_path(&folder, bin))
}

/// Arguments after the runner's script.
fn runner_args(
    runner: &str,
    report: &Path,
    files: &[String],
    pattern: Option<&str>,
) -> Vec<String> {
    let mut args = match runner {
        "vitest" => vec![
            "run".to_owned(),
            "--reporter=default".to_owned(),
            "--reporter=json".to_owned(),
            format!("--outputFile.json={}", report.display()),
            "--includeTaskLocation".to_owned(),
        ],
        _ => vec![
            "--ci".to_owned(),
            "--json".to_owned(),
            "--testLocationInResults".to_owned(),
            format!("--outputFile={}", report.display()),
        ],
    };
    if let Some(pattern) = pattern {
        args.extend(["-t".to_owned(), pattern.to_owned()]);
    }
    if !files.is_empty() {
        // Jest: exact paths after `--`. Vitest: file filters are
        // positional.
        if runner == "jest" {
            args.extend(["--runTestsByPath".to_owned(), "--".to_owned()]);
        }
        args.extend(files.iter().cloned());
    }
    args
}

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<TaskPlan, ProviderError> {
    let (selection, coverage) = match request {
        TestRequest::Run(selection) => (selection, None),
        TestRequest::Coverage {
            selection, folder, ..
        } => (selection, Some(folder)),
        TestRequest::CoverageReport { .. } => {
            return Err(ProviderError::Invalid(
                "JavaScript coverage is one step: the runner reports it".into(),
            ));
        }
        TestRequest::List => {
            return Err(ProviderError::Invalid(
                "JavaScript test listing comes from the source".into(),
            ));
        }
    };
    let (rel, runner, files, pattern) = selection_plan(project, selection)?;
    let dir = if rel == "." {
        project.root.clone()
    } else {
        project.root.join(&rel)
    };
    let script = runner_script(&dir, &project.root, runner)?;
    let report = crate::tasks::report_path("tests");
    let mut args = vec![script.to_string_lossy().into_owned()];
    args.extend(runner_args(runner, &report, &files, pattern.as_deref()));
    if let Some(folder) = coverage {
        // The runner's own coverage (Istanbul for Jest, V8 for Vitest),
        // as LCOV in the host's folder; Jest's `--` starts path patterns.
        let folder = folder.to_string_lossy();
        let flags = match runner {
            "vitest" => vec![
                "--coverage.enabled=true".to_owned(),
                "--coverage.reporter=lcovonly".to_owned(),
                format!("--coverage.reportsDirectory={folder}"),
            ],
            _ => vec![
                "--coverage".to_owned(),
                "--coverageReporters=lcovonly".to_owned(),
                format!("--coverageDirectory={folder}"),
            ],
        };
        let at = args.iter().position(|a| a == "--").unwrap_or(args.len());
        args.splice(at..at, flags);
    }
    let mut inner = JsParser::new(project.root.clone());
    inner.cwd = dir.clone();
    Ok(TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program: PathBuf::from("node"),
            args,
            cwd: dir,
            env: BTreeMap::new(),
        },
        parser: Box::new(TestsParser {
            inner,
            root: project.root.clone(),
            report: Some(report),
            printed: Printed::default(),
        }),
    })
}

/// The tests as an agent may run them (ADR 0118): the
/// installed runner, started by Node itself, so nothing is installed. Its
/// configuration is code that decides what else runs.
pub(crate) fn agent_plan(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    variables: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let mut definition = BuildDefinition::default();
    let root = &project.root;
    definition.add_below(root, &|_, _| false, &|name| {
        matches!(
            name,
            "package.json"
                | "package-lock.json"
                | "npm-shrinkwrap.json"
                | "yarn.lock"
                | "pnpm-lock.yaml"
                | "pnpm-workspace.yaml"
                | "bun.lock"
                | ".npmrc"
                | ".babelrc"
                | ".swcrc"
        ) || ["jest.", "vitest.", "vite.", "babel.", "tsconfig"]
            .iter()
            .any(|start| name.starts_with(start))
    })?;
    let plan = match request {
        Some(request) => plan(project, request)?,
        None => definition_plan("node", root, BTreeMap::new()),
    };
    definition.add_program("node", &plan.invocation.program, root, variables);
    Ok(AgentTests {
        plan,
        builds: true,
        definition,
    })
}

/// A coverage run: the runner writes `lcov.info` in the host's folder.
pub(crate) fn coverage(folder: &std::path::Path) -> ide_language_api::testing::CoverageSetup {
    ide_language_api::testing::CoverageSetup {
        reports: vec![folder.join("lcov.info")],
        requires: "Jest (coverage built in) or Vitest with @vitest/coverage-v8 installed".into(),
        ..Default::default()
    }
}

/// Debugging launches the runner's script under Node in one process.
pub(crate) fn debug_plan(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    let (rel, runner, files, pattern) = selection_plan(project, selection)?;
    if rel != "." {
        return Err(ProviderError::Invalid(
            "debugging tests runs from the project folder; debug a package's tests from its own folder"
                .into(),
        ));
    }
    let script = runner_script(&project.root, &project.root, runner)?;
    let mut args = match runner {
        "vitest" => vec![
            "run".to_owned(),
            "--no-file-parallelism".to_owned(),
            "--test-timeout=0".to_owned(),
        ],
        _ => vec!["--runInBand".to_owned(), "--testTimeout=0".to_owned()],
    };
    if let Some(pattern) = pattern {
        args.extend(["-t".to_owned(), pattern]);
    }
    if !files.is_empty() {
        if runner == "jest" {
            args.extend(["--runTestsByPath".to_owned(), "--".to_owned()]);
        }
        args.extend(files);
    }
    Ok(TestDebug::Program {
        program: script,
        args,
    })
}

/// Results from Jest's JSON report (also Vitest's), named by id.
pub(crate) fn parse_report(text: &str, root: &Path) -> Result<Vec<TestResult>, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("test report: {e}"))?;
    let mut out = Vec::new();
    for file in json
        .get("testResults")
        .and_then(Value::as_array)
        .ok_or("test report: no testResults")?
    {
        let path = file.get("name").and_then(Value::as_str).unwrap_or("");
        let absolute = PathBuf::from(path);
        let rel = absolute
            .strip_prefix(root)
            .map(|p| {
                p.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_else(|_| path.to_owned());
        let assertions = file.get("assertionResults").and_then(Value::as_array);
        if assertions.is_none_or(|a| a.is_empty())
            && file.get("status").and_then(Value::as_str) == Some("failed")
        {
            // The file failed before any test ran (a syntax error, a
            // failed import).
            let mut result = TestResult::new(rel.clone(), TestOutcome::Errored);
            result.message = file
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .filter(|m| !m.is_empty());
            result.location = Some((absolute.clone(), 1));
            out.push(result);
            continue;
        }
        for a in assertions.into_iter().flatten() {
            if out.len() >= MAX_RESULTS {
                return Ok(out);
            }
            let mut titles: Vec<String> = a
                .get("ancestorTitles")
                .and_then(Value::as_array)
                .map(|t| {
                    t.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            titles.push(
                a.get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
            );
            let outcome = match a.get("status").and_then(Value::as_str) {
                Some("passed") => TestOutcome::Passed,
                Some("failed") => TestOutcome::Failed,
                _ => TestOutcome::Skipped,
            };
            let failures: Vec<&str> = a
                .get("failureMessages")
                .and_then(Value::as_array)
                .map(|m| m.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let line = a
                .get("location")
                .and_then(|l| l.get("line"))
                .and_then(Value::as_u64)
                .and_then(|l| u32::try_from(l).ok());
            let mut result = TestResult::new(format!("{rel}::{}", titles.join(SEPARATOR)), outcome);
            if outcome == TestOutcome::Failed {
                // The first line of the first failure; the rest as details.
                result.message = failures
                    .first()
                    .and_then(|m| m.lines().find(|l| !l.trim().is_empty()))
                    .map(|l| l.trim().to_owned());
                result.details = (!failures.is_empty()).then(|| failures.join("\n\n"));
                // The deepest frame in the test's own file, else its line.
                result.location = failures
                    .iter()
                    .flat_map(|m| m.lines())
                    .find_map(|l| frame_in(l, &absolute))
                    .or_else(|| Some((absolute.clone(), line?)));
            }
            result.duration = a
                .get("duration")
                .and_then(Value::as_f64)
                .filter(|d| d.is_finite() && *d >= 0.0)
                .map(|ms| Duration::from_secs_f64(ms / 1000.0));
            out.push(result);
        }
    }
    Ok(out)
}

/// `at … (/abs/file.test.ts:12:5)` naming `file`. On Windows the report
/// may name `C:/…` while the stack names `C:\…`, so separators are
/// compared as one.
fn frame_in(line: &str, file: &Path) -> Option<(PathBuf, u32)> {
    let text = file.to_string_lossy().replace('\\', "/");
    let line = line.replace('\\', "/");
    let at = line.find(text.as_str())?;
    let rest = line[at + text.len()..].strip_prefix(':')?;
    let number: u32 = rest.split(':').next()?.parse().ok()?;
    Some((file.to_path_buf(), number))
}

/// Problems while the runner starts, then the report.
#[derive(Debug)]
pub(crate) struct TestsParser {
    inner: JsParser,
    root: PathBuf,
    report: Option<PathBuf>,
    printed: Printed,
}

/// Most that is kept of what Vitest prints about snapshots.
const MAX_PRINTED: usize = 4 * 1024 * 1024;

/// What Vitest printed about snapshots that did not match. Its report says
/// that they differ and leaves out how.
#[derive(Debug, Default)]
struct Printed {
    /// For each failure the test, as `file > suite > test`, and the lines.
    failures: Vec<(String, String)>,
    open: bool,
    bytes: usize,
}

impl Printed {
    fn line(&mut self, line: &str) {
        if let Some(test) = line.strip_prefix(" FAIL  ") {
            self.failures
                .push((test.trim_end().to_owned(), String::new()));
            self.open = true;
        } else if line.starts_with(" \u{276f} ") || line.starts_with('\u{23af}') {
            // The place in the source, or the end of the failure.
            self.open = false;
        } else if self.open
            && self.bytes + line.len() < MAX_PRINTED
            && let Some((_, text)) = self.failures.last_mut()
        {
            self.bytes += line.len() + 1;
            text.push_str(line);
            text.push('\n');
        }
    }

    /// Put each where the result of its test is.
    fn add_to(&self, results: &mut [TestResult]) {
        for (test, text) in &self.failures {
            if !text.contains("` mismatched") {
                continue;
            }
            let of = results.iter_mut().find(|r| {
                // The file is named from Vitest's own root.
                let (file, titles) = r.name.split_once("::").unwrap_or(("", &r.name));
                let file = file.rsplit('/').next().unwrap_or(file);
                r.outcome == TestOutcome::Failed
                    && test.strip_suffix(titles).is_some_and(|rest| {
                        rest.strip_suffix(SEPARATOR)
                            .is_some_and(|rest| rest.ends_with(file))
                    })
            });
            if let Some(result) = of {
                let details = result.details.get_or_insert_default();
                details.push_str("\n\n");
                details.push_str(text.trim_end());
                // Whoever reads it knows that nothing is missing.
                details.push_str("\n\u{23af}");
            }
        }
    }
}

impl OutputParser for TestsParser {
    fn line(&mut self, stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        self.printed.line(line);
        self.inner.line(stream, line, out);
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        self.inner.finish(out);
        let Some(path) = self.report.take() else {
            return;
        };
        let text = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= MAX_REPORT => std::fs::read_to_string(&path).ok(),
            Ok(m) if m.is_file() => {
                out.push(ParsedItem::Malformed(format!(
                    "{} is larger than {MAX_REPORT} bytes; results not read",
                    path.display()
                )));
                None
            }
            _ => None,
        };
        let _ = std::fs::remove_file(&path);
        if let Some(text) = text {
            match parse_report(&text, &self.root) {
                Ok(mut results) => {
                    self.printed.add_to(&mut results);
                    out.extend(results.into_iter().map(ParsedItem::Test));
                }
                Err(e) => out.push(ParsedItem::Malformed(e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"import { describe, expect, it, test } from "vitest";

// test("commented out", () => {});
describe("Cart", () => {
  test("adds", () => {
    expect(1 + 1).toBe(2);
  });

  describe('totals', () => {
    it.skip(`empty`, () => {});
    it("braces { in } titles", () => { const s = "}"; });
  });

  test.each([1, 2])("case %i", (x) => {});
  test(`computed ${1}`, () => {});
});

test("top level", async () => {});
foo.test("not a test", () => {});
"#;

    #[test]
    fn what_vitest_prints_about_a_snapshot_is_kept_with_its_test() {
        let name = |t: &str| TestResult::new(t, TestOutcome::Failed);
        let mut results = [
            name("web/cart.test.ts::cart > text"),
            name("web/b.test.ts::text"),
        ];
        let mut printed = Printed::default();
        let block =
            "Error: Snapshot `cart > text 1` mismatched\n\n- Expected\n+ Received\n\n- 2\n+ 5\n";
        let text = format!(
            " FAIL  |unit| src/cart.test.ts > cart > text\n{block}\n \u{276f} src/cart.test.ts:5:60\n  4| x\n FAIL  b.test.ts > text\nError: no\n\u{23af}\u{23af}[1/2]\nmore\n"
        );
        text.lines().for_each(|l| printed.line(l));
        printed.add_to(&mut results);
        let details = results[0].details.as_deref().unwrap();
        assert_eq!(details.trim(), format!("{block}\u{23af}"));
        assert_eq!(results[1].details, None, "no snapshot");
    }

    #[test]
    fn discovers_nested_blocks_and_literal_titles() {
        let items = discover("src/cart.test.ts", SOURCE);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "src/cart.test.ts",
                "src/cart.test.ts::Cart",
                "src/cart.test.ts::Cart > adds",
                "src/cart.test.ts::Cart > totals",
                "src/cart.test.ts::Cart > totals > empty",
                "src/cart.test.ts::Cart > totals > braces { in } titles",
                "src/cart.test.ts::top level",
            ]
        );
        assert_eq!(items[2].line, Some(5));
        assert_eq!(items[2].parent.as_deref(), Some("src/cart.test.ts::Cart"));
        assert_eq!(items[6].parent.as_deref(), Some("src/cart.test.ts"));
        assert!(is_test_file("src/__tests__/cart.js"));
        assert!(is_test_file("a/b.spec.tsx"));
        assert!(!is_test_file("src/cart.ts"));
    }

    #[test]
    fn report_results_become_ids() {
        let root = Path::new("/w");
        let report = r#"{"testResults":[
          {"name":"/w/src/cart.test.ts","status":"failed","assertionResults":[
            {"ancestorTitles":["Cart"],"title":"adds","status":"passed","duration":4,"location":{"line":5,"column":3}},
            {"ancestorTitles":["Cart","totals"],"title":"wrong","status":"failed","duration":2,
             "failureMessages":["Error: expected 4 to be 5\n    at /w/src/cart.test.ts:12:20\n    at run (node:internal)"],
             "location":{"line":11,"column":5}},
            {"ancestorTitles":[],"title":"later","status":"pending"}]},
          {"name":"/w/src/broken.test.ts","status":"failed","message":"SyntaxError: x","assertionResults":[]}]}"#;
        let results = parse_report(report, root).unwrap();
        let got: Vec<(&str, TestOutcome)> = results
            .iter()
            .map(|r| (r.name.as_str(), r.outcome))
            .collect();
        assert_eq!(
            got,
            [
                ("src/cart.test.ts::Cart > adds", TestOutcome::Passed),
                (
                    "src/cart.test.ts::Cart > totals > wrong",
                    TestOutcome::Failed
                ),
                ("src/cart.test.ts::later", TestOutcome::Skipped),
                ("src/broken.test.ts", TestOutcome::Errored),
            ]
        );
        assert_eq!(results[0].duration, Some(Duration::from_millis(4)));
        assert_eq!(
            results[1].message.as_deref(),
            Some("Error: expected 4 to be 5")
        );
        assert_eq!(
            results[1].location,
            Some((PathBuf::from("/w/src/cart.test.ts"), 12))
        );
    }

    #[test]
    fn windows_frames_match_a_forward_slash_report_path() {
        let file = Path::new("C:/w/calc/calc.test.js");
        assert_eq!(
            frame_in("    at C:\\w\\calc\\calc.test.js:9:19", file),
            Some((file.to_path_buf(), 9))
        );
        assert_eq!(
            frame_in(
                "    at /w/calc/calc.test.js:9:19",
                Path::new("/w/calc/calc.test.js")
            ),
            Some((PathBuf::from("/w/calc/calc.test.js"), 9))
        );
    }

    #[test]
    fn patterns_are_literal() {
        assert_eq!(literal("a (b).c"), "a \\(b\\)\\.c");
        assert!(split_id("../x.test.js::a").is_none());
        assert_eq!(
            split_id("x.test.js::A > b"),
            Some(("x.test.js", vec!["A", "b"]))
        );
        let args = runner_args(
            "jest",
            Path::new("/tmp/r.json"),
            &["src/x.test.js".into()],
            Some("^A b$"),
        );
        assert_eq!(
            &args[args.len() - 5..],
            ["-t", "^A b$", "--runTestsByPath", "--", "src/x.test.js"]
        );
    }
}
