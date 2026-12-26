//! C and C++ tests (Phase 3 026): CTest, with GoogleTest and Catch2 tests
//! found in the source.
//!
//! **Ids** are CTest test names, which is what `gtest_discover_tests`
//! (`Suite.Name`), `catch_discover_tests` (the test case name) and
//! `add_test(NAME …)` produce, so static discovery, CTest's listing and
//! its results agree. Suites: a source file (`tests/cart_test.cpp`), a
//! GoogleTest suite in it (`tests/cart_test.cpp::Cart`) and the
//! `CMakeLists.txt` that declares `add_test` tests.
//!
//! Tests run with CTest in the Debug build folder, against what was last
//! built: build first. Prefixes set with `TEST_PREFIX`, parametrised
//! GoogleTest instances and names CMake computes are known only from
//! the listing and results. Debugging runs the test executable, which
//! CTest knows only after a build: not supported from here yet.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::providers::{System, build_dir};
use crate::tasks::{CppParser, ctest_report, report_path};
use ide_language_api::build_definition::{
    AgentTests, BuildDefinition, BuildVariables, definition_plan,
};
use ide_language_api::prelude::*;
use ide_language_api::testing::{
    CodeSyntax, MAX_TEST_ITEMS, TestFile, TestRef, code_only, string_at,
};

const CPP: CodeSyntax = CodeSyntax {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: false,
    quotes: &['"', '\''],
    triple_quotes: false,
    rust: false,
};

/// Longest `-R` expression before a selection runs everything.
const MAX_PATTERN: usize = 8 * 1024;
/// The most CTest listing output kept.
const MAX_LISTING: usize = 8 * 1024 * 1024;

const SOURCES: &[&str] = &[".cpp", ".cc", ".cxx", ".c++", ".c"];

/// Source files and CMake files that may declare tests.
pub(crate) fn test_files(
    project: &ProjectDescriptor,
    snapshot: &WorkspaceSnapshot,
) -> Vec<TestFile> {
    if System::of(project) != Some(System::Cmake) {
        return Vec::new();
    }
    snapshot
        .files()
        .filter(|e| {
            let name = e.file_name();
            name == "CMakeLists.txt" || SOURCES.iter().any(|s| name.ends_with(s))
        })
        .filter(|e| {
            !e.path
                .split('/')
                .any(|p| p.starts_with('.') || p.starts_with("build") || p == "_deps")
        })
        .map(|e| TestFile {
            path: e.path.clone(),
            context: String::new(),
        })
        .collect()
}

/// `add_test(NAME x …)` and the older `add_test(x …)` in a CMake file.
fn cmake_tests(file: &str, text: &str) -> Vec<TestItem> {
    let mut items = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let code = line.split('#').next().unwrap_or(line);
        let lower = code.to_ascii_lowercase();
        let Some(at) = lower.find("add_test(") else {
            continue;
        };
        let args: Vec<&str> = code[at + "add_test(".len()..]
            .split(|c: char| c.is_whitespace() || c == ')')
            .filter(|a| !a.is_empty())
            .collect();
        let name = match args.as_slice() {
            ["NAME", name, ..] => *name,
            [name, ..] if *name != "NAME" => *name,
            _ => continue,
        };
        let name = name.trim_matches('"');
        // Computed names are known from the listing.
        if name.is_empty() || name.contains("${") {
            continue;
        }
        items.push(TestItem::test(name, name, Some(file.to_owned())).at(file, number as u32 + 1));
    }
    items
}

/// The macro's arguments after `(` at `start` of `line`, split at top
/// level commas.
fn macro_args(line: &str, start: usize) -> Vec<String> {
    let mut args = Vec::new();
    let mut level = 0;
    let mut current = String::new();
    for c in line[start..].chars() {
        match c {
            '(' => {
                level += 1;
                if level > 1 {
                    current.push(c);
                }
            }
            ')' => {
                level -= 1;
                if level == 0 {
                    args.push(current.trim().to_owned());
                    return args;
                }
                current.push(c);
            }
            ',' if level == 1 => {
                args.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    args
}

/// The tests a file declares.
pub(crate) fn discover(file: &str, text: &str) -> Vec<TestItem> {
    if file.rsplit('/').next() == Some("CMakeLists.txt") {
        let mut items = cmake_tests(file, text);
        if !items.is_empty() {
            items.insert(0, TestItem::suite(file, file, None));
        }
        return items;
    }
    let code = code_only(text, &CPP, false);
    let original: Vec<&str> = text.lines().collect();
    let mut found: Vec<(Option<String>, String, u32)> = Vec::new();
    for (number, line) in code.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let name_end = trimmed
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(trimmed.len());
        let word = &trimmed[..name_end];
        let open = trimmed[name_end..].trim_start();
        if !open.starts_with('(') {
            continue;
        }
        let at = indent + name_end + (trimmed[name_end..].len() - open.len());
        let line_no = number as u32 + 1;
        match word {
            // GoogleTest: `TEST(Suite, Name)` and fixtures.
            "TEST" | "TEST_F" | "GTEST_TEST" | "TYPED_TEST" => {
                let args = macro_args(line, at);
                if let [suite, name] = args.as_slice()
                    && !suite.is_empty()
                    && !name.is_empty()
                    && suite
                        .chars()
                        .chain(name.chars())
                        .all(|c| c.is_alphanumeric() || c == '_')
                {
                    found.push((Some(suite.clone()), format!("{suite}.{name}"), line_no));
                }
            }
            // Catch2: `TEST_CASE("name", "[tags]")`.
            "TEST_CASE" | "SCENARIO" | "TEST_CASE_METHOD" => {
                let Some(source) = original.get(number) else {
                    continue;
                };
                // The first string literal after `(` (TEST_CASE_METHOD
                // names its fixture first).
                let Some(quote) = source[at.min(source.len())..].find('"') else {
                    continue;
                };
                let Some((title, _)) = string_at(source, at + quote) else {
                    continue;
                };
                let title = if word == "SCENARIO" {
                    format!("Scenario: {title}")
                } else {
                    title
                };
                if !title.is_empty() {
                    found.push((None, title, line_no));
                }
            }
            _ => {}
        }
    }
    let mut items = Vec::new();
    if found.is_empty() {
        return items;
    }
    let label = file.rsplit('/').next().unwrap_or(file);
    items.push(TestItem::suite(file, label, None).at(file, 1));
    let mut suites = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for (suite, name, line) in found {
        let parent = match suite {
            Some(suite) => {
                let id = format!("{file}::{suite}");
                if suites.insert(id.clone()) {
                    items.push(TestItem::suite(&id, suite, Some(file.to_owned())).at(file, line));
                }
                id
            }
            None => file.to_owned(),
        };
        if seen.insert(name.clone()) {
            let label = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(_, n)| n)
                .to_owned();
            items.push(TestItem::test(name, label, Some(parent)).at(file, line));
        }
    }
    items
}

/// A regular expression matching `text` literally.
fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A file suite: the tests its source declares, read again.
fn tests_of_file(project: &ProjectDescriptor, file: &str) -> Option<Vec<String>> {
    if file.starts_with('/') || file.split('/').any(|p| p == ".." || p.is_empty()) {
        return None;
    }
    let path = project.root.join(file);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > ide_language_api::testing::MAX_TEST_SOURCE as u64 {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    Some(
        discover(file, &text)
            .into_iter()
            .filter(|i| i.kind == TestKind::Test)
            .map(|i| i.id)
            .collect(),
    )
}

/// The `-R` expression for a selection; `None` runs everything.
fn pattern(
    project: &ProjectDescriptor,
    selection: &TestSelection,
) -> Result<Option<String>, ProviderError> {
    let TestSelection::Items(refs) = selection else {
        return Ok(None);
    };
    let mut parts = BTreeSet::new();
    for TestRef { id, kind } in refs {
        if id.is_empty() || id.len() > ide_language_api::testing::MAX_TEST_ID {
            return Err(ProviderError::Invalid("not a test id".into()));
        }
        match kind {
            TestKind::Test => {
                parts.insert(format!("^{}$", literal(id)));
            }
            TestKind::Suite => match id.split_once("::") {
                // A GoogleTest suite: `Suite.` and its tests.
                Some((_, suite)) => {
                    parts.insert(format!("^{}\\.", literal(suite)));
                }
                None => {
                    let tests = tests_of_file(project, id).ok_or_else(|| {
                        ProviderError::Invalid("not a test file of this project".into())
                    })?;
                    parts.extend(tests.iter().map(|t| format!("^{}$", literal(t))));
                }
            },
        }
    }
    if parts.is_empty() {
        return Err(ProviderError::Invalid(
            "no tests are known in the selection".into(),
        ));
    }
    let joined = parts.into_iter().collect::<Vec<_>>().join("|");
    // Too long for a command line: everything runs, and the core keeps
    // only what was asked for.
    Ok((joined.len() <= MAX_PATTERN).then_some(joined))
}

fn build_folder(project: &ProjectDescriptor) -> Result<PathBuf, ProviderError> {
    if System::of(project) != Some(System::Cmake) {
        return Err(ProviderError::Invalid(
            "tests run through CTest; this project does not build with CMake".into(),
        ));
    }
    let dir = build_dir("Debug").expect("Debug is a configuration");
    let build = project.root.join(dir);
    if !build.join("CTestTestfile.cmake").is_file() {
        return Err(ProviderError::Failed(format!(
            "the Debug build has no tests yet: run “CMake: configure Debug ({dir})” and “CMake: build Debug” first"
        )));
    }
    Ok(build)
}

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &TestRequest,
) -> Result<TaskPlan, ProviderError> {
    let build = build_folder(project)?;
    if let TestRequest::CoverageReport { folder } = request {
        // gcovr reads the counters the instrumented tests left next to
        // the objects and writes Cobertura XML.
        return Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: PathBuf::from("gcovr"),
                args: vec![
                    "--root".to_owned(),
                    project.root.to_string_lossy().into_owned(),
                    "--cobertura".to_owned(),
                    folder.join(COVERAGE_REPORT).to_string_lossy().into_owned(),
                    build.to_string_lossy().into_owned(),
                ],
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(RawOutput),
        });
    }
    let mut args = vec![
        "--test-dir".to_owned(),
        build.to_string_lossy().into_owned(),
        "-C".to_owned(),
        "Debug".to_owned(),
    ];
    let mut inner = CppParser::new(project.root.clone());
    inner.cwd = build.clone();
    let listing = matches!(request, TestRequest::List);
    match request {
        TestRequest::List => args.push("--show-only=json-v1".to_owned()),
        TestRequest::CoverageReport { .. } => {
            return Err(ProviderError::Invalid("answered above".into()));
        }
        TestRequest::Run(selection) | TestRequest::Coverage { selection, .. } => {
            let report = report_path("ctest");
            inner.report = Some(ctest_report(report.clone()));
            args.extend([
                "--output-on-failure".to_owned(),
                "--output-junit".to_owned(),
                report.to_string_lossy().into_owned(),
            ]);
            if let Some(pattern) = pattern(project, selection)? {
                args.extend(["-R".to_owned(), pattern]);
            }
        }
    }
    Ok(TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program: PathBuf::from("ctest"),
            args,
            cwd: project.root.clone(),
            env: Default::default(),
        },
        parser: Box::new(TestsParser {
            inner,
            listing,
            stdout: String::new(),
            cut: false,
        }),
    })
}

/// The tests as an agent may run them (ADR 0118): CTest starts
/// programs built before, so a run says nothing about a change made since
/// (`builds` is false).
pub(crate) fn agent_plan(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    variables: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let build = build_folder(project)?;
    let plan = match request {
        Some(request) => plan(project, request)?,
        None => definition_plan("ctest", &project.root, Default::default()),
    };
    let mut definition = BuildDefinition::default();
    // Which programs CTest starts, folder by folder.
    definition.add_below(&build, &|_, _| false, &|name| {
        name.ends_with(".cmake") && name.contains("est") || name == "CTestCustom.ctest"
    })?;
    definition.add_program(
        "ctest",
        std::path::Path::new("ctest"),
        &project.root,
        variables,
    );
    // It makes the coverage report. Named also when none is asked for: the
    // person approves test runs, not one with it and one without.
    definition.add_program(
        "gcovr",
        std::path::Path::new("gcovr"),
        &project.root,
        variables,
    );
    Ok(AgentTests {
        plan,
        builds: false,
        definition,
    })
}

/// gcovr's report in the host's folder.
const COVERAGE_REPORT: &str = "coverage.cobertura.xml";

/// A coverage run: CTest runs the instrumented tests, then gcovr reports.
/// The Debug build must be configured with coverage flags; Sorite does not
/// change the project's build.
pub(crate) fn coverage(
    project: &ProjectDescriptor,
    folder: &std::path::Path,
) -> Result<ide_language_api::testing::CoverageSetup, ProviderError> {
    build_folder(project)?;
    Ok(ide_language_api::testing::CoverageSetup {
        reports: vec![folder.join(COVERAGE_REPORT)],
        report_step: true,
        requires: "gcovr (`python -m pip install gcovr`) and a Debug build configured with coverage flags (for example `-DCMAKE_C_FLAGS=--coverage -DCMAKE_CXX_FLAGS=--coverage`)".into(),
        ..Default::default()
    })
}

pub(crate) fn debug_plan(
    _project: &ProjectDescriptor,
    _selection: &TestSelection,
) -> Result<TestDebug, ProviderError> {
    Err(ProviderError::Invalid(
        "debugging C and C++ tests is not supported yet: debug the test executable's run \
         configuration instead"
            .into(),
    ))
}

/// CTest's `--show-only=json-v1` listing.
fn listing(text: &str) -> Result<Vec<TestItem>, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("CTest listing: {e}"))?;
    Ok(json
        .get("tests")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .filter(|n| !n.is_empty() && n.len() <= ide_language_api::testing::MAX_TEST_ID)
        .take(MAX_TEST_ITEMS)
        .map(|n| TestItem::test(n, n.rsplit_once('.').map_or(n, |(_, l)| l), None))
        .collect())
}

/// CTest's output and report, or its listing.
#[derive(Debug)]
pub(crate) struct TestsParser {
    inner: CppParser,
    listing: bool,
    stdout: String,
    cut: bool,
}

impl OutputParser for TestsParser {
    fn line(&mut self, stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if self.listing {
            if stream == OutputStream::Stdout {
                if self.stdout.len() + line.len() < MAX_LISTING {
                    self.stdout.push_str(line);
                    self.stdout.push('\n');
                } else {
                    self.cut = true;
                }
            }
            return;
        }
        self.inner.line(stream, line, out);
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        if self.listing {
            if self.cut {
                out.push(ParsedItem::Malformed(
                    "the CTest listing was too large".into(),
                ));
                return;
            }
            match listing(&self.stdout) {
                Ok(items) => out.extend(items.into_iter().map(ParsedItem::Discovered)),
                Err(err) => out.push(ParsedItem::Malformed(err)),
            }
            return;
        }
        let mut items = Vec::new();
        self.inner.finish(&mut items);
        for item in items {
            out.push(match item {
                // The failure text's first line is the message; all of it
                // is kept as details.
                ParsedItem::Test(mut result) => {
                    if let Some(text) = result.message.take() {
                        result.message = crate::tasks::failure_line(&text)
                            .or_else(|| {
                                text.lines()
                                    .find(|l| l.contains("Failure") || l.contains("FAILED"))
                            })
                            .or_else(|| text.lines().find(|l| !l.trim().is_empty()))
                            .map(|l| l.trim().to_owned());
                        result.details = Some(text);
                    }
                    ParsedItem::Test(result)
                }
                other => other,
            });
        }
    }
}

/// CTest's report gives seconds as text.
pub(crate) fn seconds(text: &str) -> Option<Duration> {
    text.parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(Duration::from_secs_f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_googletest_catch2_and_cmake_tests() {
        let gtest = "#include <gtest/gtest.h>\n\n// TEST(Commented, Out) {}\nTEST(Cart, Adds) {\n  EXPECT_EQ(1 + 1, 2);\n}\n\nTEST_F(CartFixture, Empty) {}\nconst char* s = \"TEST(In, String)\";\n";
        let ids: Vec<String> = discover("tests/cart_test.cpp", gtest)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(
            ids,
            [
                "tests/cart_test.cpp",
                "tests/cart_test.cpp::Cart",
                "Cart.Adds",
                "tests/cart_test.cpp::CartFixture",
                "CartFixture.Empty",
            ]
        );
        let catch = "#include <catch2/catch_test_macros.hpp>\n\nTEST_CASE(\"adds two numbers\", \"[cart]\") {\n  REQUIRE(1 + 1 == 2);\n}\nSCENARIO(\"empty carts\") {}\n";
        let items = discover("tests/catch.cpp", catch);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "tests/catch.cpp",
                "adds two numbers",
                "Scenario: empty carts"
            ]
        );
        assert_eq!(items[1].line, Some(3));
        let cmake = "add_executable(t t.cpp)\nadd_test(NAME smoke COMMAND t)\nadd_test(legacy t --x) # old form\nadd_test(NAME ${computed} COMMAND t)\n";
        let ids: Vec<String> = discover("CMakeLists.txt", cmake)
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, ["CMakeLists.txt", "smoke", "legacy"]);
    }

    #[test]
    fn patterns_and_listing() {
        assert_eq!(literal("Cart.Adds"), "Cart\\.Adds");
        assert_eq!(literal("a (b)"), "a \\(b\\)");
        let items =
            listing(r#"{"kind":"ctestInfo","tests":[{"name":"Cart.Adds"},{"name":"smoke"}]}"#)
                .unwrap();
        assert_eq!(items[0].id, "Cart.Adds");
        assert_eq!(items[0].label, "Adds");
        assert_eq!(items[1].id, "smoke");
        assert_eq!(seconds("0.25"), Some(Duration::from_millis(250)));
    }
}
