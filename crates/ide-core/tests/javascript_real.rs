//! The JavaScript and TypeScript vertical slice against real tools: a
//! pnpm workspace (a TypeScript library, a web package tested with
//! Vitest, a JavaScript API tested with Jest) installed, built with the
//! project's own TypeScript, checked, tested and run; uncaught errors
//! mapped to TypeScript sources; untrusted folders and a missing Node;
//! typescript-language-server diagnostics, completion, hover and
//! definition across workspace packages; and Node.js debugging through
//! js-debug.
//!
//! The tests need Node.js 20 or newer (22 for debugging), pnpm, network
//! access to the npm registry, for the language-server test
//! `typescript-language-server`, and for the debugging test js-debug (the
//! `js-debug-dap` release unpacked in `$JS_DEBUG_HOME`). They are opt-in:
//! `cargo test -p ide-core --test javascript_real -- --ignored --test-threads=1`.
//! CI runs them in the real-toolchains job.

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
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

const CORE: &str = "/** Adds VAT to a net price. */
export function addVat(net: number, rate = 0.2): number {
  return Math.round(net * (1 + rate) * 100) / 100;
}

export function failing(): never {
  throw new Error(\"core failed\");
}
";

const PRICE: &str = "import { addVat } from \"@shop/core\";

export const label = (net: number): string => `$${addVat(net).toFixed(2)}`;
";

const PRICE_TEST: &str = "import { describe, expect, it } from \"vitest\";
import { addVat } from \"../../../packages/core/src/index\";

describe(\"vat\", () => {
  it(\"adds twenty percent\", () => {
    expect(addVat(10)).toBe(12);
  });
  it(\"is wrong on purpose\", () => {
    expect(addVat(10)).toBe(13);
  });
});
";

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

/// The pnpm version on this machine, pinned in `packageManager` so pnpm
/// never fetches another one.
fn pnpm_version() -> String {
    let out = std::process::Command::new(if cfg!(windows) { "pnpm.cmd" } else { "pnpm" })
        .arg("--version")
        .output()
        .expect("pnpm is installed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn shop() -> Fixture {
    let f = Fixture::new("shop");
    f.write(
        "package.json",
        &format!(
            r#"{{ "name": "shop", "private": true, "packageManager": "pnpm@{}",
  "devDependencies": {{ "typescript": "5.9.3" }} }}"#,
            pnpm_version()
        ),
    );
    f.write(
        "pnpm-workspace.yaml",
        "packages:\n  - \"packages/*\"\n  - \"apps/*\"\n",
    );
    f.write(
        "tsconfig.json",
        r#"{ "files": [], "references": [{ "path": "packages/core" }, { "path": "apps/web" }] }"#,
    );
    f.write(
        "packages/core/package.json",
        r#"{ "name": "@shop/core", "version": "1.0.0", "main": "dist/index.js", "types": "dist/index.d.ts" }"#,
    );
    f.write(
        "packages/core/tsconfig.json",
        r#"{ "compilerOptions": { "composite": true, "outDir": "dist", "rootDir": "src", "sourceMap": true,
  "declaration": true, "declarationMap": true, "module": "commonjs", "target": "es2022", "strict": true } }"#,
    );
    f.write("packages/core/src/index.ts", CORE);
    f.write(
        "apps/web/package.json",
        r#"{ "name": "@shop/web", "version": "1.0.0", "scripts": { "test": "vitest run" },
  "dependencies": { "@shop/core": "workspace:*" },
  "devDependencies": { "vitest": "3.2.4", "typescript": "5.9.3" } }"#,
    );
    f.write(
        "apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "composite": true, "outDir": "dist", "rootDir": "src", "module": "commonjs",
  "target": "es2022", "strict": true }, "references": [{ "path": "../../packages/core" }],
  "include": ["src/**/*.ts"], "exclude": ["src/**/*.test.ts"] }"#,
    );
    f.write("apps/web/src/price.ts", PRICE);
    f.write("apps/web/src/price.test.ts", PRICE_TEST);
    f.write(
        "apps/api/package.json",
        r#"{ "name": "@shop/api", "version": "1.0.0", "main": "src/main.js",
  "scripts": { "test": "jest" }, "devDependencies": { "jest": "30.2.0" } }"#,
    );
    f.write(
        "apps/api/src/main.js",
        "const total = (items) => items.reduce((sum, i) => sum + i.price, 0);\n\
         console.log(\"total\", total([{ price: 2 }, { price: 3 }]));\n\
         if (process.env.FAIL) require(\"../../../packages/core/dist/index.js\").failing();\n\
         module.exports = { total };\n",
    );
    f.write(
        "apps/api/src/main.test.js",
        "const { total } = require(\"./main\");\n\
         test(\"sums prices\", () => { expect(total([{ price: 1 }])).toBe(1); });\n\
         test(\"fails on purpose\", () => { expect(total([])).toBe(1); });\n",
    );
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

const PROJECT: &str = "sorite.javascript/project#.";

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

fn install(ide: &mut Ide) {
    let (run, state) = run(ide, "install");
    assert!(succeeded(&state), "{state:?}\n{}", output(ide, run));
}

#[test]
#[ignore = "requires Node.js, pnpm and the npm registry"]
fn a_pnpm_workspace_installs_builds_checks_tests_and_runs() {
    let f = shop();
    let mut ide = ide(&f, true);
    let expected: Vec<(TargetKind, String, String)> = [
        (TargetKind::Package, "shop", "."),
        (TargetKind::Package, "@shop/api", "apps/api"),
        (TargetKind::Binary, "apps/api/src/main.js", "apps/api"),
        (TargetKind::Test, "@shop/api tests", "apps/api"),
        (TargetKind::Package, "@shop/web", "apps/web"),
        (TargetKind::Test, "@shop/web tests", "apps/web"),
        (TargetKind::Package, "@shop/core", "packages/core"),
    ]
    .iter()
    .map(|(k, n, p)| (*k, (*n).to_owned(), (*p).to_owned()))
    .collect();
    assert_eq!(shape(&ide, PROJECT), expected);

    install(&mut ide);
    assert!(f.root.join("pnpm-lock.yaml").is_file(), "pnpm ran, not npm");

    // The project's own TypeScript builds the references.
    let (build, state) = run(&mut ide, "tsc:build");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, build));
    assert!(f.root.join("packages/core/dist/index.js.map").is_file());

    // Vitest: one passes, one fails at its line.
    let (test, state) = run(&mut ide, "test:apps/web");
    assert!(failed(&state), "{state:?}");
    assert_eq!(
        results(&ide, test),
        [
            (
                "src/price.test.ts > vat > adds twenty percent".into(),
                TestOutcome::Passed
            ),
            (
                "src/price.test.ts > vat > is wrong on purpose".into(),
                TestOutcome::Failed
            ),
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
        Some((f.root.join("apps/web/src/price.test.ts"), 9)),
        "{failure:?}"
    );

    // Jest: the same, from its JSON report.
    let (test, state) = run(&mut ide, "test:apps/api");
    assert!(failed(&state), "{state:?}");
    assert_eq!(
        results(&ide, test),
        [
            ("fails on purpose".into(), TestOutcome::Failed),
            ("sums prices".into(), TestOutcome::Passed),
        ],
        "{}",
        output(&ide, test)
    );

    // A type error is a problem at its line and column.
    f.write(
        "packages/core/src/index.ts",
        &CORE.replace(
            "return Math.round",
            "const wrong: string = 1;\n  return Math.round",
        ),
    );
    let (check, state) = run(&mut ide, "tsc:check:packages/core");
    assert!(failed(&state), "{state:?}");
    let view = ide.task_run(check).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.severity == TaskSeverity::Error)
        .unwrap_or_else(|| panic!("{:?}\n{}", view.problems, output(&ide, check)));
    assert_eq!(
        (problem.diagnostic.line, problem.diagnostic.column),
        (3, Some(9))
    );
    assert!(problem.diagnostic.message.contains("TS2322"), "{problem:?}");
    assert_eq!(
        problem.location.as_deref(),
        Some(f.root.join("packages/core/src/index.ts").as_path())
    );
    f.write("packages/core/src/index.ts", CORE);

    // Runs: the API prints its total; with FAIL set, the error thrown in
    // the compiled library points at the TypeScript line.
    let (main, state) = run(&mut ide, "node:run:apps/api/src/main.js");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, main));
    assert!(output(&ide, main).contains("total 5"));
    let id = task(&ide, "node:run:apps/api/src/main.js");
    let mut config = ide
        .task_configs()
        .iter()
        .find(|c| c.id == id)
        .unwrap()
        .clone();
    config.env.push(ide_core::tasks::EnvOverride {
        name: "FAIL".into(),
        value: "1".into(),
        secret: false,
    });
    ide.update_task(config).unwrap();
    let (main, state) = run(&mut ide, "node:run:apps/api/src/main.js");
    assert!(failed(&state), "{state:?}");
    let view = ide.task_run(main).unwrap();
    let problem = view
        .problems
        .iter()
        .find(|p| p.diagnostic.message.contains("core failed"))
        .unwrap_or_else(|| panic!("{:?}\n{}", view.problems, output(&ide, main)));
    assert_eq!(problem.diagnostic.line, 7, "{problem:?}");
    assert_eq!(
        problem.location.as_deref(),
        Some(f.root.join("packages/core/src/index.ts").as_path())
    );
}

#[test]
#[ignore = "requires Node.js"]
fn untrusted_folders_refuse_tasks_and_a_vanished_node_is_reported_missing() {
    let f = Fixture::new("scripts");
    f.write("hello.mjs", "console.log(`node ${process.version}`);\n");
    let mut ide = ide(&f, false);
    let hello = task(&ide, "node:run:hello.mjs");
    let err = ide.run_task(&hello).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");
    assert!(ide.task_runs().is_empty());

    ide.set_workspace_trust(true).unwrap();
    let (run_id, state) = run(&mut ide, "node:run:hello.mjs");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, run_id));
    assert!(output(&ide, run_id).contains("node v"));

    // A Node that is chosen and then removed.
    let project = "sorite.javascript/project#.";
    let node = which_node();
    let gone = f.config.parent().unwrap().join("gone-node/bin");
    fs::create_dir_all(&gone).unwrap();
    let exe = format!("node{}", std::env::consts::EXE_SUFFIX);
    fs::copy(&node, gone.join(&exe)).unwrap();
    ide.select_toolchain(project, Some(&gone.join(&exe)))
        .unwrap();
    fs::remove_dir_all(gone.parent().unwrap()).unwrap();
    match ide.toolchain_status(project).unwrap() {
        Ok(ide_core::languages::provider::ToolchainStatus::Missing { guidance, .. }) => {
            assert!(guidance.contains("no longer exists"), "{guidance}")
        }
        other => panic!("{other:?}"),
    }
    let err = ide
        .select_toolchain(project, Some(&f.root.join("hello.mjs")))
        .unwrap_err();
    assert!(err.contains("not a node program"), "{err}");
}

fn which_node() -> PathBuf {
    let out = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .expect("node is installed");
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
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

fn diagnostics_on(ide: &Ide, doc: DocumentId, line: usize) -> Vec<String> {
    let doc = ide.document(doc).unwrap();
    doc.diagnostics
        .iter()
        .filter(|d| doc.text.char_to_position(d.range.start).line == line)
        .map(|d| d.message.clone())
        .collect()
}

#[test]
#[ignore = "requires Node.js, pnpm, the npm registry and typescript-language-server"]
fn the_typescript_server_understands_the_workspace_across_packages() {
    let f = shop();
    f.write(
        "apps/web/src/price.ts",
        &format!("{PRICE}export const wrong: string = addVat(1);\naddV\n"),
    );
    let mut ide = ide(&f, true);
    install(&mut ide);
    let (build, state) = run(&mut ide, "tsc:build");
    // `price.ts` has errors on purpose; the library builds first.
    assert!(failed(&state), "{state:?}\n{}", output(&ide, build));
    assert!(f.root.join("packages/core/dist/index.d.ts.map").is_file());

    let price = ide
        .open_file(&f.root.join("apps/web/src/price.ts"))
        .unwrap();
    poll_for(&mut ide, "typescript-language-server", |ide| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(price).semantic
        {
            panic!("the server failed to start: {message}");
        }
        matches!(
            ide.language_status(price).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    assert_eq!(ide.service_root_of(price), Some(f.root.as_path()));

    // The type error on line 3 (zero-based).
    poll_for(&mut ide, "diagnostics", |ide| {
        !diagnostics_on(ide, price, 3).is_empty()
    });
    assert!(
        diagnostics_on(&ide, price, 3)
            .iter()
            .any(|m| m.contains("not assignable to type 'string'")),
        "{:?}",
        diagnostics_on(&ide, price, 3)
    );

    // Completion offers the other package's export.
    caret(&mut ide, price, 4, 4);
    poll_for(&mut ide, "completion", |ide| {
        let _ = ide.request_completion(price, CompletionTrigger::Invoked);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label == "addVat"))
    });
    ide.completion_close();

    // Hover shows the documentation from `@shop/core`.
    let at = caret(&mut ide, price, 2, 50);
    poll_for(&mut ide, "hover", |ide| {
        let _ = ide.request_hover(price, at);
        for _ in 0..40 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hover().is_some_and(|h| h.text.contains("Adds VAT"))
    });

    // Definition reaches the library's TypeScript source through its
    // declaration map.
    caret(&mut ide, price, 2, 50);
    let mut target = None;
    poll_for(&mut ide, "definition", |ide| {
        let _ = ide.goto_definition(price);
        for _ in 0..60 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    target = Some(doc);
                }
            }
            if target.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        target.is_some_and(|d| {
            ide.document(d)
                .is_some_and(|doc| doc.path.ends_with("packages/core/src/index.ts"))
        })
    });
}

#[test]
#[ignore = "requires Node.js 22 and js-debug (the js-debug-dap release) in $JS_DEBUG_HOME"]
fn node_debug_stops_in_a_child_session_and_passes_arguments_through_js_debug() {
    use ide_core::debug::{Children, SessionState};
    let f = Fixture::new("dbg");
    f.write(
        "package.json",
        "{ \"name\": \"dbg\", \"type\": \"module\" }\n",
    );
    f.write(
        "main.mjs",
        "function main(args) {
  const a = args.length;
  const b = a + 41;
  console.log(`answer ${b} ${args.join(\"|\")}`);
}
main(process.argv.slice(2));
",
    );
    let main = f.root.join("main.mjs");
    let mut ide = ide(&f, true);
    ide.toggle_breakpoint(&main, 3).unwrap();
    ide.debug_program_with(PROJECT, &main, vec!["one two".into()])
        .unwrap();
    poll_for(&mut ide, "the stop at line 3", |ide| {
        let sessions = ide.debug_sessions();
        assert!(
            sessions
                .iter()
                .all(|s| !matches!(s.state, SessionState::Failed(_))),
            "{sessions:?}"
        );
        let s = ide.debug_session().unwrap();
        *s.state() == SessionState::Stopped
            && s.frames().first().is_some_and(|f| f.line == 3)
            && !s.scopes().is_empty()
    });
    // js-debug launches the program and debugs it in a child session on
    // its own server; the stopped session is that child.
    let sessions = ide.debug_sessions();
    let focused = sessions.iter().find(|s| s.focused).unwrap();
    assert!(focused.parent.is_some(), "{sessions:?}");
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
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });
    let console: String = ide
        .debug_sessions()
        .iter()
        .filter_map(|s| ide.debug_session_by_id(s.id))
        .flat_map(|s| s.console().map(|l| format!("{}\n", l.text)))
        .collect();
    assert!(console.contains("answer 42 one two"), "{console}");
}

/// The person's own `node --inspect` program (P4-037): a breakpoint stops
/// it, and ending the session leaves it running to its end.
#[test]
#[ignore = "requires Node.js 22 and js-debug (the js-debug-dap release) in $JS_DEBUG_HOME"]
fn js_debug_attaches_to_a_listening_program_and_detaching_leaves_it_running() {
    use ide_core::debug::{Children, SessionState};
    use std::io::{BufRead, BufReader, Read};
    let f = Fixture::new("svc");
    f.write(
        "package.json",
        "{ \"name\": \"svc\", \"type\": \"module\" }\n",
    );
    f.write(
        "svc.mjs",
        "let n = 0;
function tick() {
  const doubled = n * 2;
  n += 1;
  return doubled;
}
const timer = setInterval(() => {
  tick();
  if (n > 400) {
    clearInterval(timer);
    console.log(\"svc done\");
  }
}, 50);
",
    );
    let script = f.root.join("svc.mjs");
    let mut program = std::process::Command::new("node")
        .arg("--inspect=127.0.0.1:0")
        .arg(&script)
        .current_dir(&f.root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Node says where it listens; the rest is read so that it never blocks.
    let mut said = BufReader::new(program.stderr.take().unwrap());
    let mut line = String::new();
    said.read_line(&mut line).unwrap();
    std::thread::spawn(move || std::io::copy(&mut said, &mut std::io::sink()));
    let port: u16 = line
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no inspector address in {line:?}"));

    let mut ide = ide(&f, true);
    ide.toggle_breakpoint(&script, 5).unwrap();
    let id = ide
        .debug_attach_endpoint(PROJECT, &format!("127.0.0.1:{port}"))
        .unwrap();
    poll_for(&mut ide, "the breakpoint", |ide| {
        let sessions = ide.debug_sessions();
        assert!(
            sessions
                .iter()
                .all(|s| !matches!(s.state, SessionState::Failed(_))),
            "{sessions:?}"
        );
        let s = ide.debug_session().unwrap();
        *s.state() == SessionState::Stopped
            && s.frames().first().is_some_and(|f| f.line == 5)
            && !s.scopes().is_empty()
    });
    let locals = ide.debug_session().unwrap().scopes()[0].reference;
    ide.debug_expand(locals).unwrap();
    poll_for(&mut ide, "the locals", |ide| {
        matches!(
            ide.debug_session().unwrap().children(locals),
            Some(Children::Loaded { items, .. }) if items.iter().any(|v| v.name == "doubled")
        )
    });
    ide.toggle_breakpoint(&script, 5).unwrap();
    ide.debug_stop_session(id);
    poll_for(&mut ide, "the detach", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });
    assert!(program.try_wait().unwrap().is_none(), "detaching ended it");
    assert!(program.wait().unwrap().success());
    let mut out = String::new();
    program
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(out.contains("svc done"), "{out}");
}

/// Serves `root`'s files as a development server would, until the test ends.
fn serve(root: PathBuf) -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let root = root.clone();
            // The browser opens connections it does not use at once.
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else {
                    return;
                };
                lines
                    .by_ref()
                    .take_while(|l| l.as_ref().is_ok_and(|l| !l.is_empty()))
                    .for_each(drop);
                let path = first.split(' ').nth(1).unwrap_or("/");
                let (file, kind) = match path {
                    "/" => ("index.html", "text/html"),
                    other => (&other[1..], "text/javascript"),
                };
                let (status, body) = match fs::read(root.join(file)) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            });
        }
    });
    port
}

/// A browser that needs longer to start than js-debug's own 10 seconds is
/// waited for: the session said "Could not attach to main target".
#[test]
#[cfg(unix)]
#[ignore = "requires Node.js 22, a Chromium-based browser, a display and js-debug (the js-debug-dap release) in $JS_DEBUG_HOME"]
fn js_debug_waits_for_a_browser_that_starts_slowly() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let browser = std::env::var_os("CHROME_PATH")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::env::split_paths(&path).map(|f| f.join("google-chrome")))
        .chain(["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into()])
        .find(|p| p.is_file())
        .expect("Google Chrome, or a browser in $CHROME_PATH");
    let dir = tempfile::tempdir().unwrap();
    let slow = dir.path().join("browser");
    fs::write(
        &slow,
        format!("#!/bin/sh\nsleep 12\nexec '{}' \"$@\"\n", browser.display()),
    )
    .unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o700)).unwrap();
    // The browser is named by the environment, so in a process of its own.
    let ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["js_debug_stops_in_a_page_of_a_real_browser", "--exact"])
        .args(["--ignored", "--nocapture"])
        .env("CHROME_PATH", &slow)
        .status()
        .unwrap();
    assert!(ended.success());
}

/// P4-037: a page of this computer stops at a breakpoint in the file it was
/// served from, in a real browser with a profile of its own.
#[test]
#[ignore = "requires Node.js 22, a Chromium-based browser, a display and js-debug (the js-debug-dap release) in $JS_DEBUG_HOME"]
fn js_debug_stops_in_a_page_of_a_real_browser() {
    use ide_core::debug::{Children, SessionState};
    let profiles = || {
        fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("sorite-page-"))
            .count()
    };
    let before = profiles();
    let f = Fixture::new("site");
    f.write("package.json", "{ \"name\": \"site\" }\n");
    f.write(
        "index.html",
        "<!doctype html><title>site</title><script src=\"/app.js\"></script>\n",
    );
    f.write(
        "app.js",
        "let n = 0;
function tick() {
  const doubled = n * 2;
  n += 1;
  return doubled;
}
setInterval(tick, 50);
",
    );
    let script = f.root.join("app.js");
    let port = serve(f.root.clone());
    let mut ide = ide(&f, true);
    ide.toggle_breakpoint(&script, 5).unwrap();
    let id = ide
        .debug_page(PROJECT, &format!("http://127.0.0.1:{port}/"), &f.root)
        .unwrap();
    assert_eq!(profiles(), before + 1);
    poll_for(&mut ide, "the breakpoint", |ide| {
        let sessions = ide.debug_sessions();
        assert!(
            sessions
                .iter()
                .all(|s| !matches!(s.state, SessionState::Failed(_))),
            "{sessions:?}"
        );
        let s = ide.debug_session().unwrap();
        *s.state() == SessionState::Stopped
            && s.frames()
                .first()
                .is_some_and(|f| f.line == 5 && f.path.as_deref() == Some(script.as_path()))
            && !s.scopes().is_empty()
    });
    let locals = ide.debug_session().unwrap().scopes()[0].reference;
    ide.debug_expand(locals).unwrap();
    poll_for(&mut ide, "the locals", |ide| {
        matches!(
            ide.debug_session().unwrap().children(locals),
            Some(Children::Loaded { items, .. }) if items.iter().any(|v| v.name == "doubled")
        )
    });
    // Ending the session closes the browser and deletes its profile.
    ide.debug_stop_session(id);
    poll_for(&mut ide, "the end of the browser", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live()) && profiles() == before
    });
}

const JS_PREDICT: &str = "function classify(a, b) {
  const c = a * 2 - b;
  if (c > 10) {
    return c / 4;
  }
  const d = c % 4;
  return d;
}
function size(s) {
  return s.length;
}
const r = classify(9, 2);
console.log(`r=${r}`);
console.log(`n=${size(null)}`);
";

/// Task 020: predictions made at a js-debug stop match the steps and the
/// failure that follow.
#[test]
#[ignore = "requires Node.js 22 and js-debug (the js-debug-dap release) in $JS_DEBUG_HOME"]
fn js_debug_predictions_match_the_run() {
    use ide_core::debug::SessionState;
    use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
    use ide_core::prediction::PredictionView;

    fn predicted(ide: &mut Ide, line: u32) -> std::sync::Arc<PredictResult> {
        poll_for(ide, "a prediction", |ide| {
            // Prediction waits for Locals to be opened (js-debug may run
            // getters to show values).
            // js-debug names the scope "Local: <function>".
            let scopes = ide.debug_session().unwrap().scopes().to_vec();
            if let Some(scope) = scopes.iter().find(|s| !s.expensive)
                && ide
                    .debug_session()
                    .unwrap()
                    .children(scope.reference)
                    .is_none()
            {
                ide.debug_expand(scope.reference).unwrap();
            }
            matches!(ide.prediction(), PredictionView::Ready { result, .. } if result.path.first() == Some(&line))
                || matches!(ide.prediction(), PredictionView::Unavailable(why) if !why.contains("in the Debug panel to predict"))
        });
        match ide.prediction() {
            PredictionView::Ready { result, .. } => std::sync::Arc::clone(result),
            other => panic!("no prediction at line {line}: {other:?}"),
        }
    }
    fn stopped_at(ide: &Ide, line: u32) -> bool {
        ide.debug_session().is_some_and(|s| {
            *s.state() == SessionState::Stopped
                && s.frames().first().is_some_and(|f| f.line == line)
                && !s.scopes().is_empty()
        })
    }

    let f = Fixture::new("predict");
    f.write(
        "package.json",
        "{ \"name\": \"predict\", \"type\": \"module\" }\n",
    );
    f.write("main.mjs", JS_PREDICT);
    let main = f.root.join("main.mjs");
    let mut ide = ide(&f, true);
    ide.toggle_breakpoint(&main, 2).unwrap();
    ide.toggle_breakpoint(&main, 10).unwrap();
    ide.debug_program_with(PROJECT, &main, Vec::new()).unwrap();
    poll_for(&mut ide, "the stop in classify", |ide| stopped_at(ide, 2));

    let result = predicted(&mut ide, 2);
    let assigned: Vec<_> = result
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            PredictKind::Assigned { name, value } => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(assigned, [("c", "16")], "{result:?}");
    assert_eq!(result.path, [2, 3, 4], "{result:?}");
    assert!(
        matches!(&result.end, PredictEnd::Returns { line: 4, value: Some(v) } if v == "4"),
        "{result:?}"
    );
    assert!(
        result
            .evidence
            .iter()
            .any(|e| e.starts_with("a = 9 (observed")),
        "{result:?}"
    );

    // Step for real: the lines run are the predicted ones.
    let mut visited = vec![2];
    for _ in 0..6 {
        let suspend = ide.debug_session().unwrap().suspend_generation();
        ide.debug_step_over().unwrap();
        poll_for(&mut ide, "a step", |ide| {
            ide.debug_session().is_some_and(|s| {
                *s.state() == SessionState::Stopped && s.suspend_generation() > suspend
            }) && ide.debug_position().is_some()
        });
        let (path, line) = ide.debug_position().unwrap();
        if path != main || !(2..=8).contains(&line) {
            break;
        }
        if visited.last() != Some(&line) {
            visited.push(line);
        }
    }
    assert_eq!(&visited[..3], [2, 3, 4], "ran {visited:?}");
    assert!(!visited.contains(&6), "ran {visited:?}");

    // A certain failure, predicted, then observed.
    ide.debug_continue().unwrap();
    poll_for(&mut ide, "the stop in size", |ide| stopped_at(ide, 10));
    let result = predicted(&mut ide, 10);
    let failure = "Cannot read properties of null (reading 'length')";
    assert!(
        matches!(&result.end, PredictEnd::Fails { line: 10, message } if message.contains(failure)),
        "{result:?}"
    );
    ide.toggle_breakpoint(&main, 2).unwrap();
    ide.toggle_breakpoint(&main, 10).unwrap();
    ide.debug_continue().unwrap();
    poll_for(&mut ide, "the end", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
            || ide.debug_session().is_some_and(|s| {
                *s.state() == SessionState::Stopped
                    && s.stop_info().is_some_and(|i| i.reason == "exception")
            })
    });
    let mut text: String = ide
        .debug_sessions()
        .iter()
        .filter_map(|s| ide.debug_session_by_id(s.id))
        .flat_map(|s| s.console().map(|l| format!("{}\n", l.text)))
        .collect();
    if let Some(stop) = ide.debug_session().and_then(|s| s.stop_info()) {
        text.extend(stop.text.clone());
        text.extend(stop.description.clone());
    }
    assert!(text.contains("r=4"), "{text}");
    assert!(text.contains(failure), "{text}");
    assert!(!text.contains("n="), "{text}");
    ide.debug_stop();
}

#[test]
#[ignore = "requires TypeScript's tsc on the PATH"]
fn tsc_evaluates_the_project_model_only_when_trusted() {
    let f = Fixture::new("model");
    f.write(
        "package.json",
        r#"{ "name": "model", "private": true, "workspaces": ["packages/*"] }"#,
    );
    f.write(
        "tsconfig.base.json",
        r#"{ "compilerOptions": { "strict": true, "baseUrl": ".",
  "paths": { "@model/*": ["packages/*/src"] } } }"#,
    );
    f.write(
        "packages/core/package.json",
        r#"{ "name": "@model/core", "version": "1.0.0" }"#,
    );
    f.write(
        "packages/core/tsconfig.json",
        r#"{ "extends": "../../tsconfig.base.json",
  "compilerOptions": { "outDir": "out", "rootDir": "lib", "composite": true } }"#,
    );
    f.write("packages/core/lib/index.ts", "export const one = 1;\n");

    let mut restricted = ide(&f, false);
    let model = restricted.project_model();
    let facts = model.project(PROJECT).unwrap().facts();
    assert_eq!(
        facts.origin,
        ide_core::languages::project_model::FactOrigin::Partial
    );
    assert!(
        facts
            .unresolved
            .iter()
            .any(|u| u.contains("tsconfig extends"))
    );
    assert!(restricted.evaluate_project(PROJECT).is_err());
    assert!(matches!(
        restricted.project_evaluation(PROJECT),
        ide_core::project_model::EvaluationStatus::None
    ));
    drop(restricted);

    // Polling, so the change below is seen whatever the platform watcher
    // delivers in the test environment.
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(
        &mut ide,
        "project discovery",
        Duration::from_secs(60),
        |ide| matches!(ide.projects(), ProjectsState::Ready(_)),
    );
    ide.evaluate_project(PROJECT).unwrap();
    wait(
        &mut ide,
        "the tsc evaluation",
        Duration::from_secs(120),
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
    assert!(
        matches!(
            facts.origin,
            ide_core::languages::project_model::FactOrigin::Evaluated(_)
        ),
        "{:?}",
        facts.origin
    );
    assert!(
        !facts
            .unresolved
            .iter()
            .any(|u| u.contains("tsconfig extends")),
        "{:?}",
        facts.unresolved
    );
    let core = facts
        .variants
        .iter()
        .find(|v| v.name == "@model/core")
        .unwrap();
    assert!(
        core.defines
            .contains(&"path:@model/*=packages/*/src".to_owned()),
        "{:?}",
        core.defines
    );
    let lib = f.root.join("packages/core/lib");
    assert!(facts.source_sets.iter().any(|s| s.path == lib));
    assert!(facts.exclusions.contains(&f.root.join("packages/core/out")));
    assert!(
        !f.root.join("packages/core/out").exists(),
        "something was built"
    );

    // A change to an evaluated configuration makes the result stale: the
    // folders of what the evaluation read are watched.
    let core_dir = f.root.join("packages/core");
    wait(
        &mut ide,
        "the evaluated folders to be watched",
        Duration::from_secs(30),
        |ide| ide.watch_subscriptions().1.contains(&core_dir),
    );
    // Let the first poll take its baseline.
    ide.poll(Instant::now());
    std::thread::sleep(Duration::from_millis(1100));
    f.write(
        "packages/core/tsconfig.json",
        r#"{ "extends": "../../tsconfig.base.json", "compilerOptions": { "outDir": "out2" } }"#,
    );
    wait(
        &mut ide,
        "the stale evaluation",
        Duration::from_secs(30),
        |ide| {
            matches!(
                ide.project_evaluation(PROJECT),
                ide_core::project_model::EvaluationStatus::Stale { .. }
            )
        },
    );
}

/// The chosen Node runs files, npm's scripts and what they start (P4-037).
/// A machine with one version tests a copy of it in another folder.
#[test]
#[ignore = "requires Node.js and npm"]
fn another_node_reaches_files_and_scripts() {
    let f = Fixture::new("two");
    let script = "import { execSync } from 'node:child_process';\nconsole.log(`ran=${process.execPath} ${process.version}`);\nconsole.log('child=' + execSync('node -p process.execPath'));\n";
    f.write("loose/which.mjs", script);
    f.write("pkg/which.mjs", script);
    f.write(
        "pkg/package.json",
        "{ \"name\": \"two\", \"private\": true, \"scripts\": { \"which\": \"node which.mjs\" } }",
    );
    let exe = format!("node{}", std::env::consts::EXE_SUFFIX);
    let first = fs::canonicalize(which_node()).unwrap();
    let other = std::env::var_os("SORITE_OTHER_NODE").map_or_else(
        || {
            let bin = f.config.parent().unwrap().join("other-node/bin");
            fs::create_dir_all(&bin).unwrap();
            fs::copy(&first, bin.join(&exe)).unwrap();
            fs::canonicalize(bin.join(&exe)).unwrap()
        },
        PathBuf::from,
    );
    let mut ide = ide(&f, true);
    for node in [&first, &other, &first] {
        for project in ["loose", "pkg"] {
            let project = format!("sorite.javascript/project#{project}");
            ide.select_toolchain(&project, Some(node)).unwrap();
        }
        for task in ["node:run:which.mjs", "script:.:which"] {
            let (id, state) = run(&mut ide, task);
            let text = output(&ide, id);
            assert!(succeeded(&state), "{task}: {state:?}\n{text}");
            for what in ["ran=", "child="] {
                let used = text.lines().find_map(|l| l.strip_prefix(what)).unwrap();
                let used = used.split(" v").next().unwrap().trim();
                assert_eq!(fs::canonicalize(used).unwrap(), *node, "{task}: {text}");
            }
        }
    }
}
