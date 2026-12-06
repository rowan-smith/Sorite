//! Polyglot acceptance (task 020): the whole application, driven through
//! its own commands, keys, panels and dialogs, against the committed
//! `fixtures/polyglot` workspace and the real language tools.
//!
//! Real: rust-analyzer, csharp-ls, Pyright, Cargo, the .NET SDK, Python,
//! lldb-dap, netcoredbg and debugpy. The only stand-in is the AI provider:
//! a loopback OpenAI-compatible server, so no paid service is contacted.
//!
//! Opt-in, because each test needs the tools installed (CI's real-toolchains
//! job installs them):
//! `cargo test -p axiom-desktop acceptance -- --ignored --test-threads=1`.

use std::path::Path;
use std::process::Command;

use ide_core::commands::ids;
use ide_core::debug::{SessionState, SourceMatch};
use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
use ide_core::prediction::PredictionView;
use ide_core::tasks::RunState;

use super::*;

type H = Harness<'static, AxiomApp>;

/// Language servers index, builds restore packages and adapters start
/// slowly on a cold CI runner.
const SLOW: Duration = Duration::from_secs(300);
const STEP: Duration = Duration::from_secs(60);

fn wait_for(h: &mut H, what: &str, limit: Duration, done: impl Fn(&AxiomApp) -> bool) {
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
            panic!("debugging failed while waiting for {what}: {message}");
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; notices: {:?}; chat: {} / {}; debug: {:?}",
            h.state().notices,
            chat_status(h.state()),
            notes(h.state()),
            h.state().ide.debug_session().map(|s| (
                s.state().clone(),
                h.state().ide.debug_position(),
                s.console().map(|l| l.text.clone()).collect::<Vec<_>>()
            ))
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Copy the committed fixture (without build output or environments).
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if ["target", "bin", "obj", ".venv", "__pycache__"]
            .iter()
            .any(|n| name == *n)
        {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/polyglot")
}

/// The fixture (or one language folder of it) in a temporary folder.
fn polyglot(part: Option<&str>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    let source = fixture_source();
    copy_tree(&part.map_or(source.clone(), |p| source.join(p)), &root);
    Fixture {
        config: base.join("config"),
        root,
        _dir: dir,
    }
}

/// AI routed to the loopback provider, plus `extra` settings.
fn settings(f: &Fixture, url: &str, extra: &str) {
    fs::create_dir_all(&f.config).unwrap();
    fs::write(
        f.config.join("settings.toml"),
        format!(
            "{extra}\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nedit = \"local/m\"\nagent = \"local/m\"\n"
        ),
    )
    .unwrap();
}

fn tool_version(program: &str, args: &[&str]) -> String {
    match Command::new(program).args(args).output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            text.lines().next().unwrap_or_default().trim().to_owned()
        }
        Err(err) => format!("{program}: {err}"),
    }
}

fn editor_label(app: &AxiomApp) -> String {
    let name = active_path(app).unwrap();
    format!("Editor: {}", name.file_name().unwrap().to_string_lossy())
}

/// Open a workspace file as Quick Open and the explorer do.
fn open(h: &mut H, path: &Path) {
    h.state_mut().open_file(path);
    wait_for(h, "the file to open", STEP, |app| {
        active_path(app).as_deref() == Some(path)
    });
    frames(h, 2);
}

/// Ctrl+G, type the line, Enter; the caret lands at the line's start.
fn go_to_line(h: &mut H, line: usize) {
    command(h, ids::GO_TO_LINE);
    frames(h, 2);
    h.event(egui::Event::Text(line.to_string()));
    h.step();
    h.key_press(Key::Enter);
    frames(h, 2);
    assert_eq!(caret(h.state()).0, line - 1, "go to line {line}");
}

/// Focus the editor and move the caret to the start of the 1-based `line`
/// with the keyboard.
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

/// Move the caret onto `needle` (after its first character) in the
/// 1-based `line`, with the keyboard.
fn caret_on(h: &mut H, line: usize, needle: &str) {
    let text = active_text(h.state());
    let row = text.lines().nth(line - 1).unwrap().to_owned();
    let column = row
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} not in {row}"));
    let column = row[..column].chars().count() + 1;
    keyboard_to_line(h, line);
    for _ in 0..column {
        h.key_press(Key::ArrowRight);
    }
    h.step();
    assert_eq!(caret(h.state()), (line - 1, column));
}

/// Type at the end of the 1-based `line` on a new line, with the keyboard.
fn type_after(h: &mut H, line: usize, text: &str) {
    keyboard_to_line(h, line);
    h.key_press(Key::End);
    h.key_press(Key::Enter);
    h.step();
    let label = editor_label(h.state());
    h.get_by_label(&label).type_text(text);
    frames(h, 2);
}

/// Ctrl+Z until the document is back to `original`.
fn undo_to(h: &mut H, original: &str) {
    for _ in 0..40 {
        if active_text(h.state()) == original {
            return;
        }
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.step();
    }
    assert_eq!(active_text(h.state()), original, "undone");
}

fn save(h: &mut H) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    let doc = h.state().active.unwrap();
    wait_for(h, "the save", STEP, |app| {
        !app.ide.document(doc).unwrap().is_dirty()
    });
}

fn service_running(app: &AxiomApp) -> bool {
    use ide_core::languages::lsp::ServiceState;
    let status = app.ide.language_status(app.active.unwrap()).semantic;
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

/// One language's files and the lines the workflows use (1-based).
struct Lang {
    name: &'static str,
    /// Program entry file, relative to the workspace.
    main: &'static str,
    /// The library with `with_vat`, `classify`, `divide` and `label`.
    library: &'static str,
    /// Line of `r = classify(9, 2)` in `main`.
    main_call: usize,
    /// Text that calls `classify` in `main` (the caret goes there).
    classify_call: &'static str,
    /// Lines of `classify` in the library: first statement, condition,
    /// early return, the line not run, last line; and the line that
    /// divides in `divide`.
    classify: usize,
    condition: usize,
    ret: usize,
    not_run: usize,
    classify_end: usize,
    divide: usize,
    /// The library's `with_vat` body line, replaced by the AI edit.
    vat_line: usize,
    vat_old: &'static str,
    vat_new: &'static str,
    /// A line with a type error, typed after line `error_after` of `main`.
    error_after: usize,
    error_text: &'static str,
    /// Typed after the error line's place to complete `with_vat`.
    complete_prefix: &'static str,
    complete_label: &'static str,
    /// Hover over the `classify` call shows this.
    hover: &'static str,
    /// Build task first (Rust and .NET), so the executable can be debugged.
    builds: bool,
    /// The executable's target name.
    artifact: &'static str,
    /// Text of the failure the last `divide` raises.
    failure: &'static str,
    /// Tests file, and the text that makes one test fail when changed.
    tests: &'static str,
    test_expectation: (&'static str, &'static str),
    /// Name of the failing test as the runner reports it.
    failing_test: &'static str,
}

const RUST: Lang = Lang {
    name: "rust",
    main: "rust/app/src/main.rs",
    library: "rust/calc/src/lib.rs",
    main_call: 2,
    classify_call: "classify(9",
    classify: 8,
    condition: 9,
    ret: 10,
    not_run: 12,
    classify_end: 13,
    divide: 18,
    vat_line: 3,
    vat_old: "    net * 12 / 10\n",
    vat_new: "    net + net / 5\n",
    error_after: 1,
    error_text: "let bad: i32 = true;",
    complete_prefix: "calc::with_",
    complete_label: "with_vat",
    hover: "Classifies two scores",
    builds: true,
    artifact: "app",
    failure: "attempt to divide by zero",
    tests: "rust/calc/tests/math.rs",
    test_expectation: ("classify(9, 2), 5", "classify(9, 2), 6"),
    failing_test: "classifies",
};

const CSHARP: Lang = Lang {
    name: "csharp",
    main: "dotnet/src/Shop.App/Program.cs",
    library: "dotnet/src/Shop.Core/Pricing.cs",
    main_call: 3,
    classify_call: "Classify(9",
    classify: 10,
    condition: 11,
    ret: 12,
    not_run: 13,
    classify_end: 14,
    divide: 19,
    vat_line: 6,
    vat_old: "    public static decimal WithVat(decimal net) => net * 1.2m;\n",
    vat_new: "    public static decimal WithVat(decimal net) => net + net / 5;\n",
    error_after: 7,
    error_text: "int bad = true;",
    complete_prefix: "Pricing.WithV",
    complete_label: "WithVat",
    hover: "Classify",
    builds: true,
    artifact: "Shop.App",
    failure: "DivideByZeroException",
    tests: "dotnet/tests/Shop.Tests/PricingTests.cs",
    test_expectation: ("Equal(5", "Equal(6"),
    failing_test: "Classifies",
};

const PYTHON: Lang = Lang {
    name: "python",
    main: "python/src/shop/__main__.py",
    library: "python/src/shop/pricing.py",
    main_call: 3,
    classify_call: "classify(9",
    classify: 7,
    condition: 8,
    ret: 9,
    not_run: 10,
    classify_end: 11,
    divide: 15,
    vat_line: 3,
    vat_old: "    return net * 1.2\n",
    vat_new: "    return net + net / 5\n",
    error_after: 7,
    error_text: "bad: int = 1.5",
    complete_prefix: "pricing.with_",
    complete_label: "with_vat",
    hover: "def classify(",
    builds: false,
    artifact: "",
    failure: "ZeroDivisionError",
    tests: "python/tests/test_pricing.py",
    test_expectation: ("classify(9, 2), 5", "classify(9, 2), 6"),
    failing_test: "test_classifies",
};

/// An edit plan replacing one line, echoing the revision the request shared.
fn line_plan(body: &str, path: &str, line: usize, old: &str, new: &str) -> Vec<String> {
    let revision = body
        .split("revision=\\\"")
        .nth(1)
        .and_then(|r| r.split('\\').next())
        .unwrap_or("0")
        .to_owned();
    vec![
        serde_json::json!({
            "explanation": "Compute VAT without a multiplication",
            "evidence": ["same result for whole cents"],
            "conflicts": [],
            "changes": [{"path": path, "revision": revision, "edits": [
                {"start_line": line, "end_line": line, "old_text": old, "new_text": new}
            ]}],
            "new_files": []
        })
        .to_string(),
    ]
}

fn answer(text: &str) -> Reply {
    Reply::Stream(vec![text.to_owned()], Duration::ZERO)
}

fn send_preview(h: &mut H) {
    wait_for(h, "the preview", STEP, |app| {
        matches!(app.dialog, Some(Dialog::AiPreview { .. }))
    });
    frames(h, 4);
    h.get_by_label("Send").click();
    h.step();
}

fn run_and_wait(h: &mut H, id: &str) -> ide_core::tasks::RunId {
    let before = h.state().ide.task_runs().len();
    command(h, id);
    wait_for(h, "the run to start", STEP, |app| {
        app.ide.task_runs().len() > before
    });
    let run = h.state().ide.task_runs().last().unwrap().id;
    wait_for(h, "the run to finish", Duration::from_secs(900), |app| {
        !app.ide.task_run(run).unwrap().state.is_active()
    });
    frames(h, 2);
    run
}

fn run_text(app: &AxiomApp, run: ide_core::tasks::RunId) -> String {
    use ide_core::languages::provider::OutputStream;
    format!(
        "{:?}\n{}\n{}",
        app.ide.task_run(run).unwrap().state,
        app.ide.task_output(run, OutputStream::Stdout).unwrap(),
        app.ide.task_output(run, OutputStream::Stderr).unwrap()
    )
}

fn succeeded(app: &AxiomApp, run: ide_core::tasks::RunId) -> bool {
    matches!(
        app.ide.task_run(run).unwrap().state,
        RunState::Exited { success: true, .. }
    )
}

fn paused_at(app: &AxiomApp, path: &Path, line: u32) -> bool {
    app.ide.debug_position() == Some((path, line))
        && app
            .ide
            .debug_session()
            .is_some_and(|s| *s.state() == SessionState::Stopped && !s.scopes().is_empty())
}

/// Open Locals in the debug panel, as a user would (adapters whose
/// listing may run program code need this before prediction).
fn open_locals(h: &mut H) {
    let session = h.state().ide.debug_session().unwrap();
    let reference = session.scopes()[0].reference;
    if session.children(reference).is_none() {
        let name = session.scopes()[0].name.clone();
        frames(h, 2);
        h.get_by_label(&name).click();
    }
    wait_for(h, "locals", STEP, |app| {
        matches!(
            app.ide.debug_session().unwrap().children(reference),
            Some(ide_core::debug::Children::Loaded { .. })
        )
    });
    frames(h, 2);
}

fn predicted(h: &mut H, line: u32) -> std::sync::Arc<PredictResult> {
    wait_for(h, "a prediction", STEP, |app| {
        matches!(app.ide.prediction(), PredictionView::Ready { result, .. }
            if result.path.first() == Some(&line)
                || (result.path.is_empty() && matches!(result.end, PredictEnd::Unknown { line: l, .. } if l == line)))
            || matches!(app.ide.prediction(), PredictionView::Unavailable(why) if !why.contains("Open Locals"))
    });
    match h.state().ide.prediction() {
        PredictionView::Ready { result, .. } => std::sync::Arc::clone(result),
        other => panic!("no prediction at line {line}: {other:?}"),
    }
}

/// Every workflow of one language through the desktop application.
fn language_acceptance(lang: &'static Lang) {
    eprintln!(
        "tools: {} | {} | {} | {} | {} | {}",
        tool_version("rust-analyzer", &["--version"]),
        tool_version("cargo", &["--version"]),
        tool_version("dotnet", &["--version"]),
        tool_version("csharp-ls", &["--version"]),
        tool_version("pyright", &["--version"]),
        tool_version("python3", &["--version"]),
    );
    let f = polyglot(None);
    let ai = fake_ai(vec![
        // Explain the symbol.
        answer("classify doubles a, subtracts b and returns a third when large."),
        // The edit plan.
        Reply::Echo(Box::new(move |body| {
            line_plan(
                body,
                lang.library,
                lang.vat_line,
                lang.vat_old,
                lang.vat_new,
            )
        })),
        // Explain the paused debugger state.
        answer("a is 9 and b is 2, so c will be 16 and the early return gives 5."),
    ]);
    settings(&f, &ai.url, "");
    let mut h = launch(&f);
    wait_for(&mut h, "the folder", STEP, |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let main = f.root.join(lang.main);
    let library = f.root.join(lang.library);

    if lang.name == "python" {
        // The environment is made here, explicitly, never by Axiom; it sees
        // the system's pytest and debugpy.
        let venv = f.root.join("python/.venv");
        let status = Command::new("python3")
            .args(["-m", "venv", "--system-site-packages"])
            .arg(&venv)
            .status()
            .unwrap();
        assert!(status.success());
    }

    // ---- Open the project: discovery, tasks, lazy language server -------
    h.state_mut().ide.request_projects().unwrap();
    wait_for(&mut h, "discovery", SLOW, |app| {
        matches!(app.ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    assert_eq!(
        h.state().ide.services_spawned(),
        0,
        "nothing starts eagerly"
    );
    if lang.name == "python" {
        // Tasks panel: pick the Python project's test task, then its
        // interpreter.
        h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::U);
        wait_for(&mut h, "the Python tasks", STEP, |app| {
            app.ide.task_configs().iter().any(|c| {
                c.project
                    .as_deref()
                    .is_some_and(|p| p.starts_with("axiom.python"))
            })
        });
        frames(&mut h, 2);
        let config = h
            .state()
            .ide
            .task_configs()
            .iter()
            .find(|c| {
                c.project
                    .as_deref()
                    .is_some_and(|p| p.starts_with("axiom.python"))
                    && c.action == ide_core::languages::provider::TaskAction::Test
            })
            .unwrap()
            .clone();
        h.get_by_label("Task:").click();
        frames(&mut h, 2);
        // The list scrolls; an assistive-technology click needs no scrolling.
        h.get_by_label(&format!("{} ({})", config.label, config.action.label()))
            .click_accesskit();
        frames(&mut h, 3);
        assert_eq!(h.state().tasks.selected.as_ref(), Some(&config.id));
        h.get_by_label("Use:").click();
        frames(&mut h, 2);
        h.get_by_label_contains(".venv (Python").click();
        frames(&mut h, 3);
        let project = match h.state().ide.projects() {
            ide_core::ProjectsState::Ready(report) => report
                .projects
                .iter()
                .find(|p| p.language.as_str() == "python")
                .unwrap()
                .id
                .clone(),
            _ => unreachable!(),
        };
        assert!(h.state().ide.selected_toolchain(&project).is_some());
        h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::U);
        frames(&mut h, 2);
    }
    open(&mut h, &main);
    wait_for(&mut h, "the language server", SLOW, service_running);
    let original = active_text(h.state());

    // ---- Hover and definition over the call to `classify` ---------------
    caret_on(&mut h, lang.main_call, lang.classify_call);
    let deadline = Instant::now() + SLOW;
    loop {
        command(&mut h, ids::SHOW_HOVER);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && h.state().ide.hover().is_none() {
            h.step();
            std::thread::sleep(Duration::from_millis(20));
        }
        if h.state()
            .ide
            .hover()
            .is_some_and(|hover| hover.text.contains(lang.hover))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "hover: {:?}",
            h.state().ide.hover()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    let deadline = Instant::now() + SLOW;
    loop {
        command(&mut h, ids::GOTO_DEFINITION);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && active_path(h.state()).as_deref() != Some(&library) {
            h.step();
            if let Some(Dialog::Definitions(_)) = h.state().dialog {
                h.key_press(Key::Enter);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if active_path(h.state()).as_deref() == Some(&library) {
            break;
        }
        assert!(Instant::now() < deadline, "definition");
        std::thread::sleep(Duration::from_millis(500));
    }
    frames(&mut h, 2);
    let (line, _) = caret(h.state());
    let def_line = active_text(h.state())
        .lines()
        .position(|l| l.contains("classify(") || l.contains("Classify("))
        .unwrap();
    assert_eq!(line, def_line, "definition of classify");
    open(&mut h, &main);

    // ---- Diagnostics: a type error, listed and navigable ----------------
    type_after(&mut h, lang.error_after, lang.error_text);
    let error_line = lang.error_after; // zero-based index of the new line
    let doc = h.state().active.unwrap();
    // Saved, as rust-analyzer reports compiler errors from `cargo check`
    // on save.
    save(&mut h);
    wait_for(&mut h, "the type error", SLOW, |app| {
        app.ide.problems().iter().any(|f| {
            f.path == main
                && f.problems.iter().any(|p| {
                    p.position.line as usize == error_line
                        && p.severity == ide_core::documents::Severity::Error
                })
        })
    });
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
    // Move away, then jump back from the Problems panel.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    h.get_by_label(&format!(
        "error {}:{}  {}",
        problem.position.line + 1,
        problem.position.character + 1,
        problem.message.lines().next().unwrap()
    ))
    .click();
    frames(&mut h, 2);
    assert_eq!(caret(h.state()).0, error_line);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 1);

    // ---- Build failure from the real compiler, navigable ----------------
    if lang.builds {
        let run = run_and_wait(&mut h, ids::BUILD_TASK);
        assert!(!succeeded(h.state(), run), "{}", run_text(h.state(), run));
        let view = h.state().ide.task_run(run).unwrap();
        let index = view
            .problems
            .iter()
            .position(|p| {
                p.location.as_deref() == Some(main.as_path())
                    && p.diagnostic.line as usize == error_line + 1
            })
            .unwrap_or_else(|| {
                panic!(
                    "{:?} {:?} {:?} {:?}",
                    view.problems,
                    view.task,
                    view.provenance,
                    h.state().ide.projects()
                )
            });
        let p = &view.problems[index];
        let row = format!(
            "error {}:{}{}  {}",
            p.diagnostic.path.display(),
            p.diagnostic.line,
            p.diagnostic
                .column
                .map(|c| format!(":{c}"))
                .unwrap_or_default(),
            p.diagnostic.message
        );
        h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
        h.get_by_label_contains("Problems (").click();
        frames(&mut h, 2);
        h.get_by_label(&row).click();
        frames(&mut h, 3);
        assert_eq!(active_path(h.state()).as_deref(), Some(main.as_path()));
        assert_eq!(caret(h.state()).0, error_line);
    }
    // Back to the committed text.
    undo_to(&mut h, &original);
    save(&mut h);

    // ---- Completion: insert, then undo as one step ----------------------
    type_after(&mut h, lang.error_after, lang.complete_prefix);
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
                .position(|e| e.label.starts_with(lang.complete_label))
        });
        if let Some(index) = found {
            break index;
        }
        h.key_press(Key::Escape);
        h.step();
        assert!(Instant::now() < deadline, "completion");
        std::thread::sleep(Duration::from_millis(500));
    };
    for _ in 0..index {
        h.key_press(Key::ArrowDown);
    }
    h.step();
    h.key_press(Key::Enter);
    wait_for(&mut h, "the completion", STEP, |app| {
        active_text(app).contains(&format!(
            "{}{}",
            &lang.complete_prefix[..lang.complete_prefix.rfind(['.', ':']).unwrap() + 1],
            lang.complete_label
        ))
    });
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), typed, "one undo step");
    undo_to(&mut h, &original);
    assert!(!h.state().ide.document(doc).unwrap().is_dirty());

    // ---- AI: explain the symbol (exact preview, then the answer) --------
    caret_on(&mut h, lang.main_call, lang.classify_call);
    command(&mut h, ids::AI_EXPLAIN_SYMBOL);
    send_preview(&mut h);
    wait_for(&mut h, "the explanation", STEP, |app| {
        chat_status(app) == "Done"
    });
    assert!(last_answer(h.state()).contains("returns a third"));
    let sent = ai.requests.lock().unwrap()[0].clone();
    assert!(
        sent.contains("classify") || sent.contains("Classify"),
        "{sent}"
    );

    // ---- AI edit: proposal, review, accept, undo as one change ----------
    open(&mut h, &library);
    let library_text = active_text(h.state());
    // Go to Line (Ctrl+G) moves the caret; the selection is made with keys.
    go_to_line(&mut h, lang.vat_line);
    keyboard_to_line(&mut h, lang.vat_line);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.step();
    edit_selection(&mut h, "compute VAT without multiplying");
    wait_for(&mut h, "the review", STEP, |app| {
        matches!(app.dialog, Some(Dialog::Review(_)))
    });
    frames(&mut h, 2);
    h.get_by_label("Apply selected").click();
    frames(&mut h, 3);
    let edited = active_text(h.state());
    assert!(edited.contains(lang.vat_new.trim()), "{edited}");
    assert_eq!(
        fs::read_to_string(&library).unwrap(),
        library_text,
        "applied to the buffer only"
    );
    command(&mut h, ids::UNDO_TRANSACTION);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), library_text);

    // ---- Tests: a real failure reported and navigable, then passing ------
    let tests = f.root.join(lang.tests);
    open(&mut h, &tests);
    let tests_text = active_text(h.state());
    let (old, new) = lang.test_expectation;
    let at = tests_text.lines().position(|l| l.contains(old)).unwrap();
    caret_on(&mut h, at + 1, old);
    let label = editor_label(h.state());
    // The expectations differ in their last character: select it and type
    // the new one over it.
    // (`caret_on` leaves the caret after the needle's first character.)
    for _ in 2..old.chars().count() {
        h.key_press(Key::ArrowRight);
    }
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.get_by_label(&label).type_text(&new[new.len() - 1..]);
    frames(&mut h, 2);
    assert!(active_text(h.state()).contains(new));
    save(&mut h);
    let run = run_and_wait(&mut h, ids::TEST_TASK);
    assert!(!succeeded(h.state(), run), "{}", run_text(h.state(), run));
    let view = h.state().ide.task_run(run).unwrap();
    let failed: Vec<_> = view
        .tests
        .iter()
        .filter(|t| t.result.outcome == ide_core::languages::provider::TestOutcome::Failed)
        .collect();
    assert_eq!(
        failed.len(),
        1,
        "{:?}\n{}",
        view.tests,
        run_text(h.state(), run)
    );
    assert!(
        failed[0].result.name.contains(lang.failing_test),
        "{:?}",
        failed[0]
    );
    let passed = view.tests.len() - 1;
    let failing_name = failed[0].result.name.clone();
    let has_location = failed[0].location.is_some();
    h.get_by_label_contains(&format!("Tests ({passed} passed, 1 failed)"))
        .click();
    frames(&mut h, 2);
    if has_location {
        open(&mut h, &main);
        h.get_by_label_contains(&format!("FAIL {failing_name}"))
            .click();
        wait_for(&mut h, "the failing test", STEP, |app| {
            active_path(app).as_deref() == Some(tests.as_path())
        });
    } else {
        eprintln!(
            "{}: the runner reported no location for the failure",
            lang.name
        );
        h.get_by_label_contains(&format!("FAIL {failing_name}"));
    }
    open(&mut h, &tests);
    undo_to(&mut h, &tests_text);
    save(&mut h);
    let run = run_and_wait(&mut h, ids::TEST_TASK);
    assert!(succeeded(h.state(), run), "{}", run_text(h.state(), run));

    // ---- Run the program: real output, ending in the division by zero ----
    open(&mut h, &main);
    let build = if lang.builds {
        let run = run_and_wait(&mut h, ids::BUILD_TASK);
        assert!(succeeded(h.state(), run), "{}", run_text(h.state(), run));
        Some(run)
    } else {
        None
    };

    // ---- Debug: breakpoints with F9, start with F5 ----------------------
    for (path, line) in [
        (&main, lang.main_call),
        (&library, lang.classify),
        (&library, lang.divide),
    ] {
        open(&mut h, path);
        keyboard_to_line(&mut h, line);
        h.key_press(Key::F9);
        frames(&mut h, 1);
        assert!(
            h.state()
                .ide
                .breakpoints()
                .get(path.as_path())
                .is_some_and(|l| l.contains(&(line as u32))),
            "breakpoint at {line}"
        );
    }
    open(&mut h, &main);
    let targets = h.state().debug_targets();
    let target = match build {
        Some(run) => targets
            .iter()
            .find(|t| matches!(t, crate::debug_ui::DebugTarget::Artifact { run: r, target } if *r == run && target == lang.artifact))
            .unwrap_or_else(|| panic!("{targets:?}")),
        None => targets
            .iter()
            .find(|t| matches!(t, crate::debug_ui::DebugTarget::Program { path, .. } if *path == main))
            .unwrap_or_else(|| panic!("{targets:?}")),
    }
    .clone();
    h.state_mut().debug.target = Some(target);
    h.key_press(Key::F5);
    let main_line = lang.main_call as u32;
    wait_for(&mut h, "the first breakpoint", SLOW, |app| {
        paused_at(app, &main, main_line)
    });
    frames(&mut h, 2);
    assert!(
        h.state()
            .ide
            .breakpoint_status(&main, main_line)
            .unwrap()
            .verified
    );
    wait_for(&mut h, "source evidence", STEP, |app| {
        app.ide.debug_source_match(&main) != SourceMatch::Unknown
    });
    assert_eq!(
        h.state().ide.debug_source_match(&main),
        SourceMatch::Verified
    );

    // 1. At the call: the prediction stops there and says why.
    if matches!(h.state().ide.prediction(), PredictionView::Unavailable(why) if why.contains("Open Locals"))
        || lang.name != "rust"
    {
        open_locals(&mut h);
    }
    let result = predicted(&mut h, main_line);
    assert!(
        matches!(&result.end, PredictEnd::Unknown { line, reason } if *line == main_line && reason.contains("calls")),
        "{result:?}"
    );

    // 2. In classify: assignment, branch and return, predicted.
    h.key_press(Key::F5);
    frames(&mut h, 1);
    assert!(
        !matches!(h.state().ide.prediction(), PredictionView::Ready { .. }),
        "hidden on resume"
    );
    let classify = lang.classify as u32;
    wait_for(&mut h, "classify", STEP, |app| {
        paused_at(app, &library, classify)
    });
    if lang.name != "rust" {
        open_locals(&mut h);
    }
    let result = predicted(&mut h, classify);
    let assigned: Vec<_> = result
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            PredictKind::Assigned { name, value } => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(assigned, [("c", "16")], "{result:?}");
    assert!(
        result
            .items
            .iter()
            .any(|i| i.line == lang.condition as u32 && i.kind == PredictKind::Condition(true))
    );
    assert_eq!(
        result.path,
        [classify, lang.condition as u32, lang.ret as u32],
        "{result:?}"
    );
    assert!(
        matches!(&result.end, PredictEnd::Returns { line, value: Some(v) } if *line == lang.ret as u32 && v == "5"),
        "{result:?}"
    );
    // Shown in the debug panel.
    h.get_by_label_contains(&format!("predicted return 5 at line {}", lang.ret));
    // The observed value, in the variables tree.
    open_locals(&mut h);
    if h.query_by_label_contains("a = 9").is_none() {
        // Loaded for the prediction, but not yet opened in the panel.
        let name = h.state().ide.debug_session().unwrap().scopes()[0]
            .name
            .clone();
        h.get_by_label(&name).click();
        frames(&mut h, 3);
    }
    h.get_by_label_contains("a = 9");

    // Ask AI about the paused state: its own permission first.
    let suspend = h.state().ide.debug_session().unwrap().suspend_generation();
    command(&mut h, ids::AI_EXPLAIN_PREDICTION);
    frames(&mut h, 2);
    assert!(matches!(
        h.state().dialog,
        Some(Dialog::AllowDebugger { .. })
    ));
    h.get_by_label("Allow").click();
    send_preview(&mut h);
    wait_for(&mut h, "the debugger explanation", STEP, |app| {
        chat_status(app) == "Done"
    });
    let sent = ai.requests.lock().unwrap().last().unwrap().clone();
    assert!(
        sent.contains("Observed (reported by the debug adapter"),
        "{sent}"
    );
    assert!(sent.contains("Predicted (computed by Axiom"), "{sent}");
    // The observed local, as `name[: type] = value`.
    assert!(
        sent.split("\\n")
            .any(|l| l.trim_start().starts_with("a") && l.trim_end().ends_with("= 9")),
        "{sent}"
    );
    // Predicting and asking moved nothing.
    let session = h.state().ide.debug_session().unwrap();
    assert_eq!(session.suspend_generation(), suspend);
    assert!(paused_at(h.state(), &library, classify));

    // Now step for real with F10: the lines run are the predicted ones.
    let mut visited = vec![classify];
    for _ in 0..8 {
        let before = h.state().ide.debug_session().unwrap().suspend_generation();
        h.key_press(Key::F10);
        wait_for(&mut h, "a step", STEP, |app| {
            app.ide.debug_session().is_some_and(|s| {
                *s.state() == SessionState::Stopped && s.suspend_generation() > before
            }) && app.ide.debug_position().is_some()
        });
        let (path, line) = h.state().ide.debug_position().unwrap();
        if path != library || !(classify..=lang.classify_end as u32).contains(&line) {
            break;
        }
        visited.push(line);
    }
    let mut expected = result.path.iter().peekable();
    for line in &visited {
        if expected.peek() == Some(&line) {
            expected.next();
        }
    }
    assert!(
        expected.next().is_none(),
        "predicted {:?}, ran {visited:?}",
        result.path
    );
    assert!(!visited.contains(&(lang.not_run as u32)), "ran {visited:?}");

    // 3. A certain failure, predicted, then observed.
    h.key_press(Key::F5);
    let divide = lang.divide as u32;
    wait_for(&mut h, "divide", STEP, |app| {
        paused_at(app, &library, divide)
    });
    if lang.name != "rust" {
        open_locals(&mut h);
    }
    let result = predicted(&mut h, divide);
    assert!(
        matches!(&result.end, PredictEnd::Fails { line, message } if *line == divide && message.contains(lang.failure)),
        "{result:?}"
    );
    for (file, set) in h.state().ide.breakpoints().clone() {
        for line in set {
            h.state_mut().ide.toggle_breakpoint(&file, line).unwrap();
        }
    }
    h.key_press(Key::F5);
    wait_for(&mut h, "the failure", STEP, |app| {
        app.ide.debug_session().is_some_and(|s| {
            !s.state().is_live()
                || (*s.state() == SessionState::Stopped
                    && s.stop_info().is_some_and(|i| i.reason == "exception"))
        })
    });
    let session = h.state().ide.debug_session().unwrap();
    let mut seen: Vec<String> = session.console().map(|l| l.text.clone()).collect();
    if let Some(e) = session.exception() {
        seen.push(format!(
            "{} {}",
            e.id,
            e.description.clone().unwrap_or_default()
        ));
    }
    if let Some(stop) = session.stop_info() {
        seen.extend(stop.text.clone());
        seen.extend(stop.description.clone());
    }
    let text = seen.join("\n");
    assert!(text.contains("r=5"), "{text}");
    assert!(text.contains("n=5"), "label ran: {text}");
    assert!(text.contains(lang.failure), "{text}");
    assert!(!text.contains("s="), "{text}");
    let pids: Vec<u32> = std::iter::once(session.adapter_pid())
        .chain(session.debuggee_pid())
        .collect();
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    wait_for(&mut h, "the end", STEP, |app| {
        app.ide
            .debug_session()
            .is_some_and(|s| !s.state().is_live())
    });
    assert_eq!(*h.state().ide.prediction(), PredictionView::Hidden);
    if cfg!(target_os = "linux") {
        let deadline = Instant::now() + Duration::from_secs(10);
        let gone = |pid: &u32| {
            fs::read_to_string(format!("/proc/{pid}/status")).map_or(true, |s| s.contains("zombie"))
        };
        while !pids.iter().all(gone) && Instant::now() < deadline {
            h.step();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(pids.iter().all(gone), "left running: {pids:?}");
    }

    // ---- AI off: no request, and the normal workflows still work --------
    command(&mut h, ids::AI_STOP_DEBUGGER);
    h.state_mut().set_ai_enabled(false);
    let requests = ai.requests.lock().unwrap().len();
    open(&mut h, &main);
    caret_on(&mut h, lang.main_call, lang.classify_call);
    command(&mut h, ids::AI_EXPLAIN_SYMBOL);
    frames(&mut h, 3);
    assert!(
        !matches!(h.state().dialog, Some(Dialog::AiPreview { .. })),
        "no AI request while AI is off"
    );
    h.state_mut().dialog = None;
    let deadline = Instant::now() + STEP;
    loop {
        command(&mut h, ids::SHOW_HOVER);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && h.state().ide.hover().is_none() {
            h.step();
            std::thread::sleep(Duration::from_millis(20));
        }
        if h.state()
            .ide
            .hover()
            .is_some_and(|hover| hover.text.contains(lang.hover))
        {
            break;
        }
        assert!(Instant::now() < deadline, "hover with AI off");
    }
    type_after(&mut h, lang.error_after, lang.complete_prefix);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    wait_for(&mut h, "completion with AI off", STEP, |app| {
        app.ide.completion().is_some_and(|c| {
            !c.loading
                && c.entries
                    .iter()
                    .any(|e| e.label.starts_with(lang.complete_label))
        })
    });
    h.key_press(Key::Escape);
    undo_to(&mut h, &original);
    if lang.builds {
        let run = run_and_wait(&mut h, ids::BUILD_TASK);
        assert!(succeeded(h.state(), run), "{}", run_text(h.state(), run));
    }
    assert_eq!(
        ai.requests.lock().unwrap().len(),
        requests,
        "nothing reached the provider while AI was off"
    );
}

#[test]
#[ignore = "requires cargo, rust-analyzer and lldb-dap"]
fn rust_through_the_desktop_app() {
    language_acceptance(&RUST);
}

#[test]
#[ignore = "requires the .NET SDK, csharp-ls, netcoredbg and nuget.org"]
fn csharp_through_the_desktop_app() {
    language_acceptance(&CSHARP);
}

#[test]
#[ignore = "requires python3 with pytest and debugpy, and pyright"]
fn python_through_the_desktop_app() {
    language_acceptance(&PYTHON);
}
