//! Native workflows with the real tools of Java, JavaScript and
//! TypeScript, and C and C++ (owner decision D3, 2026-12-16): the whole
//! application, driven through its own commands, keys, panels and pickers,
//! opens a project, shows the language server's diagnostics, completes,
//! builds, runs the tests, and debugs where the ecosystem's debugger is
//! supported. The fixtures are those of the core's real suites
//! (`java_real`, `javascript_real`, `cpp_real`).
//!
//! Real: JDK, Maven and Eclipse JDT LS (`$JDTLS_HOME`); Node.js, npm,
//! TypeScript, Vitest, typescript-language-server and js-debug
//! (`$JS_DEBUG_HOME`); GCC or Clang, CMake, GoogleTest, clangd and
//! lldb-dap. Java debugging is deferred to P4-026 by the owner, so the
//! Java workflow does not debug.
//!
//! Opt-in, because each test needs its tools (CI's debug-acceptance leg
//! installs them; a missing tool fails the test, it is never skipped):
//! `cargo test -p sorite-desktop acceptance_tools -- --ignored --test-threads=1`.

use std::path::Path;
use std::process::Command;

use ide_core::commands::ids;
use ide_core::debug::{Children, SessionState};
use ide_core::languages::provider::TestOutcome;
use ide_core::tasks::RunState;
use ide_workbench::model::debug::DebugTarget;

use super::*;

type H = Harness<'static, SoriteApp>;

/// Language servers index, installs download and builds compile slowly
/// on a cold CI runner.
const SLOW: Duration = Duration::from_secs(300);
const STEP: Duration = Duration::from_secs(60);

fn wait_for(h: &mut H, what: &str, limit: Duration, done: impl Fn(&SoriteApp) -> bool) {
    let deadline = Instant::now() + limit;
    loop {
        h.step();
        if done(h.state()) {
            h.step();
            return;
        }
        if let Some(SessionState::Failed(message)) =
            h.state().ide.debug_session().map(|s| s.state().clone())
        {
            // The console holds the adapter's own words, if it said any.
            let console: Vec<String> = h
                .state()
                .ide
                .debug_session()
                .map(|s| s.console().map(|l| l.text.clone()).collect())
                .unwrap_or_default();
            panic!("debugging failed while waiting for {what}: {message}; console: {console:?}");
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; notices: {:?}; tasks: {:?}",
            h.state()
                .notifications
                .rows()
                .map(|e| e.title.clone())
                .collect::<Vec<_>>(),
            h.state()
                .ide
                .task_configs()
                .iter()
                .map(|c| c.id.0.clone())
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn new_fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    Fixture {
        config: base.join("config"),
        root,
        _dir: dir,
    }
}

fn write(f: &Fixture, rel: &str, text: &str) {
    let path = f.root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The first line of each tool's version, or why it could not run: a
/// missing tool shows here and then fails the workflow.
fn tools(list: &[(&str, &[&str])]) {
    for (program, args) in list {
        let line = match Command::new(program).args(*args).output() {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout).into_owned()
                    + &String::from_utf8_lossy(&out.stderr);
                text.lines()
                    .find(|l| !l.starts_with("Picked up"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            }
            Err(err) => format!("{program}: {err}"),
        };
        eprintln!("tool: {line}");
    }
}

fn editor_label(app: &SoriteApp) -> String {
    let name = active_path(app).unwrap();
    format!("Editor: {}", name.file_name().unwrap().to_string_lossy())
}

fn open(h: &mut H, path: &Path) {
    h.state_mut().open_file(path);
    wait_for(h, "the file to open", STEP, |app| {
        active_path(app).as_deref() == Some(path)
    });
    frames(h, 2);
}

/// Focus the editor and move the caret to the start of the 1-based `line`.
fn keyboard_to_line(h: &mut H, line: usize) {
    let label = editor_label(h.state());
    h.get_by_label(&label).click();
    h.step();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    for _ in 1..line {
        h.key_press(Key::ArrowDown);
    }
    h.step();
    assert_eq!(caret(h.state()), (line - 1, 0), "at line {line}");
}

/// Type `text` on a new line after the 1-based `line`.
fn type_after(h: &mut H, line: usize, text: &str) {
    keyboard_to_line(h, line);
    h.key_press(Key::End);
    h.key_press(Key::Enter);
    h.step();
    let label = editor_label(h.state());
    h.get_by_label(&label).type_text(text);
    frames(h, 2);
}

fn undo_to(h: &mut H, original: &str) {
    for _ in 0..60 {
        if active_text(h.state()) == original {
            return;
        }
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.step();
    }
    assert_eq!(active_text(h.state()), original, "undone");
}

fn service_running(app: &SoriteApp) -> bool {
    use ide_core::languages::lsp::ServiceState;
    let status = app.ide.language_status(app.active().unwrap()).semantic;
    if let ide_core::SemanticStatus::Service {
        state: ServiceState::Failed { message },
        ..
    } = &status
    {
        panic!("the language server failed: {message}");
    }
    matches!(
        status,
        ide_core::SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        }
    )
}

fn run_text(app: &SoriteApp, run: ide_core::tasks::RunId) -> String {
    use ide_core::languages::provider::OutputStream;
    format!(
        "{:?}\n{}\n{}",
        app.ide.task_run(run).unwrap().state,
        app.ide.task_output(run, OutputStream::Stdout).unwrap(),
        app.ide.task_output(run, OutputStream::Stderr).unwrap()
    )
}

fn succeeded(app: &SoriteApp, run: ide_core::tasks::RunId) -> bool {
    matches!(
        app.ide.task_run(run).unwrap().state,
        RunState::Exited { success: true, .. }
    )
}

/// Run a task through the Run Task picker, as a person would: open it,
/// type part of the task's name, pick the task. Waits for the run to end.
fn run_task(h: &mut H, suffix: &str) -> ide_core::tasks::RunId {
    h.state_mut().discover_tasks();
    wait_for(h, &format!("the task {suffix}"), SLOW, |app| {
        app.ide
            .task_configs()
            .iter()
            .any(|c| c.id.0.ends_with(suffix))
    });
    let config = h
        .state()
        .ide
        .task_configs()
        .iter()
        .find(|c| c.id.0.ends_with(suffix))
        .unwrap()
        .clone();
    let label = format!("{} ({})", config.label, config.action.label());
    let before = h.state().ide.task_runs().len();
    command(h, ids::RUN_TASK);
    frames(h, 2);
    assert!(matches!(h.state().dialog, Some(Dialog::RunTask(_))));
    h.event(egui::Event::Text(config.label.clone()));
    frames(h, 2);
    h.get_by_label(&label).click_accesskit();
    wait_for(h, "the run to start", STEP, |app| {
        app.ide.task_runs().len() > before
    });
    let run = h.state().ide.task_runs().last().unwrap().id;
    assert_eq!(h.state().ide.task_run(run).unwrap().task, config.id);
    wait_for(h, "the run to finish", Duration::from_secs(900), |app| {
        !app.ide.task_run(run).unwrap().state.is_active()
    });
    frames(h, 2);
    run
}

/// The Build and Test commands (Ctrl+Shift+B and the test task) for the
/// active file's project.
fn run_action(h: &mut H, id: &str) -> ide_core::tasks::RunId {
    let before = h.state().ide.task_runs().len();
    command(h, id);
    super::acceptance::take_the_first_task(h);
    wait_for(h, "the run to start", SLOW, |app| {
        app.ide.task_runs().len() > before
    });
    let run = h.state().ide.task_runs().last().unwrap().id;
    wait_for(h, "the run to finish", Duration::from_secs(900), |app| {
        !app.ide.task_run(run).unwrap().state.is_active()
    });
    frames(h, 2);
    run
}

/// How one ecosystem's workflow goes. Lines are 1-based.
struct Workflow {
    name: &'static str,
    /// Tasks run first through the picker (install, configure).
    prepare: &'static [&'static str],
    /// The file the workflow edits.
    main: &'static str,
    /// A type error typed on a new line after `error_after`.
    error_after: usize,
    error_text: &'static str,
    /// Typed on a new line after `complete_after`, then completed.
    complete_after: usize,
    complete_prefix: &'static str,
    complete_label: &'static str,
    /// The build and test tasks to pick in Run Task, or `None` for the
    /// Build and Test commands (the project's first task of each kind).
    pick: Option<(&'static str, &'static str)>,
    /// Tests the test command reports, all passing.
    tests: &'static [&'static str],
    debug: Option<Debug>,
}

struct Debug {
    /// The file and line of the breakpoint, and a local seen there.
    file: &'static str,
    line: usize,
    local: (&'static str, &'static str),
    /// The build's executable, or `None` for a source program.
    artifact: Option<&'static str>,
    /// Text the program prints after the stop.
    prints: &'static str,
}

fn workflow(f: &Fixture, w: &Workflow) {
    let mut h = launch(f);
    wait_for(&mut h, "the folder", STEP, |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().ide.set_workspace_trust(true).unwrap();

    // ---- Open the project: discovery, then its own preparation ----------
    h.state_mut().ide.request_projects().unwrap();
    wait_for(&mut h, "discovery", SLOW, |app| {
        matches!(app.ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    for task in w.prepare {
        let run = run_task(&mut h, task);
        assert!(
            succeeded(h.state(), run),
            "{task}: {}",
            run_text(h.state(), run)
        );
        h.state_mut().ide.request_projects().unwrap();
    }
    let main = f.root.join(w.main);
    open(&mut h, &main);
    wait_for(&mut h, "the language server", SLOW, service_running);
    let original = active_text(h.state());

    // ---- Diagnostics from the language server, in Problems -------------
    type_after(&mut h, w.error_after, w.error_text);
    let error_line = w.error_after; // zero-based index of the new line
    wait_for(&mut h, "the type error", SLOW, |app| {
        app.ide.problems().iter().any(|f| {
            f.path == main
                && f.problems.iter().any(|p| {
                    p.position.line as usize == error_line
                        && p.severity == ide_core::documents::Severity::Error
                })
        })
    });
    // The Problems panel lists it; its row takes the caret there.
    let problem = h
        .state()
        .ide
        .problems()
        .into_iter()
        .find(|f| f.path == main)
        .unwrap()
        .problems
        .into_iter()
        .find(|p| p.position.line as usize == error_line)
        .unwrap();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    let (message, detail) = ide_workbench::model::problems::row_text(&problem);
    h.get_by_label(&format!(
        "{} {message} {detail}",
        ide_workbench::model::problems::severity_label(problem.severity)
    ))
    .click();
    frames(&mut h, 2);
    assert_eq!(caret(h.state()).0, error_line, "{}", w.name);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 1);
    undo_to(&mut h, &original);

    // ---- Completion: Ctrl+Space, pick, insert, one undo step -----------
    type_after(&mut h, w.complete_after, w.complete_prefix);
    let typed = active_text(h.state());
    let deadline = Instant::now() + SLOW;
    let index = loop {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && !h.state().ide.completion().is_some_and(|c| !c.loading) {
            h.step();
            std::thread::sleep(Duration::from_millis(20));
        }
        let found = h.state().ide.completion().and_then(|c| {
            c.entries
                .iter()
                .position(|e| e.label.trim_start().starts_with(w.complete_label))
        });
        if let Some(index) = found {
            break index;
        }
        let shown = h.state().ide.completion().map(|c| {
            c.entries
                .iter()
                .take(20)
                .map(|e| e.label.clone())
                .collect::<Vec<_>>()
        });
        h.key_press(Key::Escape);
        h.step();
        assert!(
            Instant::now() < deadline,
            "completion: {shown:?}; text: {}",
            active_text(h.state())
        );
        std::thread::sleep(Duration::from_millis(500));
    };
    for _ in 0..index {
        h.key_press(Key::ArrowDown);
    }
    h.step();
    h.key_press(Key::Enter);
    wait_for(&mut h, "the completion", STEP, |app| {
        active_text(app) != typed && active_text(app).contains(w.complete_label)
    });
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), typed, "one undo step");
    undo_to(&mut h, &original);
    let doc = h.state().active().unwrap();
    assert!(!h.state().ide.document(doc).unwrap().is_dirty());

    // ---- Build (Ctrl+Shift+B) and tests, shown in the Run window -------
    let build = match w.pick {
        Some((build, _)) => run_task(&mut h, build),
        None => run_action(&mut h, ids::BUILD_TASK),
    };
    assert!(
        succeeded(h.state(), build),
        "{}",
        run_text(h.state(), build)
    );
    let test = match w.pick {
        Some((_, test)) => run_task(&mut h, test),
        None => run_action(&mut h, ids::TEST_TASK),
    };
    assert!(succeeded(h.state(), test), "{}", run_text(h.state(), test));
    let mut results: Vec<(String, TestOutcome)> = h
        .state()
        .ide
        .task_run(test)
        .unwrap()
        .tests
        .iter()
        .map(|t| (t.result.name.clone(), t.result.outcome))
        .collect();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected: Vec<(String, TestOutcome)> = w
        .tests
        .iter()
        .map(|t| ((*t).to_owned(), TestOutcome::Passed))
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(results, expected, "{}", run_text(h.state(), test));
    h.get_by_label_contains(&format!("Tests ({} passed", w.tests.len()));

    // ---- Debug: F9 on the line, F5, the local, continue to the end -----
    let Some(d) = &w.debug else {
        return;
    };
    let file = f.root.join(d.file);
    open(&mut h, &file);
    keyboard_to_line(&mut h, d.line);
    h.key_press(Key::F9);
    frames(&mut h, 1);
    assert!(
        h.state()
            .ide
            .breakpoints()
            .get(file.as_path())
            .is_some_and(|l| l.contains(&(d.line as u32))),
        "breakpoint at {}",
        d.line
    );
    let targets = h.state().debug_targets();
    let target = match d.artifact {
        Some(name) => targets
            .iter()
            .find(|t| matches!(t, DebugTarget::Artifact { run, target } if *run == build && target == name)),
        None => targets
            .iter()
            .find(|t| matches!(t, DebugTarget::Program { path, .. } if *path == file)),
    }
    .unwrap_or_else(|| panic!("{targets:?}"))
    .clone();
    h.state_mut().debug.model.target = Some(target);
    h.key_press(Key::F5);
    let line = d.line as u32;
    wait_for(&mut h, "the breakpoint", SLOW, |app| {
        app.ide.debug_position() == Some((file.as_path(), line))
            && app
                .ide
                .debug_session()
                .is_some_and(|s| *s.state() == SessionState::Stopped && !s.scopes().is_empty())
    });
    frames(&mut h, 2);
    // The locals, opened in the debug panel as a person would.
    let session = h.state().ide.debug_session().unwrap();
    let reference = session.scopes()[0].reference;
    let scope = session.scopes()[0].name.clone();
    if session.children(reference).is_none() {
        h.state_mut().toasts.clear();
        frames(&mut h, 2);
        h.get_by_label(&scope).click();
    }
    let (name, value) = d.local;
    wait_for(&mut h, "the local", STEP, |app| {
        matches!(
            app.ide.debug_session().unwrap().children(reference),
            Some(Children::Loaded { items, .. })
                if items.iter().any(|v| v.name == name && v.value == value)
        )
    });
    frames(&mut h, 2);
    let shown = format!("{name} = {value}");
    if h.query_by_label_contains(&shown).is_none() {
        // Loaded (for the prediction) but not yet opened in the panel.
        h.state_mut().toasts.clear();
        frames(&mut h, 2);
        h.get_by_label(&scope).click();
        frames(&mut h, 3);
    }
    h.get_by_label_contains(&shown);
    // F5 continues to the end; the program's output is in the console.
    h.key_press(Key::F5);
    wait_for(&mut h, "the end of the session", SLOW, |app| {
        app.ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });
    let console: String = h
        .state()
        .ide
        .debug_sessions()
        .iter()
        .filter_map(|s| h.state().ide.debug_session_by_id(s.id))
        .flat_map(|s| s.console().map(|l| format!("{}\n", l.text)))
        .collect();
    assert!(console.contains(d.prints), "{console}");
}

// ---- Java: a Maven reactor (java_real's fixture) ------------------------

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

const MAIN_JAVA: &str = "package shop.app;

import shop.core.Prices;

public class Main {
    public static void main(String[] args) {
        System.out.println(\"total=\" + Prices.withVat(100));
    }
}
";

const MAIN_TEST: &str = "package shop.app;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;
import shop.core.Prices;

class MainTest {
    @Test
    void addsVat() {
        assertEquals(120, Prices.withVat(100));
    }
}
";

const JUNIT: &str = "<dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency>";

fn maven_shop() -> Fixture {
    let f = new_fixture();
    write(
        &f,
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
    write(&f, "core/pom.xml", &module("core", ""));
    write(
        &f,
        "app/pom.xml",
        &module(
            "app",
            &format!(
                "<dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1.0</version></dependency>{JUNIT}"
            ),
        ),
    );
    write(&f, "core/src/main/java/shop/core/Prices.java", PRICES);
    write(&f, "app/src/main/java/shop/app/Main.java", MAIN_JAVA);
    write(&f, "app/src/test/java/shop/app/MainTest.java", MAIN_TEST);
    f
}

#[test]
#[ignore = "requires a JDK 21, Maven, Maven Central, jdtls ($JDTLS_HOME) and Python 3"]
fn java_through_the_desktop_app() {
    tools(&[
        ("java", &["-version"]),
        ("mvn", &["--version"]),
        ("python3", &["--version"]),
    ]);
    eprintln!("tool: JDTLS_HOME={:?}", std::env::var_os("JDTLS_HOME"));
    let f = maven_shop();
    workflow(
        &f,
        &Workflow {
            name: "java",
            prepare: &[],
            main: "app/src/main/java/shop/app/Main.java",
            error_after: 6,
            error_text: "String wrong = 1;",
            complete_after: 6,
            complete_prefix: "Prices.withV",
            complete_label: "withVat",
            pick: None,
            tests: &["shop.app.MainTest.addsVat"],
            // Java debugging is deferred to P4-026 (owner decision D2).
            debug: None,
        },
    );
}

// ---- JavaScript and TypeScript: an npm package (javascript_real's tools) -

const PRICE_TS: &str = "/** Adds twenty percent. */
export function withVat(net: number): number {
  return net * 1.2;
}
";

const MAIN_TS: &str = "import { withVat } from \"./price\";

const total: number = withVat(100);
console.log(`total ${total}`);
";

const PRICE_TEST_TS: &str = "import { describe, expect, it } from \"vitest\";
import { withVat } from \"./price\";

describe(\"vat\", () => {
  it(\"adds twenty percent\", () => {
    expect(withVat(100)).toBe(120);
  });
});
";

const CLI_JS: &str = "function main(args) {
  const count = args.length;
  const answer = count + 41;
  console.log(`answer ${answer}`);
}
main([\"one\"]);
";

fn npm_shop() -> Fixture {
    let f = new_fixture();
    write(
        &f,
        "package.json",
        r#"{ "name": "shop", "version": "1.0.0", "private": true,
  "scripts": { "build": "tsc -p .", "test": "vitest run" },
  "devDependencies": { "typescript": "5.9.3", "vitest": "3.2.4" } }"#,
    );
    write(
        &f,
        "tsconfig.json",
        r#"{ "compilerOptions": { "outDir": "dist", "rootDir": "src", "module": "commonjs",
  "target": "es2022", "strict": true, "sourceMap": true },
  "include": ["src/**/*.ts"], "exclude": ["src/**/*.test.ts"] }"#,
    );
    write(&f, "src/price.ts", PRICE_TS);
    write(&f, "src/main.ts", MAIN_TS);
    write(&f, "src/price.test.ts", PRICE_TEST_TS);
    write(&f, "tools/cli.js", CLI_JS);
    f
}

#[test]
#[ignore = "requires Node.js 22, npm, the npm registry, typescript-language-server and js-debug ($JS_DEBUG_HOME)"]
fn typescript_through_the_desktop_app() {
    tools(&[
        ("node", &["--version"]),
        ("npm", &["--version"]),
        ("typescript-language-server", &["--version"]),
    ]);
    eprintln!(
        "tool: JS_DEBUG_HOME={:?}",
        std::env::var_os("JS_DEBUG_HOME")
    );
    let f = npm_shop();
    workflow(
        &f,
        &Workflow {
            name: "typescript",
            prepare: &["install"],
            main: "src/main.ts",
            error_after: 3,
            error_text: "const wrong: string = total;",
            complete_after: 3,
            complete_prefix: "withV",
            complete_label: "withVat",
            // The Test command takes the first test task, the package's
            // `test` script, whose output is not read as test results;
            // the Vitest task is picked in Run Task.
            pick: Some(("tsc:build", "test:.")),
            tests: &["src/price.test.ts > vat > adds twenty percent"],
            debug: Some(Debug {
                file: "tools/cli.js",
                line: 3,
                local: ("count", "1"),
                artifact: None,
                prints: "answer 42",
            }),
        },
    );
}

// ---- C and C++: a CMake project with GoogleTest (cpp_real's fixture) -----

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

TEST(Ops, Subtracts) { EXPECT_EQ(ops_sub(3, 1), 2); }
";

fn cmake_calc() -> Fixture {
    let f = new_fixture();
    write(
        &f,
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(calc LANGUAGES C CXX)\nenable_testing()\nadd_subdirectory(src)\nadd_subdirectory(tests)\n",
    );
    write(
        &f,
        "src/CMakeLists.txt",
        "add_library(ops STATIC ops.c)\ntarget_include_directories(ops PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})\nadd_executable(calc main.cpp)\ntarget_link_libraries(calc PRIVATE ops)\n",
    );
    write(&f, "src/ops.h", OPS_H);
    write(&f, "src/ops.c", OPS_C);
    write(&f, "src/main.cpp", MAIN_CPP);
    write(
        &f,
        "tests/CMakeLists.txt",
        "find_package(GTest REQUIRED)\nadd_executable(ops_test ops_test.cpp)\ntarget_link_libraries(ops_test PRIVATE ops GTest::gtest_main)\ninclude(GoogleTest)\ngtest_discover_tests(ops_test)\n",
    );
    write(&f, "tests/ops_test.cpp", TEST_CPP);
    f
}

#[test]
#[ignore = "requires a C/C++ compiler, CMake, GoogleTest, clangd and lldb-dap"]
fn cpp_through_the_desktop_app() {
    tools(&[
        ("cmake", &["--version"]),
        ("c++", &["--version"]),
        ("clangd", &["--version"]),
        ("clangd-18", &["--version"]),
        ("lldb-dap", &["--version"]),
        ("lldb-dap-18", &["--version"]),
    ]);
    let f = cmake_calc();
    workflow(
        &f,
        &Workflow {
            name: "cpp",
            // Configure first: clangd reads the compile database it writes.
            prepare: &["cmake:configure:Debug"],
            main: "src/main.cpp",
            error_after: 5,
            error_text: "int wrong = \"text\";",
            complete_after: 5,
            complete_prefix: "ops_s",
            complete_label: "ops_sub",
            // The Build command takes the first build task, ASan, which
            // is not configured here; Debug is picked in Run Task.
            pick: Some(("cmake:build:Debug", "cmake:test:Debug")),
            tests: &["Ops.Adds", "Ops.Subtracts"],
            debug: Some(Debug {
                file: "src/main.cpp",
                line: 6,
                local: ("value", "5"),
                artifact: Some("calc"),
                prints: "calc 5",
            }),
        },
    );
}
