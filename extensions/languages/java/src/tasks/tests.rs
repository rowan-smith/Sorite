use super::*;
use crate::providers::tests::{discover, maven_shop, write};

fn ids(project: &ProjectDescriptor) -> Vec<String> {
    JavaTasks::new()
        .tasks(project)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn resolve(project: &ProjectDescriptor, id: &str) -> Result<TaskPlan, ProviderError> {
    let tasks = JavaTasks::new();
    let descriptor = TaskDescriptor {
        id: id.into(),
        label: String::new(),
        provider: tasks.id.clone(),
        project: project.id.clone(),
        target: None,
        action: TaskAction::Build,
    };
    tasks.resolve_task(project, &descriptor)
}

#[test]
fn maven_tasks_build_test_modules_and_run_spring_boot_and_plain_mains() {
    let dir = tempfile::tempdir().unwrap();
    maven_shop(dir.path());
    let project = &discover(dir.path())[0];
    assert_eq!(
        ids(project),
        [
            "maven:compile",
            "maven:test",
            "maven:package",
            "maven:spring-boot:app:shop.app.App",
            "maven:run:app:shop.app.Tool",
            "maven:test:app",
        ]
    );
    let plan = resolve(project, "maven:test:app").unwrap();
    assert_eq!(plan.invocation.program, PathBuf::from("mvn"));
    assert_eq!(
        plan.invocation.args,
        [
            "-B",
            "-ntp",
            "-Dstyle.color=never",
            "test",
            "-pl",
            "app",
            "-am",
            "-Dsurefire.failIfNoSpecifiedTests=false"
        ]
    );
    let run = resolve(project, "maven:run:app:shop.app.Tool").unwrap();
    assert!(
        run.invocation
            .args
            .contains(&"-Dexec.mainClass=shop.app.Tool".to_owned())
    );
    let boot = resolve(project, "maven:spring-boot:app:shop.app.App").unwrap();
    assert!(boot.invocation.args.contains(&"spring-boot:run".to_owned()));
    assert_eq!(boot.invocation.cwd, dir.path());
}

#[test]
fn ids_naming_unknown_modules_or_classes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    maven_shop(dir.path());
    let project = &discover(dir.path())[0];
    for bad in [
        "maven:run:app:shop.app.Missing",
        "maven:run:app:-Dexec.args=x",
        "maven:test:../etc",
        "maven:deploy",
        "gradle:build",
        "java:run:.:Hello",
    ] {
        assert!(resolve(project, bad).is_err(), "{bad}");
    }
}

#[test]
fn a_wrapper_in_the_project_is_preferred() {
    let dir = tempfile::tempdir().unwrap();
    maven_shop(dir.path());
    write(
        dir.path(),
        if cfg!(windows) { "mvnw.cmd" } else { "mvnw" },
        "",
    );
    let project = &discover(dir.path())[0];
    let plan = resolve(project, "maven:compile").unwrap();
    assert!(plan.invocation.program.starts_with("."));
    assert!(plan.invocation.program.to_string_lossy().contains("mvnw"));
}

#[test]
fn gradle_tasks_use_project_paths_and_only_run_what_the_build_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "settings.gradle", "include 'app'\n");
    write(
        root,
        "app/build.gradle",
        "plugins { id 'application' }\napplication { mainClassName = 'a.Main' }\n",
    );
    write(
        root,
        "app/src/main/java/a/Main.java",
        "package a;\nclass Main { public static void main(String[] x) {} }\n",
    );
    write(
        root,
        "app/src/main/java/a/Other.java",
        "package a;\nclass Other { public static void main(String[] x) {} }\n",
    );
    write(
        root,
        "app/src/test/java/a/MainTest.java",
        "package a;\nclass MainTest {}\n",
    );
    let project = &discover(root)[0];
    assert_eq!(
        ids(project),
        [
            "gradle:build",
            "gradle:test",
            "gradle:run:app:a.Main",
            "gradle:test:app"
        ]
    );
    assert_eq!(
        resolve(project, "gradle:run:app:a.Main")
            .unwrap()
            .invocation
            .args,
        ["--console=plain", ":app:run"]
    );
    assert_eq!(
        resolve(project, "gradle:test:app").unwrap().invocation.args,
        ["--console=plain", ":app:test"]
    );
}

#[test]
fn standalone_sources_build_with_javac_and_run_with_the_source_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "Hello.java",
        "public class Hello { public static void main(String[] a) {} }\n",
    );
    write(
        root,
        "util/Util.java",
        "package util;\npublic class Util {}\n",
    );
    let project = &discover(root)[0];
    assert_eq!(ids(project), ["java:build", "java:run:.:Hello"]);
    let build = resolve(project, "java:build").unwrap();
    assert_eq!(build.invocation.program, PathBuf::from("javac"));
    assert_eq!(build.invocation.args[0], "-d");
    assert!(
        !Path::new(&build.invocation.args[1]).starts_with(root),
        "output outside the workspace"
    );
    assert!(
        build
            .invocation
            .args
            .ends_with(&["Hello.java".to_owned(), "util/Util.java".to_owned()])
    );
    let run = resolve(project, "java:run:.:Hello").unwrap();
    assert_eq!(run.invocation.args, ["Hello.java"]);
}

#[test]
fn tasks_get_the_projects_jdk_as_java_home() {
    assert_eq!(
        JavaTasks::new().task_home_variables(),
        [("JAVA_HOME", "java")]
    );
}

fn parse(root: &Path, lines: &[&str]) -> Vec<ParsedItem> {
    let mut parser = JavaParser::new(root.to_path_buf());
    let mut out = Vec::new();
    for line in lines {
        parser.line(OutputStream::Stdout, line, &mut out);
    }
    parser.finish(&mut out);
    out
}

fn diagnostics(items: &[ParsedItem]) -> Vec<&TaskDiagnostic> {
    items
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Diagnostic(d) => Some(d),
            _ => None,
        })
        .collect()
}

#[test]
fn maven_and_javac_problems_are_structured() {
    let dir = tempfile::tempdir().unwrap();
    let items = parse(
        dir.path(),
        &[
            "[INFO] Compiling 2 source files",
            "[ERROR] /w/app/src/main/java/a/Main.java:[7,9] cannot find symbol",
            "[WARNING] /w/app/src/main/java/a/Old.java:[3,1] [deprecation] x",
            "/w/A.java:5: error: cannot find symbol",
            "        foo();",
            "        ^",
            "  symbol:   method foo()",
            "  location: class A",
            "1 error",
            "B.java:2: warning: [rawtypes] found raw type",
        ],
    );
    let d = diagnostics(&items);
    assert_eq!(d.len(), 4, "{items:?}");
    assert_eq!(
        (d[0].line, d[0].column, d[0].severity),
        (7, Some(9), TaskSeverity::Error)
    );
    assert_eq!(d[0].path, PathBuf::from("/w/app/src/main/java/a/Main.java"));
    assert_eq!(d[1].severity, TaskSeverity::Warning);
    assert_eq!(d[2].path, PathBuf::from("/w/A.java"));
    assert_eq!((d[2].line, d[2].column), (5, Some(9)));
    assert_eq!(
        d[2].message,
        "cannot find symbol; symbol:   method foo(); location: class A"
    );
    assert_eq!(d[3].path, PathBuf::from("B.java"));
}

#[test]
fn an_uncaught_exception_points_at_the_first_project_frame() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "app/src/main/java/a/Main.java", "");
    let items = parse(
        dir.path(),
        &[
            "Exception in thread \"main\" java.lang.IllegalStateException: boom",
            "\tat java.base/java.util.Objects.requireNonNull(Objects.java:233)",
            "\tat a.Main.run(Main.java:12)",
            "\tat a.Main.main(Main.java:5)",
        ],
    );
    let d = diagnostics(&items);
    assert_eq!(d.len(), 1, "{items:?}");
    assert_eq!(d[0].path, dir.path().join("app/src/main/java/a/Main.java"));
    assert_eq!(d[0].line, 12);
    assert!(d[0].message.contains("boom"));
}

#[test]
fn a_missing_or_too_old_jdk_gives_guidance() {
    let dir = tempfile::tempdir().unwrap();
    let items = parse(
        dir.path(),
        &[
            "The JAVA_HOME environment variable is not defined correctly,",
            "[ERROR] Failed to execute goal ...: Fatal error compiling: error: release version 25 not supported",
        ],
    );
    let messages: Vec<&str> = diagnostics(&items)
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].contains("No usable JDK"));
    assert!(messages[1].contains("newer JDK"));
}

const REPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="a.MainTest" tests="3" failures="1" skipped="1">
  <testcase name="adds()" classname="a.MainTest" time="0.01"/>
  <testcase name="fails" classname="a.MainTest" time="0.01">
    <failure message="expected: &lt;6&gt; but was: &lt;5&gt;" type="org.opentest4j.AssertionFailedError">org.opentest4j.AssertionFailedError: expected: &lt;6&gt; but was: &lt;5&gt;
	at org.junit.jupiter.api.AssertionUtils.fail(AssertionUtils.java:151)
	at a.MainTest.fails(MainTest.java:9)
</failure>
  </testcase>
  <testcase name="later" classname="a.MainTest"><skipped message="not yet"/></testcase>
</testsuite>"#;

#[test]
fn fresh_junit_reports_become_results_with_project_locations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "app/src/test/java/a/MainTest.java", "");
    let reports = root.join("app/target/surefire-reports");
    write(&reports, "TEST-a.MainTest.xml", REPORT);
    write(&reports, "a.MainTest.txt", "summary");
    let mut parser = JavaParser::new(root.to_path_buf());
    parser.expect_reports(vec![reports]);
    let mut out = Vec::new();
    parser.finish(&mut out);
    let tests: Vec<&TestResult> = out
        .iter()
        .filter_map(|i| match i {
            ParsedItem::Test(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tests.len(), 3, "{out:?}");
    assert_eq!(tests[0].outcome, TestOutcome::Passed);
    assert_eq!(tests[0].name, "a.MainTest.adds", "Gradle's `()` is dropped");
    assert_eq!(tests[1].name, "a.MainTest.fails");
    assert_eq!(
        tests[1].message.as_deref(),
        Some("expected: <6> but was: <5>")
    );
    assert_eq!(
        tests[1].location,
        Some((root.join("app/src/test/java/a/MainTest.java"), 9))
    );
    assert_eq!(tests[2].outcome, TestOutcome::Skipped);
}

#[test]
fn stale_reports_and_doctypes_are_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let reports = dir.path().join("build/test-results/test");
    write(&reports, "TEST-old.xml", REPORT);
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(reports.join("TEST-old.xml"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    write(
        &reports,
        "TEST-evil.xml",
        "<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><testsuite>&e;</testsuite>",
    );
    let mut parser = JavaParser::new(dir.path().to_path_buf());
    parser.expect_reports(vec![reports]);
    let mut out = Vec::new();
    parser.finish(&mut out);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(matches!(&out[0], ParsedItem::Malformed(m) if m.contains("TEST-evil.xml")));
}

/// Maven on Windows prints `/C:/…` (MV-3 Windows run); the drive path is
/// what the file is.
#[test]
fn maven_windows_paths_lose_the_uri_slash() {
    let d = super::maven_problem(
        "[ERROR] /C:/w/app/src/main/java/a/Main.java:[7,9] cannot find symbol",
    )
    .unwrap();
    assert_eq!(d.path, PathBuf::from("C:/w/app/src/main/java/a/Main.java"));
    assert_eq!((d.line, d.column), (7, Some(9)));
    let unix = super::maven_problem("[ERROR] /w/a/Main.java:[1,1] x").unwrap();
    assert_eq!(unix.path, PathBuf::from("/w/a/Main.java"));
}
