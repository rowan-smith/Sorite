//! The Java vertical slice against a real JDK, Maven, Gradle and Eclipse
//! JDT LS: static discovery of a Maven reactor, a Gradle multi-project
//! build and loose sources; compile problems, JUnit results with
//! locations, runs with the project's JDK as `JAVA_HOME`; untrusted
//! folders, cancellation and a missing JDK; and JDT LS diagnostics,
//! completion, hover, definition, references, formatting and rename
//! across modules.
//!
//! The tests need a JDK 21 or newer, `mvn` and `gradle` on PATH or in a
//! probed location, network access to Maven Central for JUnit, and, for
//! the language-server test, `jdtls` (with Python 3). They are opt-in:
//! `cargo test -p ide-core --test java_real -- --ignored`. CI runs them
//! in the real-toolchains job.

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
use ide_core::{Ide, IdeEvent, IdeOptions, Notice, ProjectsState, SemanticStatus};

const PRICES: &str = "package shop.core;

/** Prices with tax. */
public final class Prices {
    private Prices() {}

    /** Adds 20% VAT to a net price in cents. */
    public static int withVat(int net) {
        return net * 12 / 10;
    }
}
";

const MAIN: &str = "package shop.app;

import shop.core.Prices;

public class Main {
    public static void main(String[] args) {
        System.out.println(\"total=\" + Prices.withVat(100));
    }
}
";

fn main_test(expected: u32) -> String {
    format!(
        "package shop.app;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Disabled;
import org.junit.jupiter.api.Test;
import shop.core.Prices;

class MainTest {{
    @Test
    void addsVat() {{
        assertEquals({expected}, Prices.withVat(100));
    }}

    @Disabled(\"later\")
    @Test
    void later() {{}}
}}
"
    )
}

/// Java 21 JUnit 5, for Maven.
const JUNIT: &str = "<dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency>";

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

/// A Maven reactor: `core` (a library) and `app` (depends on it, with a
/// main class and JUnit tests).
fn maven_shop() -> Fixture {
    let f = Fixture::new("shop");
    f.write(
        "pom.xml",
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>
  <groupId>shop</groupId><artifactId>shop</artifactId><version>1.0</version><packaging>pom</packaging>
  <modules><module>core</module><module>app</module></modules>
  <properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
  <build><plugins><plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build>
</project>",
    );
    let module = |name: &str, deps: &str| {
        format!(
            "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>
  <parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1.0</version></parent>
  <artifactId>{name}</artifactId><dependencies>{deps}</dependencies></project>"
        )
    };
    f.write("core/pom.xml", &module("core", ""));
    f.write(
        "app/pom.xml",
        &module(
            "app",
            &format!(
                "<dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1.0</version></dependency>{JUNIT}"
            ),
        ),
    );
    f.write("core/src/main/java/shop/core/Prices.java", PRICES);
    f.write("app/src/main/java/shop/app/Main.java", MAIN);
    f.write("app/src/test/java/shop/app/MainTest.java", &main_test(120));
    f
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
        Duration::from_secs(60),
        |ide| matches!(ide.projects(), ProjectsState::Ready(_)),
    );
    ide
}

const PROJECT: &str = "sorite.java/project#.";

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

fn shape(ide: &Ide, project: &str) -> Vec<(TargetKind, String, String)> {
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let p = report
        .projects
        .iter()
        .find(|p| p.id == project)
        .unwrap_or_else(|| panic!("{:?}", report.projects));
    p.targets
        .iter()
        .map(|t| {
            (
                t.kind,
                t.name.clone(),
                t.package.clone().unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
#[ignore = "requires a JDK, Maven and Maven Central"]
fn a_maven_reactor_builds_tests_and_reports_problems() {
    let f = maven_shop();
    let mut ide = ide(&f, true);
    let expected: Vec<(TargetKind, String, String)> = [
        (TargetKind::Package, "shop", "."),
        (TargetKind::Package, "core", "core"),
        (TargetKind::Package, "app", "app"),
        (TargetKind::Binary, "shop.app.Main", "app"),
        (TargetKind::Test, "app tests", "app"),
    ]
    .iter()
    .map(|(k, n, p)| (*k, (*n).to_owned(), (*p).to_owned()))
    .collect();
    assert_eq!(shape(&ide, PROJECT), expected);

    let (compile, state) = run(&mut ide, "maven:compile");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, compile));

    // Tests: one passes, one is skipped; then a failing one with its
    // location in the test source.
    let (test, state) = run(&mut ide, "maven:test");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, test));
    assert_eq!(
        results(&ide, test),
        [
            ("shop.app.MainTest.addsVat".into(), TestOutcome::Passed),
            ("shop.app.MainTest.later".into(), TestOutcome::Skipped),
        ]
    );
    f.write("app/src/test/java/shop/app/MainTest.java", &main_test(121));
    let (test, state) = run(&mut ide, "maven:test:app");
    assert!(failed(&state), "{state:?}");
    let view = ide.task_run(test).unwrap();
    let failure = view
        .tests
        .iter()
        .find(|t| t.result.outcome == TestOutcome::Failed)
        .unwrap_or_else(|| panic!("{:?}\n{}", view.tests, output(&ide, test)));
    assert_eq!(failure.result.name, "shop.app.MainTest.addsVat");
    assert!(
        failure
            .result
            .message
            .as_deref()
            .is_some_and(|m| m.contains("121")),
        "{failure:?}"
    );
    assert_eq!(
        failure.result.location,
        Some((f.root.join("app/src/test/java/shop/app/MainTest.java"), 12)),
        "{failure:?}"
    );

    // A compile error in a module becomes a problem at its line and
    // column.
    f.write(
        "core/src/main/java/shop/core/Prices.java",
        &PRICES.replace("net * 12 / 10", "net * missing"),
    );
    let (compile, state) = run(&mut ide, "maven:compile");
    assert!(failed(&state), "{state:?}");
    let view = ide.task_run(compile).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error && p.diagnostic.line > 0)
        .unwrap_or_else(|| panic!("{:?}\n{}", view.problems, output(&ide, compile)));
    assert_eq!(problem.diagnostic.line, 9, "{problem:?}");
    assert!(
        problem.diagnostic.message.contains("cannot find symbol"),
        "{problem:?}"
    );
    assert_eq!(
        problem.location.as_deref(),
        Some(
            f.root
                .join("core/src/main/java/shop/core/Prices.java")
                .as_path()
        )
    );
    // Build output stays in the modules' target folders.
    assert!(f.root.join("core/target/classes").is_dir());
}

#[test]
#[ignore = "requires a JDK, Maven and Maven Central"]
fn running_one_reactor_module_explains_the_missing_sibling_install() {
    let f = maven_shop();
    let mut ide = ide(&f, true);
    let (run_id, state) = run(&mut ide, "maven:run:app:shop.app.Main");
    // `exec:java` on one module resolves its sibling from the local
    // repository, where the test never installed it.
    if failed(&state) {
        let view = ide.task_run(run_id).unwrap();
        assert!(
            view.problems
                .iter()
                .any(|p| p.diagnostic.message.contains("mvn install")),
            "{:?}\n{}",
            view.problems,
            output(&ide, run_id)
        );
    } else {
        // A local repository that already holds `shop:core:1.0` (from
        // another run on this machine) lets it run.
        assert!(output(&ide, run_id).contains("total=120"));
    }
}

/// A Gradle build: `app` (application plugin) depends on `libs:core`.
fn gradle_store() -> Fixture {
    let f = Fixture::new("store");
    f.write(
        "settings.gradle",
        "rootProject.name = 'store'\ninclude 'app', 'libs:core'\n",
    );
    f.write(
        "libs/core/build.gradle",
        "plugins { id 'java-library' }\njava { toolchain { languageVersion = JavaLanguageVersion.of(21) } }\n",
    );
    f.write(
        "app/build.gradle",
        "plugins { id 'application' }
repositories { mavenCentral() }
dependencies {
    implementation project(':libs:core')
    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.4'
    testRuntimeOnly 'org.junit.platform:junit-platform-launcher:1.11.4'
}
application { mainClass = 'shop.app.Main' }
test { useJUnitPlatform() }
",
    );
    f.write("libs/core/src/main/java/shop/core/Prices.java", PRICES);
    f.write("app/src/main/java/shop/app/Main.java", MAIN);
    f.write("app/src/test/java/shop/app/MainTest.java", &main_test(121));
    f
}

#[test]
#[ignore = "requires a JDK, Gradle and Maven Central"]
fn a_gradle_build_runs_its_application_and_reports_test_failures() {
    let f = gradle_store();
    let mut ide = ide(&f, true);
    let targets = shape(&ide, PROJECT);
    assert!(
        targets.contains(&(TargetKind::Binary, "shop.app.Main".into(), "app".into())),
        "{targets:?}"
    );
    assert!(
        targets.contains(&(TargetKind::Package, "core".into(), "libs/core".into())),
        "{targets:?}"
    );

    let (main, state) = run(&mut ide, "gradle:run:app:shop.app.Main");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, main));
    assert!(
        output(&ide, main).contains("total=120"),
        "{}",
        output(&ide, main)
    );

    let (test, state) = run(&mut ide, "gradle:test:app");
    assert!(failed(&state), "{state:?}\n{}", output(&ide, test));
    assert_eq!(
        results(&ide, test),
        [
            ("shop.app.MainTest.addsVat".into(), TestOutcome::Failed),
            ("shop.app.MainTest.later".into(), TestOutcome::Skipped),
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
        Some((f.root.join("app/src/test/java/shop/app/MainTest.java"), 12))
    );
}

/// The real JDK the toolchain service resolves for a project.
fn jdk_home() -> PathBuf {
    let out = std::process::Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .expect("java on PATH");
    let text = String::from_utf8_lossy(&out.stderr);
    let home = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("java.home = "))
        .expect("java.home");
    std::fs::canonicalize(home).unwrap()
}

#[test]
#[ignore = "requires a JDK"]
fn loose_sources_run_with_the_projects_jdk_cancel_and_need_trust() {
    let f = Fixture::new("scripts");
    f.write(
        "Hello.java",
        "public class Hello {
    public static void main(String[] args) throws Exception {
        System.out.println(\"home=\" + System.getenv(\"JAVA_HOME\"));
        System.out.println(\"runtime=\" + System.getProperty(\"java.home\"));
        if (args.length == 0 && System.getenv(\"SLOW\") != null) Thread.sleep(600_000);
        Object o = null;
        o.hashCode();
    }
}
",
    );
    let mut ide = ide(&f, false);
    let hello = task(&ide, "java:run:.:Hello");
    let err = ide.run_task(&hello).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");
    assert!(ide.task_runs().is_empty());

    ide.set_workspace_trust(true).unwrap();
    let (run_id, state) = run(&mut ide, "java:run:.:Hello");
    assert!(failed(&state), "{state:?}\n{}", output(&ide, run_id));
    let text = output(&ide, run_id);
    // JAVA_HOME names the JDK Sorite resolved, and that JDK runs. With no
    // project requirement that is the best installation by precedence:
    // the one on PATH on Linux, Homebrew's before JAVA_HOME's on macOS.
    let java = ide
        .resolved_tools(&ide_core::languages::LanguageId::new("java"), None)
        .get("java")
        .expect("a JDK")
        .to_path_buf();
    // Links followed (`/usr/bin/java` -> `/usr/lib/jvm/<jdk>/bin/java`).
    let java = std::fs::canonicalize(java).unwrap();
    let home = java.parent().unwrap().parent().unwrap().to_path_buf();
    let named = text
        .lines()
        .find_map(|l| l.strip_prefix("home="))
        .map(|h| std::fs::canonicalize(h).unwrap());
    assert_eq!(named.as_deref(), Some(home.as_path()), "{text}");
    // The uncaught exception points at its line.
    let view = ide.task_run(run_id).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.message.contains("NullPointerException"))
        .unwrap_or_else(|| panic!("{:?}\n{text}", view.problems));
    assert_eq!(problem.diagnostic.line, 7);
    assert_eq!(
        problem.location.as_deref(),
        Some(f.root.join("Hello.java").as_path())
    );

    // A compile with javac writes nothing into the folder.
    let (build, state) = run(&mut ide, "java:build");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, build));
    assert!(!f.root.join("Hello.class").exists());

    // Cancelling a long run stops it.
    let mut config = ide
        .task_configs()
        .iter()
        .find(|c| c.id == hello)
        .unwrap()
        .clone();
    config.env.push(ide_core::tasks::EnvOverride {
        name: "SLOW".into(),
        value: "1".into(),
        secret: false,
    });
    ide.update_task(config).unwrap();
    let started = ide.run_task(&hello).unwrap();
    wait(
        &mut ide,
        "the slow run to start",
        Duration::from_secs(60),
        |ide| {
            ide.task_output(started, OutputStream::Stdout)
                .is_some_and(|o| o.contains("runtime="))
        },
    );
    ide.cancel_task(started);
    wait(&mut ide, "cancellation", Duration::from_secs(30), |ide| {
        !ide.task_run(started).unwrap().state.is_active()
    });
    assert_eq!(ide.task_run(started).unwrap().state, RunState::Cancelled);
}

#[test]
#[ignore = "requires a JDK"]
fn a_jre_is_refused_and_a_vanished_jdk_is_reported_missing() {
    let f = Fixture::new("scripts");
    f.write("Hello.java", "class Hello {}\n");
    let mut ide = ide(&f, true);
    let project = "sorite.java/project#.";
    let jre = f.config.parent().unwrap().join("jre");
    fs::create_dir_all(jre.join("bin")).unwrap();
    let java = format!("bin/java{}", std::env::consts::EXE_SUFFIX);
    let javac = format!("bin/javac{}", std::env::consts::EXE_SUFFIX);
    fs::copy(jdk_home().join(&java), jre.join(&java)).unwrap();
    let err = ide.select_toolchain(project, Some(&jre)).unwrap_err();
    assert!(err.contains("without javac"), "{err}");

    // A JDK that is chosen and then removed.
    let jdk = f.config.parent().unwrap().join("gone-jdk");
    fs::create_dir_all(jdk.join("bin")).unwrap();
    fs::copy(jdk_home().join(&java), jdk.join(&java)).unwrap();
    fs::write(jdk.join(&javac), "").unwrap();
    ide.select_toolchain(project, Some(&jdk.join(&java)))
        .unwrap();
    fs::remove_dir_all(&jdk).unwrap();
    match ide.toolchain_status(project).unwrap() {
        Ok(ide_core::languages::provider::ToolchainStatus::Missing { guidance, .. }) => {
            assert!(guidance.contains("no longer exists"), "{guidance}")
        }
        other => panic!("{other:?}"),
    }
}

fn poll_for(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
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

fn text(ide: &Ide, doc: DocumentId) -> String {
    ide.document(doc).unwrap().text.text()
}

#[test]
#[ignore = "requires a JDK 21, Maven, jdtls and Python 3"]
fn jdt_ls_understands_the_reactor_across_modules() {
    let f = maven_shop();
    f.write(
        "app/src/main/java/shop/app/Main.java",
        "package shop.app;

import shop.core.Prices;

public class Main {
    public static void main(String[] args) {
        int total = Prices.withVat(100);
        String wrong = total;
        Prices.
    }
}
",
    );
    let mut ide = ide(&f, true);
    let main = ide
        .open_file(&f.root.join("app/src/main/java/shop/app/Main.java"))
        .unwrap();
    poll_for(&mut ide, "jdtls", |ide| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(main).semantic
        {
            panic!("jdtls failed to start: {message}");
        }
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    assert_eq!(ide.service_root_of(main), Some(f.root.as_path()));
    // The index lives under the user's configuration, not the project.
    assert!(f.config.join("server-data").join("jdtls").is_dir());

    // Diagnostics: the type error on line 7.
    poll_for(&mut ide, "diagnostics", |ide| {
        !diagnostics_on(ide, main, 7).is_empty()
    });
    assert!(
        diagnostics_on(&ide, main, 7)
            .iter()
            .any(|m| m.contains("convert from int to String")),
        "{:?}",
        diagnostics_on(&ide, main, 7)
    );

    // Completion of a method from the other module.
    caret(&mut ide, main, 8, 15);
    poll_for(&mut ide, "completion", |ide| {
        let _ = ide.request_completion(main, CompletionTrigger::Invoked);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label.starts_with("withVat")))
    });
    ide.completion_close();

    // Hover shows the Javadoc from the other module.
    let at = caret(&mut ide, main, 6, 30);
    poll_for(&mut ide, "hover", |ide| {
        let _ = ide.request_hover(main, at);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hover().is_some_and(|h| h.text.contains("Adds 20% VAT"))
    });

    // Definition crosses into `core`.
    caret(&mut ide, main, 6, 30);
    let mut prices = None;
    poll_for(&mut ide, "definition", |ide| {
        let _ = ide.goto_definition(main);
        for _ in 0..60 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    prices = Some(doc);
                }
            }
            if prices.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        prices.is_some_and(|d| {
            ide.document(d).is_some_and(|doc| {
                doc.path
                    .ends_with("core/src/main/java/shop/core/Prices.java")
            })
        })
    });
    let prices = prices.unwrap();

    // References from the declaration include the use in `app`.
    caret(&mut ide, prices, 7, 25);
    poll_for(&mut ide, "references", |ide| {
        ide.close_locations();
        let _ = ide.find_references(prices);
        for _ in 0..60 {
            ide.poll(Instant::now());
            if ide.locations().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.locations().is_some_and(|l| {
            l.items
                .iter()
                .any(|i| i.path.ends_with("app/src/main/java/shop/app/Main.java"))
        })
    });

    // Formatting is one undoable edit.
    let before = text(&ide, prices);
    let messy = before.replace("return net * 12 / 10;", "return    net*12/10 ;");
    let all = ide.document(prices).unwrap().text.len_chars();
    ide.set_selection(prices, Selection::new(0, all));
    ide.edit(prices, ide_core::text::EditCommand::Insert(messy));
    ide.format_document(prices).unwrap();
    poll_for(&mut ide, "formatting", |ide| {
        text(ide, prices).contains("return net * 12 / 10;")
    });

    // Rename across modules, proposed for review first. JDT's rename
    // leaves out a file with syntax errors, so `Main` is completed first.
    let all = ide.document(main).unwrap().text.len_chars();
    ide.set_selection(main, Selection::new(0, all));
    ide.edit(main, ide_core::text::EditCommand::Insert(MAIN.to_owned()));
    poll_for(&mut ide, "the fixed file to be clean", |ide| {
        ide.document(main).unwrap().diagnostics.is_empty()
    });
    let at = text(&ide, prices).find("withVat(int").unwrap() + 3;
    ide.set_selection(prices, Selection::caret(at));
    // Until JDT LS has read the last edit it can answer with a rename of
    // the class around the method, moving its file (3 of 36 runs under
    // load, 2026-12-28). Sorite refuses that; asking again is what its
    // notice says to do.
    let mut refused = 0;
    let proposal = loop {
        ide.prepare_rename(prices).unwrap();
        let mut notices = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(120);
        while ide.rename_target().is_none() {
            assert!(
                Instant::now() < deadline,
                "no rename target: {notices:?}\n{}",
                text(&ide, prices)
            );
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Notice(n) = event {
                    notices.push(n);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.rename("withTax").unwrap();
        let mut answer = None;
        poll_for(&mut ide, "rename proposal", |ide| {
            for event in ide.poll(Instant::now()) {
                match event {
                    IdeEvent::Review(p) => answer = Some(Ok(p)),
                    IdeEvent::Notice(Notice::Error(m)) if m.contains("something else") => {
                        answer = Some(Err(m));
                    }
                    _ => {}
                }
            }
            answer.is_some()
        });
        match answer.unwrap() {
            Ok(proposal) => break proposal,
            Err(notice) => {
                refused += 1;
                eprintln!("refused {refused}: {notice}");
                assert!(refused < 10, "JDT LS never renames the method");
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    };
    assert!(proposal.changes.len() >= 2, "{proposal:?}");
    assert!(
        text(&ide, main).contains("Prices.withVat(100)"),
        "nothing changes before review"
    );
    // A method rename needs no file operations.
    assert!(
        proposal.resources.is_empty(),
        "file operations in a method rename: {:?}\nwith {:#?}",
        proposal.resources,
        proposal.changes
    );
    ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(text(&ide, prices).contains("withTax(int net)"));
    assert!(
        text(&ide, main).contains("Prices.withTax(100)"),
        "{}\n{proposal:?}",
        text(&ide, main)
    );
    // Nothing of the server's was written into the project.
    assert!(!f.root.join(".metadata").exists());
}

#[test]
#[ignore = "requires a JDK, jdtls with Java 25, Python 3 and the java-debug plugin"]
fn java_debug_stops_inspects_and_passes_arguments_through_jdt_ls() {
    use ide_core::debug::{Children, SessionState};
    let f = Fixture::new("calc");
    f.write(
        "pom.xml",
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>
  <groupId>calc</groupId><artifactId>calc</artifactId><version>1</version>
  <properties><maven.compiler.release>17</maven.compiler.release></properties>
</project>",
    );
    f.write(
        "src/main/java/calc/Main.java",
        "package calc;

public class Main {
    public static void main(String[] args) {
        int a = args.length;
        int b = a + 41;
        System.out.println(\"answer \" + b + \" \" + String.join(\"|\", args));
    }
}
",
    );
    let main = f.root.join("src/main/java/calc/Main.java");
    let mut ide = ide(&f, true);
    ide.toggle_breakpoint(&main, 6).unwrap();
    ide.debug_program_with(PROJECT, &main, vec!["one two".into()])
        .unwrap();
    // java-debug 0.53.1 and older listen on every network interface; the
    // host refuses them (019 amendment). Later releases listen on loopback
    // with a single-use token and are debugged.
    let version = java_debug_version().expect("the java-debug plugin");
    if version <= vec![0, 53, 1] {
        poll_for(&mut ide, "the refusal", |ide| {
            !ide.debug_session().unwrap().state().is_live()
        });
        let state = ide.debug_session().unwrap().state().clone();
        assert!(
            matches!(&state, SessionState::Failed(m) if m.contains("not only on loopback")),
            "{state:?}"
        );
        return;
    }
    poll_for(&mut ide, "the stop at line 6", |ide| {
        let s = ide.debug_session().unwrap();
        assert!(
            !matches!(s.state(), SessionState::Failed(_) | SessionState::Ended),
            "{:?}\n{:?}",
            s.state(),
            s.console().map(|l| l.text.clone()).collect::<Vec<_>>()
        );
        *s.state() == SessionState::Stopped
            && s.frames().first().is_some_and(|f| f.line == 6)
            && !s.scopes().is_empty()
    });
    // The adapter lives in JDT LS: no process of its own.
    assert_eq!(ide.debug_session().unwrap().adapter_pid(), 0);
    let locals = ide.debug_session().unwrap().scopes()[0].reference;
    ide.debug_expand(locals).unwrap();
    poll_for(&mut ide, "the locals", |ide| {
        matches!(
            ide.debug_session().unwrap().children(locals),
            Some(Children::Loaded { items, .. })
                if items.iter().any(|v| v.name == "a" && v.value == "1")
        )
    });
    ide.debug_continue().unwrap();
    poll_for(&mut ide, "the end", |ide| {
        !ide.debug_session().unwrap().state().is_live()
    });
    let console: String = ide
        .debug_session()
        .unwrap()
        .console()
        .map(|l| format!("{}\n", l.text))
        .collect();
    assert!(console.contains("answer 42 one two"), "{console}");
}

/// The newest installed java-debug plugin's version, from where the
/// provider looks first.
fn java_debug_version() -> Option<Vec<u64>> {
    let folders = std::env::var_os("JAVA_DEBUG_HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/java-debug")));
    folders
        .filter_map(|folder| {
            std::fs::read_dir(folder)
                .ok()?
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let version = name
                        .strip_prefix("com.microsoft.java.debug.plugin-")?
                        .strip_suffix(".jar")?;
                    version
                        .split('.')
                        .map(|p| p.parse().ok())
                        .collect::<Option<Vec<u64>>>()
                })
                .max()
        })
        .next()
}

/// Phase 3 023: decompiled Java of an inspected JAR, made by Vineflower
/// (Apache-2.0) found as a `vineflower` command through the toolchain
/// service and run on a private copy. CI installs Vineflower 1.12.0 with
/// a wrapper script.
#[test]
#[ignore = "requires a JDK and a `vineflower` command"]
fn vineflower_decompiles_a_class_of_an_inspected_jar() {
    use ide_core::artifacts::{ArtifactView, DocumentView, Provenance};
    let f = maven_shop();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/languages/java/tests/fixtures/bytecode/shop.jar");
    let jar = f.root.join("libs/shop.jar");
    fs::create_dir_all(jar.parent().unwrap()).unwrap();
    fs::copy(&fixture, &jar).unwrap();
    let before = fs::read(&jar).unwrap();

    let mut ide = ide(&f, true);
    let id = ide.inspect_artifact(&jar).unwrap();
    wait(&mut ide, "inspection", Duration::from_secs(20), |ide| {
        matches!(
            ide.artifact(id).map(|e| &e.view),
            Some(ArtifactView::Ready(_))
        )
    });
    let key = "java/com/acme/shop/Cart.class";
    ide.open_artifact_document(id, key).unwrap();
    wait(&mut ide, "the decompiler", Duration::from_secs(60), |ide| {
        !matches!(
            ide.artifact(id).and_then(|e| e.document(key)),
            Some(DocumentView::Loading)
        )
    });
    let document = match ide.artifact(id).and_then(|e| e.document(key)) {
        Some(DocumentView::Ready(d)) => std::sync::Arc::clone(d),
        other => panic!("vineflower did not decompile: {other:?}"),
    };
    assert_eq!(document.provenance, Provenance::Decompiled);
    assert_eq!(document.language.as_deref(), Some("java"));
    for expected in [
        "class Cart",
        "public int add(String item, int price)",
        "ArithmeticException",
        "interface Visitor",
    ] {
        assert!(
            document.text.contains(expected),
            "{expected} not in\n{}",
            document.text
        );
    }
    // Only the requested class (and its nested ones).
    assert!(!document.text.contains("class Main"), "{}", document.text);
    assert_eq!(fs::read(&jar).unwrap(), before);
}

/// P4-009: a Gradle multi-project build is evaluated by Gradle itself
/// (offline, Sorite's init script) only when trusted: source sets, the
/// annotation-processor folder, the project dependency edge and the
/// toolchain's language level; nothing is written into the project.
/// The static model is partial and names why.
#[test]
#[ignore = "requires a JDK and Gradle"]
fn gradle_evaluates_the_project_model_only_when_trusted() {
    let f = Fixture::new("demo");
    f.write(
        "settings.gradle.kts",
        "rootProject.name = \"demo\"\ninclude(\"app\", \"lib\")\n",
    );
    f.write(
        "lib/build.gradle.kts",
        "plugins { java }\njava { toolchain { languageVersion.set(JavaLanguageVersion.of(21)) } }\n",
    );
    f.write(
        "app/build.gradle.kts",
        "plugins { application }\ndependencies { implementation(project(\":lib\")) }\napplication { mainClass.set(\"app.Main\") }\n",
    );
    f.write(
        "app/src/main/java/app/Main.java",
        "package app;\npublic class Main { public static void main(String[] a) {} }\n",
    );
    f.write(
        "lib/src/main/java/lib/L.java",
        "package lib;\npublic class L {}\n",
    );

    let mut restricted = ide(&f, false);
    let model = restricted.project_model();
    let static_facts = model.project(PROJECT).unwrap().facts();
    assert_eq!(
        static_facts.origin,
        ide_core::languages::project_model::FactOrigin::Partial
    );
    assert!(restricted.evaluate_project(PROJECT).is_err());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!f.root.join(".gradle").exists(), "sentinel: Gradle ran");
    drop(restricted);

    let mut ide = ide(&f, true);
    ide.evaluate_project(PROJECT).unwrap();
    wait(
        &mut ide,
        "the Gradle evaluation",
        Duration::from_secs(300),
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
    let model = ide.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    let app = facts.variants.iter().find(|v| v.name == "app").unwrap();
    assert_eq!(app.references, [f.root.join("lib")]);
    let lib = facts.variants.iter().find(|v| v.name == "lib").unwrap();
    assert_eq!(lib.defines, ["java.release=21"]);
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == f.root.join("app/src/main/java"))
    );
    assert!(facts.source_sets.iter().any(|s| {
        s.kind == ide_core::languages::project_model::SourceSetKind::Generated
            && s.path.starts_with(f.root.join("app/build"))
    }));
    assert!(
        !f.root.join(".gradle").exists(),
        "Gradle's cache went into the project"
    );
    assert!(!f.root.join("app/build").exists(), "something was built");
}

/// Two JDKs of different versions on this machine: the hosted runners name
/// theirs in `JAVA_HOME_<version>_<arch>`; Linux keeps them in one folder.
fn two_jdks() -> Vec<(u32, PathBuf)> {
    let named = std::env::vars_os()
        .filter(|(k, _)| k.to_string_lossy().starts_with("JAVA_HOME_"))
        .map(|(_, v)| PathBuf::from(v));
    let system = fs::read_dir("/usr/lib/jvm").into_iter().flatten().flatten();
    let mut found = std::collections::BTreeMap::new();
    for home in named.chain(system.map(|e| e.path())) {
        // `JAVA_VERSION="21.0.5"`.
        let release = fs::read_to_string(home.join("release")).unwrap_or_default();
        let version = release
            .lines()
            .find_map(|l| l.strip_prefix("JAVA_VERSION=\""))
            .and_then(|v| v.split(['.', '"']).next()?.parse::<u32>().ok());
        let javac = home.join(format!("bin/javac{}", std::env::consts::EXE_SUFFIX));
        if let Some(version) = version.filter(|_| javac.is_file()) {
            found
                .entry(version)
                .or_insert_with(|| fs::canonicalize(&home).unwrap());
        }
    }
    let mut found: Vec<_> = found.into_iter().filter(|(v, _)| *v >= 17).collect();
    assert!(found.len() > 1, "needs two JDKs from 17 on: {found:?}");
    found.truncate(2);
    found
}

/// The chosen JDK runs the program, is `JAVA_HOME` and `java` on PATH for
/// what it starts, and runs Gradle, which reports it (P4-037).
#[test]
#[ignore = "requires two JDKs and Gradle"]
fn another_jdk_reaches_programs_and_gradle() {
    use ide_core::ToolchainReach;
    use ide_core::project_model::EvaluationStatus;
    let f = Fixture::new("two");
    f.write(
        "scripts/Hello.java",
        "public class Hello {
    public static void main(String[] args) throws Exception {
        System.out.println(\"runtime=\" + Runtime.version().feature());
        System.out.println(\"home=\" + System.getenv(\"JAVA_HOME\"));
        new ProcessBuilder(\"java\", \"-version\").inheritIO().start().waitFor();
    }
}
",
    );
    f.write("demo/settings.gradle.kts", "rootProject.name = \"demo\"\n");
    f.write("demo/build.gradle.kts", "plugins { java }\n");
    f.write("demo/src/main/java/A.java", "class A {}\n");
    let (scripts, demo) = ("sorite.java/project#scripts", "sorite.java/project#demo");
    let jdks = two_jdks();
    println!("JDKs: {jdks:?}");
    let mut verified = 0;
    let mut ide = ide(&f, true);
    for (version, home) in &jdks {
        for project in [scripts, demo] {
            ide.select_toolchain(project, Some(home)).unwrap();
        }
        let (id, state) = run(&mut ide, "java:run:.:Hello");
        let text = output(&ide, id);
        assert!(succeeded(&state), "{state:?}\n{text}");
        assert!(text.contains(&format!("runtime={version}")), "{text}");
        let named = text.lines().find_map(|l| l.strip_prefix("home=")).unwrap();
        assert_eq!(fs::canonicalize(named).unwrap(), *home);
        // `java -version` of the program's own child.
        let child = ide.task_output(id, OutputStream::Stderr).unwrap();
        assert!(child.contains(&format!("version \"{version}")), "{child}");

        ide.evaluate_project(demo).unwrap();
        wait(&mut ide, "Gradle", Duration::from_secs(300), |ide| {
            !matches!(
                ide.project_evaluation(demo),
                EvaluationStatus::Running { .. }
            )
        });
        let used = ide.toolchain_use(demo).unwrap();
        let status = ide.project_evaluation(demo);
        if matches!(status, EvaluationStatus::Ready { .. }) {
            assert_eq!(used.model, ToolchainReach::Verified, "{used:?}");
            verified += 1;
        } else {
            // A Gradle that does not know this JDK yet says so; another
            // JDK is not used in its place.
            println!("Gradle on JDK {version}: {status:?}");
            assert!(*version > 24, "{status:?}");
        }
    }
    assert!(verified > 0, "Gradle ran on none of them");
}
