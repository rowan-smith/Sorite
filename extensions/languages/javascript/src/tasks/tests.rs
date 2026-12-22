use super::*;
use crate::providers::tests::{discover, shop, write};

fn ids(project: &ProjectDescriptor) -> Vec<String> {
    JsTasks::new()
        .tasks(project)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn resolve(project: &ProjectDescriptor, id: &str) -> Result<TaskPlan, ProviderError> {
    let tasks = JsTasks::new();
    let descriptor = TaskDescriptor {
        id: id.into(),
        label: String::new(),
        provider: tasks.id.clone(),
        project: project.id.clone(),
        target: None,
        action: TaskAction::Run,
    };
    tasks.resolve_task(project, &descriptor)
}

fn parse(parser: &mut JsParser, lines: &str) -> Vec<ParsedItem> {
    let mut out = Vec::new();
    for line in lines.lines() {
        parser.line(OutputStream::Stdout, line, &mut out);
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

/// The shop workspace with TypeScript, Vitest and Jest "installed" (their
/// manifests and entry scripts, as a package manager lays them out).
fn installed_shop(root: &Path) {
    shop(root);
    write(
        root,
        "node_modules/typescript/package.json",
        r#"{"name":"typescript","version":"5.9.3","bin":{"tsc":"./bin/tsc"}}"#,
    );
    write(root, "node_modules/typescript/lib/tsc.js", "");
    write(
        root,
        "apps/web/node_modules/vitest/package.json",
        r#"{"name":"vitest","version":"3.2.4","bin":{"vitest":"./vitest.mjs"}}"#,
    );
    write(
        root,
        "apps/api/node_modules/jest/package.json",
        r#"{"name":"jest","version":"30.2.0","bin":"./bin/jest.js"}"#,
    );
}

#[test]
fn workspace_tasks_use_its_package_manager_and_installed_tools() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    installed_shop(root);
    let project = &discover(root)[0];
    assert_eq!(
        ids(project),
        [
            "install",
            "tsc:build",
            "script:.:build",
            "script:.:lint",
            "script:apps/api:start",
            "script:apps/api:test",
            "test:apps/api",
            "script:apps/web:dev",
            "script:apps/web:test",
            "test:apps/web",
            "tsc:check:apps/web",
            "tsc:check:packages/core",
            "node:run:apps/api/src/main.js",
        ]
    );
    let plan = resolve(project, "script:apps/web:dev").unwrap();
    assert_eq!(plan.invocation.program, Path::new("pnpm"));
    assert_eq!(plan.invocation.args, ["run", "dev"]);
    assert_eq!(plan.invocation.cwd, root.join("apps/web"));
    let plan = resolve(project, "install").unwrap();
    assert_eq!(
        (
            plan.invocation.program.to_str(),
            plan.invocation.args.as_slice()
        ),
        (Some("pnpm"), &["install".to_owned()][..])
    );

    let tsc = root
        .join("node_modules")
        .join("typescript")
        .join("lib")
        .join("tsc.js")
        .to_string_lossy()
        .into_owned();
    let plan = resolve(project, "tsc:build").unwrap();
    assert_eq!(plan.invocation.program, Path::new("node"));
    assert_eq!(
        plan.invocation.args,
        [tsc.as_str(), "-b", "--pretty", "false"]
    );
    let plan = resolve(project, "tsc:check:packages/core").unwrap();
    assert_eq!(
        plan.invocation.args[1..],
        ["--noEmit", "--pretty", "false", "-p", "tsconfig.json"]
    );
    assert_eq!(plan.invocation.cwd, root.join("packages/core"));

    let plan = resolve(project, "test:apps/web").unwrap();
    assert_eq!(
        plan.invocation.args[0],
        root.join("apps/web")
            .join("node_modules")
            .join("vitest")
            .join("vitest.mjs")
            .to_string_lossy()
    );
    assert!(
        plan.invocation
            .args
            .iter()
            .any(|a| a.starts_with("--outputFile.junit="))
    );
    let plan = resolve(project, "test:apps/api").unwrap();
    assert_eq!(
        plan.invocation.args[0],
        root.join("apps/api")
            .join("node_modules")
            .join("jest")
            .join("bin")
            .join("jest.js")
            .to_string_lossy()
    );
    assert!(
        plan.invocation
            .args
            .contains(&"--testLocationInResults".to_owned())
    );

    let plan = resolve(project, "node:run:apps/api/src/main.js").unwrap();
    assert_eq!(
        plan.invocation.args,
        [
            "--enable-source-maps".to_owned(),
            root.join("apps/api/src/main.js")
                .to_string_lossy()
                .into_owned()
        ]
    );
}

#[test]
fn ids_cannot_name_anything_discovery_did_not_find() {
    let dir = tempfile::tempdir().unwrap();
    installed_shop(dir.path());
    let project = &discover(dir.path())[0];
    for id in [
        "script:apps/web:missing",
        "script:../outside:dev",
        "script:apps/web",
        "test:packages/core",
        "tsc:check:apps/api",
        "node:run:/etc/passwd",
        "node:run:apps/api/src/../../../x.js",
        "npm:exec",
    ] {
        assert!(
            matches!(resolve(project, id), Err(ProviderError::Invalid(_))),
            "{id} must be refused"
        );
    }
}

#[test]
fn missing_tools_are_explained_and_never_installed() {
    let dir = tempfile::tempdir().unwrap();
    shop(dir.path());
    let project = &discover(dir.path())[0];
    let Err(ProviderError::Failed(why)) = resolve(project, "tsc:build") else {
        panic!("TypeScript is not installed")
    };
    assert!(why.contains("never installs"), "{why}");
    let Err(ProviderError::Failed(why)) = resolve(project, "test:apps/web") else {
        panic!("vitest is not installed")
    };
    assert!(
        why.contains("vitest is declared but not installed"),
        "{why}"
    );
}

#[test]
fn npm_without_lock_and_typescript_files_with_and_without_tsx() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "package.json",
        r#"{"name":"tool","main":"main.ts","scripts":{"test:unit":"node --test"}}"#,
    );
    write(root, "main.ts", "console.log(1 as number)\n");
    let project = &discover(root)[0];
    assert_eq!(
        ids(project),
        ["install", "script:.:test:unit", "node:run:main.ts"]
    );
    assert_eq!(
        resolve(project, "script:.:test:unit")
            .unwrap()
            .invocation
            .program,
        Path::new("npm")
    );
    let plan = resolve(project, "node:run:main.ts").unwrap();
    assert_eq!(
        plan.invocation.args[..2],
        ["--enable-source-maps", "--experimental-strip-types"]
    );
    write(
        root,
        "node_modules/tsx/package.json",
        r#"{"name":"tsx","bin":{"tsx":"./dist/cli.mjs"}}"#,
    );
    let plan = resolve(project, "node:run:main.ts").unwrap();
    assert_eq!(
        plan.invocation.args[0],
        root.join("node_modules")
            .join("tsx")
            .join("dist")
            .join("cli.mjs")
            .to_string_lossy()
    );
    assert_eq!(script_action("test:unit"), TaskAction::Test);
    assert_eq!(script_action("typecheck"), TaskAction::Check);
    assert_eq!(script_action("dev"), TaskAction::Run);
}

#[test]
fn tsc_and_eslint_problems() {
    // An absolute root on every platform (ESLint prints absolute paths).
    let w = PathBuf::from(if cfg!(windows) { "C:\\w" } else { "/w" });
    let core = w.join("packages").join("core");
    let lint = w.join("lint").join("a.js");
    let mut parser = JsParser::new(w.clone());
    parser.cwd = core.clone();
    // As TypeScript 5.9 and ESLint 9 print them.
    let items = parse(
        &mut parser,
        &format!(
            "src/bad.ts(1,14): error TS2322: Type 'string' is not assignable to type 'number'.\n\
             src/a.ts:3:7 - warning TS6133: 'x' is declared but its value is never read.\n\
             \n\
             {}\n\
             \x20 1:7  error    'unused' is assigned a value but never used  no-unused-vars\n\
             \x20 2:1  warning  'foo' is not defined                         no-undef\n\
             \n\
             \u{2716} 2 problems (1 error, 1 warning)\n",
            lint.display()
        ),
    );
    let shown = |p: PathBuf| p.to_string_lossy().into_owned();
    assert_eq!(
        diagnostics(&items),
        [
            (
                shown(core.join("src/bad.ts")),
                1,
                Some(14),
                TaskSeverity::Error,
                "Type 'string' is not assignable to type 'number'. (TS2322)".into()
            ),
            (
                shown(core.join("src/a.ts")),
                3,
                Some(7),
                TaskSeverity::Warning,
                "'x' is declared but its value is never read. (TS6133)".into()
            ),
            (
                shown(lint.clone()),
                1,
                Some(7),
                TaskSeverity::Error,
                "'unused' is assigned a value but never used (no-unused-vars)".into()
            ),
            (
                shown(lint),
                2,
                Some(1),
                TaskSeverity::Warning,
                "'foo' is not defined (no-undef)".into()
            ),
        ]
    );
}

#[test]
fn uncaught_errors_point_at_the_source_through_source_maps() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // `tsc --sourceMap` output of the test in crate::sourcemap.
    write(
        root,
        "dist/index.js",
        "\"use strict\";\nObject.defineProperty(exports, \"__esModule\", { value: true });\nexports.addVat = addVat;\nexports.failing = failing;\nfunction addVat(net, rate = 0.2) {\n    return Math.round(net * (1 + rate) * 100) / 100;\n}\nfunction failing() {\n    throw new Error(\"core failed\");\n}\n//# sourceMappingURL=index.js.map",
    );
    write(root, "dist/index.js.map", crate::sourcemap::TEST_MAP);
    let js = root.join("dist/index.js");
    let mut parser = JsParser::new(root.into());
    // As Node 22 prints an uncaught error without --enable-source-maps.
    let output = format!(
        "{js}:9\n    throw new Error(\"core failed\");\n    ^\n\nError: core failed\n    at Object.failing ({js}:9:11)\n    at Object.<anonymous> ({run}:1:28)\n    at Module._compile (node:internal/modules/cjs/loader:1781:14)\n",
        js = js.display(),
        run = root.join("run.js").display()
    );
    let found = diagnostics(&parse(&mut parser, &output));
    assert_eq!(
        found,
        [(
            root.join("src")
                .join("index.ts")
                .to_string_lossy()
                .into_owned(),
            6,
            Some(9),
            TaskSeverity::Error,
            "Error: core failed".into()
        )]
    );
    // A dependency's frame is skipped for the first frame of the project.
    let mut parser = JsParser::new(root.into());
    let output = format!(
        "TypeError [ERR_INVALID_ARG_TYPE]: bad\n    at x ({dep}:1:1)\n    at y ({own}:4:2)\n",
        dep = root.join("node_modules/lib/index.js").display(),
        own = root.join("main.js").display()
    );
    let found = diagnostics(&parse(&mut parser, &output));
    assert_eq!(found[0].0, root.join("main.js").to_string_lossy());
    assert_eq!((found[0].1, found[0].2), (4, Some(2)));
}

#[test]
fn a_development_server_address_is_noted_once() {
    let mut parser = JsParser::new("/w".into());
    parser.dev_server = true;
    let items = parse(
        &mut parser,
        "  VITE v7.0.0  ready in 300 ms\n  ➜  Local:   http://localhost:5173/\n  ➜  Local:   http://localhost:5174/\n",
    );
    let found = diagnostics(&items);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].4, "development server at http://localhost:5173/");
}

/// Vitest 3.2's JUnit report (trimmed of timings).
const VITEST_JUNIT: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<testsuites name="vitest tests" tests="2" failures="1" errors="0">
    <testsuite name="src/price.test.ts" tests="2" failures="1" errors="0" skipped="0">
        <testcase classname="src/price.test.ts" name="vat &gt; adds twenty percent">
        </testcase>
        <testcase classname="src/price.test.ts" name="vat &gt; is wrong on purpose">
            <failure message="expected 12 to be 13 // Object.is equality" type="AssertionError">
AssertionError: expected 12 to be 13 // Object.is equality

- Expected
+ Received

- 13
+ 12

 ❯ src/price.test.ts:9:24
            </failure>
        </testcase>
    </testsuite>
</testsuites>"#;

/// Jest 30's `--json --testLocationInResults` report (trimmed).
const JEST_JSON: &str = r#"{"testResults": [{"name": "/w/apps/api/src/main.test.js", "status": "failed", "message": "", "assertionResults": [{"fullName": "sums prices", "status": "passed", "location": {"column": 1, "line": 2}, "failureMessages": []}, {"fullName": "fails on purpose", "status": "failed", "location": {"column": 1, "line": 3}, "failureMessages": ["Error: expect(received).toBe(expected) // Object.is equality\n\nExpected: 1\nReceived: 0\n    at Object.toBe (/w/apps/api/src/main.test.js:3:52)"]}]}]}"#;

#[test]
fn test_reports_become_results_and_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("r.xml");
    std::fs::write(&report, VITEST_JUNIT).unwrap();
    let mut parser = JsParser::new("/w".into());
    parser.cwd = "/w/apps/web".into();
    parser.report = Some((Report::Junit, report.clone()));
    let results: Vec<TestResult> = parse(&mut parser, "")
        .into_iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(!report.exists(), "the report is temporary");
    assert_eq!(results.len(), 2);
    assert_eq!(
        results[0].name,
        "src/price.test.ts > vat > adds twenty percent"
    );
    assert_eq!(results[0].outcome, TestOutcome::Passed);
    assert_eq!(results[1].outcome, TestOutcome::Failed);
    assert_eq!(
        results[1].location,
        Some(("/w/apps/web/src/price.test.ts".into(), 9))
    );

    let jest = parse_jest(JEST_JSON).unwrap();
    assert_eq!(
        jest.iter()
            .map(|t| (t.name.as_str(), t.outcome))
            .collect::<Vec<_>>(),
        [
            ("sums prices", TestOutcome::Passed),
            ("fails on purpose", TestOutcome::Failed)
        ]
    );
    assert_eq!(
        jest[1].location,
        Some(("/w/apps/api/src/main.test.js".into(), 3))
    );
    assert!(parse_jest("{}").is_err());
    assert!(parse_junit("<testsuites><testcase", Path::new("/")).is_err());
    let syntax = parse_jest(r#"{"testResults":[{"name":"/w/x.test.js","status":"failed","message":"SyntaxError","assertionResults":[]}]}"#).unwrap();
    assert_eq!(syntax[0].outcome, TestOutcome::Failed);
}

/// A workspace analysis runs only reading checks: never a `format` or
/// `lint:fix` script (P4-016).
#[test]
fn only_checking_scripts_are_analysis_tasks() {
    let t = JsTasks::new();
    let check = TaskAction::Check;
    assert!(t.is_analysis_task("script:.:lint", check));
    assert!(t.is_analysis_task("script:packages/web:typecheck", check));
    assert!(t.is_analysis_task("tsc:check:packages/web", check));
    assert!(!t.is_analysis_task("script:.:format", check));
    assert!(!t.is_analysis_task("script:.:lint:fix", check));
    assert!(!t.is_analysis_task("script:.:build", TaskAction::Build));
}
