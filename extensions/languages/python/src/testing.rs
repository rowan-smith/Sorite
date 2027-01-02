//! Python tests (Phase 3 026): pytest, or unittest when the project does
//! not use pytest.
//!
//! **Ids** are pytest node ids without parameters: `tests/test_cart.py`
//! (a file's suite), `tests/test_cart.py::TestCart` (a class's suite) and
//! `tests/test_cart.py::TestCart::test_total` or
//! `tests/test_cart.py::test_total` (tests). Parametrised cases share
//! their function's id; the core keeps the worst result. unittest runs
//! translate ids to dotted names (`tests.test_cart.TestCart.test_total`)
//! and back.
//!
//! **Runner.** pytest when the project says so (`pytest.ini`,
//! `conftest.py`, or pytest named in `pyproject.toml`, `setup.cfg`,
//! `tox.ini` or a requirements file), else unittest. Sorite never
//! installs either.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ide_language_api::build_definition::{
    AgentTests, BuildDefinition, BuildVariables, definition_plan,
};
use ide_language_api::prelude::*;
use ide_language_api::testing::{
    CodeSyntax, CoverageSetup, MAX_TEST_ITEMS, TestFile, TestRef, code_only,
};

use crate::dependencies::interpreter;
use crate::providers::{
    MAX_JUNIT, MAX_XML_NODES, VENV_DIRS, python_env, results_file, traceback_frame, unittest_line,
};

const PYTHON: CodeSyntax = CodeSyntax {
    line_comments: &["#"],
    block_comment: None,
    nested: false,
    quotes: &['"', '\''],
    triple_quotes: true,
    rust: false,
};

/// Longest list of node ids before a selection is widened to its files.
const MAX_ARGS: usize = 8 * 1024;
/// The most a configuration file is read to find the runner.
const MAX_CONFIG: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Runner {
    Pytest,
    Unittest,
}

impl Runner {
    fn name(self) -> &'static str {
        match self {
            Runner::Pytest => "pytest",
            Runner::Unittest => "unittest",
        }
    }
}

fn read_config(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_CONFIG)
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
}

/// Which runner a project uses, from its own configuration files.
pub(crate) fn runner(root: &Path) -> Runner {
    let exists = |rel: &str| std::fs::symlink_metadata(root.join(rel)).is_ok_and(|m| m.is_file());
    if exists("pytest.ini") || exists("conftest.py") || exists("tests/conftest.py") {
        return Runner::Pytest;
    }
    let mentions =
        |rel: &str, needle: &str| read_config(&root.join(rel)).is_some_and(|t| t.contains(needle));
    let named = mentions("pyproject.toml", "pytest")
        || mentions("setup.cfg", "tool:pytest")
        || mentions("tox.ini", "[pytest]")
        || [
            "requirements.txt",
            "requirements-dev.txt",
            "dev-requirements.txt",
            "requirements/dev.txt",
            "requirements/test.txt",
        ]
        .iter()
        .any(|f| mentions(f, "pytest"));
    if named {
        Runner::Pytest
    } else {
        Runner::Unittest
    }
}

/// Folders tests are never looked for in.
fn skipped(part: &str) -> bool {
    VENV_DIRS.contains(&part)
        || part.starts_with('.')
        || matches!(
            part,
            "site-packages" | "node_modules" | "__pycache__" | "build" | "dist"
        )
}

/// pytest's default file pattern; unittest's is `test*.py`.
fn is_test_file(name: &str, runner: Runner) -> bool {
    match runner {
        Runner::Pytest => {
            (name.starts_with("test_") && name.ends_with(".py")) || name.ends_with("_test.py")
        }
        Runner::Unittest => name.starts_with("test") && name.ends_with(".py"),
    }
}

/// The project's test files, with the runner as context.
pub(crate) fn test_files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<TestFile> {
    let runner = runner(&project.root);
    snapshot
        .files()
        .filter(|e| is_test_file(e.file_name(), runner))
        .filter(|e| !e.path.split('/').any(skipped))
        .map(|e| TestFile {
            path: e.path.clone(),
            context: runner.name().to_owned(),
        })
        .collect()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The tests a file declares: `test*` functions (pytest) and `test*`
/// methods of `Test*` classes (pytest) or of classes with a base (unittest
/// `TestCase` subclasses, which pytest also runs).
pub(crate) fn discover(file: &str, context: &str, text: &str) -> Vec<TestItem> {
    let pytest = context != Runner::Unittest.name();
    let code = code_only(text, &PYTHON, false);
    // Open classes: (indent, name, is a test class).
    let mut classes: Vec<(usize, String, bool)> = Vec::new();
    let mut found: Vec<(Vec<String>, String, u32)> = Vec::new();
    let mut class_lines: BTreeMap<Vec<String>, u32> = BTreeMap::new();
    let mut continuation = 0i32;
    for (number, line) in code.lines().enumerate() {
        let line_no = number as u32 + 1;
        let trimmed = line.trim_start();
        let open = continuation;
        continuation += line.matches(['(', '[', '{']).count() as i32
            - line.matches([')', ']', '}']).count() as i32;
        continuation = continuation.max(0);
        if trimmed.is_empty() || open > 0 {
            continue;
        }
        let indent = line.len() - trimmed.len();
        while classes.last().is_some_and(|c| c.0 >= indent) {
            classes.pop();
        }
        let trimmed = trimmed.strip_prefix("async ").unwrap_or(trimmed);
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
            let has_base = rest[name.len()..].trim_start().starts_with('(')
                && !rest[name.len()..].trim_start().starts_with("()");
            let parent_ok = classes.iter().all(|c| c.2);
            let test_class = parent_ok
                && if pytest {
                    name.starts_with("Test") || has_base
                } else {
                    has_base
                };
            classes.push((indent, name.clone(), test_class));
            if test_class {
                let path: Vec<String> = classes.iter().map(|c| c.1.clone()).collect();
                class_lines.insert(path, line_no);
            }
        } else if let Some(rest) = trimmed.strip_prefix("def ") {
            let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
            if !name.starts_with("test") {
                continue;
            }
            match classes.last() {
                Some(class) if class.2 && class.0 < indent => {
                    let path: Vec<String> = classes.iter().map(|c| c.1.clone()).collect();
                    found.push((path, name, line_no));
                }
                None if pytest && indent == 0 => found.push((Vec::new(), name, line_no)),
                _ => {}
            }
        }
    }
    let mut items = Vec::new();
    if found.is_empty() {
        return items;
    }
    let label = file.rsplit('/').next().unwrap_or(file);
    items.push(TestItem::suite(file, label, None).at(file, 1));
    let mut suites = BTreeSet::new();
    let suite_id = |path: &[String]| {
        if path.is_empty() {
            file.to_owned()
        } else {
            format!("{file}::{}", path.join("::"))
        }
    };
    for (path, name, line) in found {
        for n in 1..=path.len() {
            let prefix = &path[..n];
            if suites.insert(prefix.to_vec()) {
                let mut suite = TestItem::suite(
                    suite_id(prefix),
                    prefix[n - 1].clone(),
                    Some(suite_id(&path[..n - 1])),
                );
                if let Some(at) = class_lines.get(prefix) {
                    suite = suite.at(file, *at);
                }
                items.push(suite);
            }
        }
        items.push(
            TestItem::test(
                format!("{}::{name}", suite_id(&path)),
                name,
                Some(suite_id(&path)),
            )
            .at(file, line),
        );
    }
    items
}

/// Split an id into its file and the names below it, refusing anything
/// that is not a project-relative Python file and identifiers.
fn split_id(id: &str) -> Option<(&str, Vec<&str>)> {
    let mut parts = id.split("::");
    let file = parts.next()?;
    let names: Vec<&str> = parts.collect();
    let file_ok = file.ends_with(".py")
        && !file.starts_with('/')
        && !file.starts_with('-')
        && !file.contains('\\')
        && !file.split('/').any(|p| p == ".." || p.is_empty());
    let names_ok = names
        .iter()
        .all(|n| !n.is_empty() && n.chars().all(is_ident));
    (file_ok && names_ok).then_some((file, names))
}

/// A file's dotted module name, from the project root.
fn module_of(file: &str) -> String {
    file.strip_suffix(".py").unwrap_or(file).replace('/', ".")
}

/// A selected file and the names below it.
type Selected = (String, Vec<String>);

/// The selected ids, checked; `None` for everything.
fn selected(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<Option<Vec<Selected>>, ProviderError> {
    let TestSelection::Items(refs) = selection else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for TestRef { id, .. } in refs {
        let (file, names) =
            split_id(id).ok_or_else(|| ProviderError::Invalid("not a Python test id".into()))?;
        if !std::fs::symlink_metadata(project.root.join(file)).is_ok_and(|m| m.is_file()) {
            return Err(ProviderError::Invalid("not a test of this project".into()));
        }
        out.push((
            file.to_owned(),
            names.into_iter().map(str::to_owned).collect(),
        ));
    }
    Ok(Some(out))
}

/// Node ids, or their files when the list would not fit a command line.
fn node_ids(selected: &[(String, Vec<String>)]) -> Vec<String> {
    let ids: Vec<String> = selected
        .iter()
        .map(|(file, names)| {
            std::iter::once(file.clone())
                .chain(names.iter().cloned())
                .collect::<Vec<_>>()
                .join("::")
        })
        .collect();
    if ids.iter().map(|i| i.len() + 1).sum::<usize>() <= MAX_ARGS {
        return ids;
    }
    let files: BTreeSet<String> = selected.iter().map(|(f, _)| f.clone()).collect();
    files.into_iter().collect()
}

fn test_folder(project: &ProjectDescriptor) -> String {
    project
        .targets
        .iter()
        .find(|t| t.kind == TargetKind::Test)
        .and_then(|t| t.package.clone())
        .unwrap_or_else(|| "tests".into())
}

/// The arguments after `python` for a request.
fn args(
    project: &ProjectDescriptor,
    runner: Runner,
    request: &TestRequest,
    report: &Path,
) -> Result<Vec<String>, ProviderError> {
    let pytest_tail = |args: &mut Vec<String>| {
        args.extend([
            "-p".to_owned(),
            "no:cacheprovider".to_owned(),
            // xunit1 reports carry each test's file and line.
            "-o".to_owned(),
            "junit_family=xunit1".to_owned(),
            format!("--junitxml={}", report.display()),
            "-q".to_owned(),
        ]);
    };
    if let TestRequest::Coverage {
        selection,
        folder,
        by_test,
    } = request
    {
        // coverage.py runs the same runner module, measuring branches; its
        // data goes to the host's folder, and the report step writes LCOV.
        let run = args(
            project,
            runner,
            &TestRequest::Run(selection.clone()),
            report,
        )?;
        let mut out = vec![
            "-m".to_owned(),
            "coverage".to_owned(),
            "run".to_owned(),
            format!("--data-file={}", folder.join(COVERAGE_DATA).display()),
            "--branch".to_owned(),
        ];
        out.extend(run);
        if *by_test && runner == Runner::Pytest {
            out.extend(["-p".to_owned(), LINE_TESTS_PLUGIN.to_owned()]);
        }
        return Ok(out);
    }
    if let TestRequest::CoverageReport { folder } = request {
        return Ok(vec![
            "-m".to_owned(),
            "coverage".to_owned(),
            "lcov".to_owned(),
            format!("--data-file={}", folder.join(COVERAGE_DATA).display()),
            "-o".to_owned(),
            folder.join(COVERAGE_REPORT).to_string_lossy().into_owned(),
            // A file that ran but is gone (generated, deleted) is skipped.
            "-i".to_owned(),
        ]);
    }
    match (runner, request) {
        // Answered above.
        (_, TestRequest::Coverage { .. } | TestRequest::CoverageReport { .. }) => {
            Err(ProviderError::Invalid("not a plain test request".into()))
        }
        (Runner::Pytest, TestRequest::List) => Ok(vec![
            "-m".into(),
            "pytest".into(),
            "--collect-only".into(),
            "-q".into(),
            "-p".into(),
            "no:cacheprovider".into(),
        ]),
        (Runner::Unittest, TestRequest::List) => Err(ProviderError::Invalid(
            "unittest cannot list tests without importing them as a run would; \
             the source lists them"
                .into(),
        )),
        (Runner::Pytest, TestRequest::Run(selection)) => {
            let mut args = vec!["-m".to_owned(), "pytest".to_owned()];
            if let Some(selected) = selected(project, selection)? {
                args.extend(node_ids(&selected));
            }
            pytest_tail(&mut args);
            Ok(args)
        }
        (Runner::Unittest, TestRequest::Run(selection)) => {
            let mut args = vec!["-m".to_owned(), "unittest".to_owned()];
            match selected(project, selection)? {
                None => {
                    let folder = test_folder(project);
                    // A test package is imported from the project root; a
                    // plain folder is its own top level, or unittest
                    // refuses to import it (names are then below it).
                    let package = project.root.join(&folder).join("__init__.py").is_file();
                    args.extend([
                        "discover".to_owned(),
                        "-v".to_owned(),
                        "-s".to_owned(),
                        folder,
                    ]);
                    if package {
                        args.extend(["-t".to_owned(), ".".to_owned()]);
                    }
                }
                Some(selected) => {
                    args.push("-v".to_owned());
                    for (file, names) in selected {
                        let mut dotted = module_of(&file);
                        for name in names {
                            dotted.push('.');
                            dotted.push_str(&name);
                        }
                        args.push(dotted);
                    }
                }
            }
            Ok(args)
        }
    }
}

/// coverage.py's data file and the LCOV report, in the host's run folder.
const COVERAGE_DATA: &str = "coverage.data";
const COVERAGE_REPORT: &str = "lcov.info";
/// The pytest plugin that notes which test ran each line, and its file.
const LINE_TESTS_PLUGIN: &str = "sorite_line_tests";
const LINE_TESTS: &str = "line-tests.json";

/// The variables that let pytest find the plugin in `folder`.
fn by_test_env(env: &mut BTreeMap<String, String>, folder: &Path) {
    let before = (env.get("PYTHONPATH").map(Into::into)).or_else(|| std::env::var_os("PYTHONPATH"));
    let before = before.iter().flat_map(std::env::split_paths);
    let all = std::iter::once(folder.to_path_buf()).chain(before);
    if let Ok(all) = std::env::join_paths(all) {
        env.insert("PYTHONPATH".into(), all.to_string_lossy().into_owned());
    }
    // Its newer way of measuring sees only the first test on each line.
    env.insert("COVERAGE_CORE".into(), "ctrace".into());
}

/// A coverage run: coverage.py around the project's runner, then
/// `coverage lcov`.
pub(crate) fn coverage(folder: &Path) -> CoverageSetup {
    CoverageSetup {
        files: vec![(
            format!("{LINE_TESTS_PLUGIN}.py"),
            include_str!("line_tests.py").to_owned(),
        )],
        line_tests: Some(LINE_TESTS.into()),
        reports: vec![folder.join(COVERAGE_REPORT)],
        report_step: true,
        requires: "coverage.py in the project's interpreter (`python -m pip install coverage`)"
            .into(),
    }
}

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<TaskPlan, ProviderError> {
    let runner = runner(&project.root);
    if let TestRequest::CoverageReport { .. } = request {
        return Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: interpreter(project),
                args: args(project, runner, request, Path::new(""))?,
                cwd: project.root.clone(),
                env: python_env(project),
            },
            parser: Box::new(RawOutput),
        });
    }
    let report = results_file();
    let args = args(project, runner, request, &report)?;
    let mut env = python_env(project);
    if let TestRequest::Coverage {
        folder,
        by_test: true,
        ..
    } = request
        && runner == Runner::Pytest
    {
        by_test_env(&mut env, folder);
    }
    Ok(TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program: interpreter(project),
            args,
            cwd: project.root.clone(),
            env,
        },
        parser: Box::new(TestsParser {
            root: project.root.clone(),
            folder: test_folder(project),
            runner: Some(runner),
            listing: matches!(request, TestRequest::List),
            report: (runner == Runner::Pytest && !matches!(request, TestRequest::List))
                .then_some(report),
            ..TestsParser::default()
        }),
    })
}

/// Files that are read, or run, whatever tests are selected.
const DECIDES: [&str; 9] = [
    "conftest.py",
    "pyproject.toml",
    "pytest.ini",
    ".pytest.ini",
    "pytest.toml",
    "setup.cfg",
    "tox.ini",
    "sitecustomize.py",
    "usercustomize.py",
];

/// The tests as an agent may run them (ADR 0118): pytest
/// and unittest run the sources and install nothing.
pub(crate) fn agent_plan(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    variables: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let plan = match request {
        Some(request) => plan(project, request)?,
        None => definition_plan(interpreter(project), &project.root, python_env(project)),
    };
    let mut definition = BuildDefinition::default();
    definition.add_below(&project.root, &|_, _| false, &|name| {
        DECIDES.contains(&name)
    })?;
    // pytest takes its settings from the nearest folder above that has
    // some, and starts at that folder.
    definition.add_above(&project.root, &DECIDES)?;
    definition.add_program("python", &plan.invocation.program, &project.root, variables);
    Ok(AgentTests {
        plan,
        builds: true,
        definition,
    })
}

/// Debugging runs the runner as a module of the selected interpreter.
pub(crate) fn debug_plan(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    let runner = runner(&project.root);
    let args = match runner {
        Runner::Pytest => {
            let mut args = Vec::new();
            if let Some(selected) = selected(project, selection)? {
                args.extend(node_ids(&selected));
            }
            args.extend([
                "-p".to_owned(),
                "no:cacheprovider".to_owned(),
                "-q".to_owned(),
            ]);
            args
        }
        Runner::Unittest => {
            let report = PathBuf::new();
            let mut args = args(
                project,
                runner,
                &TestRequest::Run(selection.clone()),
                &report,
            )?;
            args.drain(..2);
            args
        }
    };
    Ok(TestDebug::Module {
        module: runner.name().to_owned(),
        args,
    })
}

/// The part of a dotted name below the module of `file`.
fn below_module<'a>(dotted: &'a str, file: &str) -> Option<&'a str> {
    let stem = file.rsplit('/').next()?.strip_suffix(".py")?;
    let parts: Vec<&str> = dotted.split('.').collect();
    let at = parts.iter().rposition(|p| *p == stem)?;
    let consumed: usize = parts[..=at].iter().map(|p| p.len() + 1).sum();
    Some(dotted.get(consumed..).unwrap_or(""))
}

/// An id from pytest's report: `file`, `classname` and `name`.
fn junit_id(file: &str, classname: &str, name: &str) -> String {
    let name = name.split('[').next().unwrap_or(name);
    let classes = below_module(classname, file).unwrap_or("");
    let mut id = file.to_owned();
    for class in classes.split('.').filter(|c| !c.is_empty()) {
        id.push_str("::");
        id.push_str(class);
    }
    id.push_str("::");
    id.push_str(name);
    id
}

/// Results from pytest's xunit1 JUnit report, named by id.
pub(crate) fn parse_junit_tests(text: &str) -> Result<Vec<TestResult>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for case in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        let (Some(file), Some(name)) = (case.attribute("file"), case.attribute("name")) else {
            continue;
        };
        let file = file.replace('\\', "/");
        let id = junit_id(&file, case.attribute("classname").unwrap_or(""), name);
        let child = |tag: &str| case.children().find(|n| n.has_tag_name(tag));
        let (outcome, detail) = if let Some(node) = child("failure") {
            (TestOutcome::Failed, Some(node))
        } else if let Some(node) = child("error") {
            // A fixture or collection error: the test did not run.
            (TestOutcome::Errored, Some(node))
        } else if let Some(node) = child("skipped") {
            (TestOutcome::Skipped, Some(node))
        } else {
            (TestOutcome::Passed, None)
        };
        let message = detail
            .and_then(|n| n.attribute("message"))
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        let body = detail
            .and_then(|n| n.text())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        let failing = matches!(outcome, TestOutcome::Failed | TestOutcome::Errored);
        // pytest prints `path/test_x.py:12: AssertionError` in the body.
        let location = body.as_deref().filter(|_| failing).and_then(|body| {
            body.lines().rev().find_map(|l| {
                let (path, rest) = l.split_once(".py:")?;
                let number: u32 = rest.split(':').next()?.trim().parse().ok()?;
                Some((PathBuf::from(format!("{}.py", path.trim())), number))
            })
        });
        let mut result = TestResult::new(id, outcome);
        // `test_add[2-3-5]`
        result.case =
            (name.split_once('[')).map(|(_, c)| c.strip_suffix(']').unwrap_or(c).to_owned());
        result.message =
            message.or_else(|| body.clone().filter(|_| outcome == TestOutcome::Skipped));
        result.location = location;
        result.details = body.filter(|_| failing);
        result.duration = case
            .attribute("time")
            .and_then(|t| t.parse::<f64>().ok())
            .filter(|t| t.is_finite() && *t >= 0.0)
            .map(Duration::from_secs_f64);
        results.push(result);
    }
    Ok(results)
}

/// pytest's `--collect-only -q` line: a node id.
fn collected(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    let (file, rest) = line.split_once("::")?;
    if !file.ends_with(".py") || file.contains(' ') {
        return None;
    }
    let names: Vec<String> = rest
        .split("::")
        .map(|n| n.split('[').next().unwrap_or(n).to_owned())
        .collect();
    names
        .iter()
        .all(|n| !n.is_empty() && n.chars().all(is_ident))
        .then(|| (file.replace('\\', "/"), names))
}

/// Listings, unittest's verbose lines and failure sections, and pytest's
/// report.
#[derive(Debug, Default)]
pub(crate) struct TestsParser {
    root: PathBuf,
    /// The test folder: names of a plain folder's discovery are below it.
    folder: String,
    runner: Option<Runner>,
    listing: bool,
    report: Option<PathBuf>,
    listed: BTreeSet<String>,
    /// unittest: dotted name → outcome, in order; failure details.
    results: Vec<(String, TestOutcome)>,
    section: Option<String>,
    frame: Option<(PathBuf, u32)>,
    details: BTreeMap<String, (String, Option<(PathBuf, u32)>)>,
    module_missing: bool,
}

impl TestsParser {
    /// The id of a unittest dotted name: the longest module prefix that
    /// is a file under the root.
    fn unittest_id(&self, dotted: &str) -> String {
        let parts: Vec<&str> = dotted.split('.').collect();
        for base in ["", self.folder.as_str()] {
            for split in (1..parts.len()).rev() {
                let module = parts[..split].join("/");
                let file = if base.is_empty() {
                    format!("{module}.py")
                } else {
                    format!("{base}/{module}.py")
                };
                if std::fs::symlink_metadata(self.root.join(&file)).is_ok_and(|m| m.is_file()) {
                    let mut id = file;
                    for name in &parts[split..] {
                        id.push_str("::");
                        id.push_str(name);
                    }
                    return id;
                }
            }
        }
        dotted.to_owned()
    }
}

impl OutputParser for TestsParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if line.contains("No module named pytest") {
            self.module_missing = true;
        }
        if self.listing {
            if let Some((file, names)) = collected(line)
                && self.listed.len() < MAX_TEST_ITEMS
            {
                let mut suite = file.clone();
                if self.listed.insert(suite.clone()) {
                    let label = file.rsplit('/').next().unwrap_or(&file).to_owned();
                    out.push(ParsedItem::Discovered(TestItem::suite(&suite, label, None)));
                }
                let (last, classes) = names.split_last().expect("one name at least");
                for class in classes {
                    let id = format!("{suite}::{class}");
                    if self.listed.insert(id.clone()) {
                        out.push(ParsedItem::Discovered(TestItem::suite(
                            &id,
                            class.clone(),
                            Some(suite.clone()),
                        )));
                    }
                    suite = id;
                }
                let id = format!("{suite}::{last}");
                if self.listed.insert(id.clone()) {
                    out.push(ParsedItem::Discovered(TestItem::test(
                        id,
                        last.clone(),
                        Some(suite),
                    )));
                }
            }
            return;
        }
        if self.runner == Some(Runner::Unittest) {
            if let Some((name, outcome)) = unittest_line(line) {
                self.results.push((name, outcome));
                return;
            }
            for prefix in ["FAIL: ", "ERROR: "] {
                if let Some(rest) = line.strip_prefix(prefix) {
                    let name = rest
                        .rsplit_once(" (")
                        .and_then(|(_, inner)| inner.strip_suffix(')'))
                        .unwrap_or(rest)
                        .trim()
                        .to_owned();
                    self.section = Some(name);
                    self.frame = None;
                    return;
                }
            }
            if let Some(name) = self.section.clone() {
                if let Some(frame) = traceback_frame(line) {
                    self.frame = Some(frame);
                } else if !line.starts_with(' ')
                    && !line.starts_with("Traceback")
                    && !line.starts_with('-')
                    && !line.is_empty()
                {
                    self.details
                        .insert(name, (line.to_owned(), self.frame.take()));
                    self.section = None;
                }
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        if self.module_missing {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: PathBuf::new(),
                line: 0,
                column: None,
                severity: TaskSeverity::Error,
                message: "pytest is not installed for the selected interpreter. Install it yourself (for example `python -m pip install pytest` in your environment); Sorite never installs packages.".into(),
            }));
        }
        for (dotted, outcome) in std::mem::take(&mut self.results) {
            let id = self.unittest_id(&dotted);
            let mut result = TestResult::new(id, outcome);
            if let Some((message, location)) = self.details.remove(&dotted) {
                result.message = Some(message);
                if outcome == TestOutcome::Failed {
                    result.location = location;
                }
            }
            out.push(ParsedItem::Test(result));
        }
        let Some(report) = self.report.take() else {
            return;
        };
        let text = std::fs::symlink_metadata(&report)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_JUNIT)
            .and_then(|_| std::fs::read_to_string(&report).ok());
        if let Some(text) = text {
            match parse_junit_tests(&text) {
                Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                Err(err) => out.push(ParsedItem::Malformed(format!("test report: {err}"))),
            }
        }
        if report.starts_with(std::env::temp_dir())
            && report
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("sorite-junit-"))
        {
            let _ = std::fs::remove_file(&report);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PYTEST: &str = r#"import pytest

# def test_commented(): pass

def test_total():
    assert 1 == 1

@pytest.mark.parametrize("x", [
    1,
    2,
])
def test_cases(x):
    s = """
def test_in_string(): pass
"""

class TestCart:
    def test_empty(self):
        pass

    def helper(self):
        pass

    class TestNested:
        def test_deep(self):
            pass

class Helper:
    def test_not_a_test_class(self):
        pass

async def test_async():
    pass
"#;

    #[test]
    fn discovers_pytest_functions_and_classes() {
        let ids: Vec<String> = discover("tests/test_cart.py", "pytest", PYTEST)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            ids,
            [
                "tests/test_cart.py",
                "tests/test_cart.py::test_total",
                "tests/test_cart.py::test_cases",
                "tests/test_cart.py::TestCart",
                "tests/test_cart.py::TestCart::test_empty",
                "tests/test_cart.py::TestCart::TestNested",
                "tests/test_cart.py::TestCart::TestNested::test_deep",
                "tests/test_cart.py::test_async",
            ]
        );
        let items = discover("tests/test_cart.py", "pytest", PYTEST);
        assert_eq!(items[2].line, Some(12));
        assert_eq!(items[3].line, Some(17));
        // unittest: only classes with a base, no bare functions.
        let unit = "import unittest\n\nclass Cart(unittest.TestCase):\n    def test_a(self):\n        pass\n\ndef test_free():\n    pass\n";
        let ids: Vec<String> = discover("t/test_u.py", "unittest", unit)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            ids,
            [
                "t/test_u.py",
                "t/test_u.py::Cart",
                "t/test_u.py::Cart::test_a"
            ]
        );
    }

    #[test]
    fn report_names_become_ids() {
        assert_eq!(
            junit_id(
                "tests/test_cart.py",
                "tests.test_cart.TestCart",
                "test_empty"
            ),
            "tests/test_cart.py::TestCart::test_empty"
        );
        assert_eq!(
            junit_id("tests/test_cart.py", "test_cart", "test_cases[1]"),
            "tests/test_cart.py::test_cases"
        );
        let report = r#"<?xml version="1.0"?><testsuites><testsuite>
<testcase classname="tests.test_cart" name="test_total" file="tests/test_cart.py" line="4" time="0.010" />
<testcase classname="tests.test_cart" name="test_cases[2]" file="tests/test_cart.py" line="11" time="0.001"><failure message="assert 2 == 1">x = 2
tests/test_cart.py:13: AssertionError</failure></testcase>
<testcase classname="tests.test_cart.TestCart" name="test_empty" file="tests/test_cart.py" line="17"><skipped message="later" /></testcase>
<testcase classname="tests.test_cart" name="test_fixture" file="tests/test_cart.py" line="30"><error message="fixture 'db' not found">E fixture 'db' not found</error></testcase>
</testsuite></testsuites>"#;
        let results = parse_junit_tests(report).unwrap();
        let got: Vec<(&str, TestOutcome)> = results
            .iter()
            .map(|r| (r.name.as_str(), r.outcome))
            .collect();
        assert_eq!(
            got,
            [
                ("tests/test_cart.py::test_total", TestOutcome::Passed),
                ("tests/test_cart.py::test_cases", TestOutcome::Failed),
                (
                    "tests/test_cart.py::TestCart::test_empty",
                    TestOutcome::Skipped
                ),
                ("tests/test_cart.py::test_fixture", TestOutcome::Errored),
            ]
        );
        assert_eq!(results[0].case, None);
        assert_eq!(results[1].case.as_deref(), Some("2"));
        assert_eq!(results[0].duration, Some(Duration::from_millis(10)));
        assert_eq!(
            results[1].location,
            Some((PathBuf::from("tests/test_cart.py"), 13))
        );
        assert_eq!(results[2].message.as_deref(), Some("later"));
    }

    #[test]
    fn ids_are_checked_and_listings_read() {
        assert!(split_id("../x.py::t").is_none());
        assert!(split_id("x.py::t[1]").is_none());
        assert!(split_id("-x.py").is_none());
        assert!(split_id("x.py::a b").is_none());
        assert_eq!(split_id("a/x.py::C::t"), Some(("a/x.py", vec!["C", "t"])));
        assert_eq!(
            collected("tests/test_cart.py::TestCart::test_empty[a-b]"),
            Some((
                "tests/test_cart.py".into(),
                vec!["TestCart".into(), "test_empty".into()]
            ))
        );
        assert_eq!(collected("3 tests collected in 0.01s"), None);
        assert_eq!(module_of("tests/test_cart.py"), "tests.test_cart");
        assert_eq!(
            below_module("tests.test_cart.TestCart", "tests/test_cart.py"),
            Some("TestCart")
        );
    }
}
