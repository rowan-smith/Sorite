//! Screenshots for the product documentation (owner decision 2026-12-17):
//! the real native workbench, rendered offscreen through wgpu (software
//! rendering is enough) from the example workspaces in
//! `fixtures/docs-workspaces`. Nothing is mocked: each scene drives the
//! application as a user would and waits for real results from real tools
//! (rust-analyzer, cargo, lldb-dap, git and the other ecosystems' tools).
//!
//! Run on demand, not in CI (pictures depend on fonts and tool versions):
//!
//! ```text
//! cargo test -p sorite-desktop --bin sorite docs_screenshots -- --ignored --test-threads=1
//! ```
//!
//! The PNGs go to `docs/static/img/docs/<page>/<shot>-<theme>.png`, where
//! `<page>` is the page's path under `docs/docs/` (so a page and its
//! pictures share a path).
//! `DOC_SHOTS=<part>,<part>` runs only the scenes whose name contains one
//! of the parts. Optimise the files losslessly afterwards (`oxipng`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use ide_core::commands::ids;
use ide_core::notifications::StepState;

use super::kit::{Workspace, active_file, frames, wait_until};
use super::*;

/// Window size in points; pictures are 1.5x that in pixels.
const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);
const SCALE: f32 = 2.0;
/// Taller, for scenes whose subject is a bottom panel.
const TALL: egui::Vec2 = egui::vec2(1280.0, 960.0);

fn out_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/static/img/docs")
}

fn wanted(scene: &str) -> bool {
    std::env::var("DOC_SHOTS").map_or(true, |v| v.split(',').any(|s| scene.contains(s.trim())))
}

/// The application on `open` (a folder or a file of `ws`), rendering
/// through wgpu so that `render` gives pixels.
fn launch(ws: &Workspace, open: PathBuf, size: egui::Vec2) -> Harness<'static, SoriteApp> {
    let args = Args {
        path: Some(open),
        config: Some(ws.config.clone()),
        key_labels: Some(ide_workbench::keys::Platform::Other),
        ..Args::default()
    };
    Harness::builder()
        .with_size(size)
        .with_pixels_per_point(SCALE)
        .wgpu()
        .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()))
}

/// The application on the workspace's root folder, trusted (the pictures
/// show the workbench as a user who trusts their own project sees it).
fn launch_trusted(ws: &Workspace) -> Harness<'static, SoriteApp> {
    launch_trusted_sized(ws, SIZE)
}

fn launch_trusted_sized(ws: &Workspace, size: egui::Vec2) -> Harness<'static, SoriteApp> {
    let mut h = launch(ws, ws.root.clone(), size);
    frames(&mut h, 2);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    frames(&mut h, 2);
    h
}

fn shoot(h: &mut Harness<'static, SoriteApp>, scene: &str, theme: &str) {
    // No pointer in the picture (a click leaves one where it happened).
    h.event(egui::Event::PointerGone);
    frames(h, 4);
    let image = h.render().expect("wgpu rendering");
    let path = out_dir().join(format!("{scene}-{theme}.png"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image.save(&path).unwrap();
    eprintln!("wrote {}", path.display());
}

fn themed(theme: &str) -> Workspace {
    Workspace::new().settings(&format!("theme = \"builtin.{theme}\"\n"))
}

fn open_file(h: &mut Harness<'static, SoriteApp>, path: &Path) {
    h.state_mut().open_file(path);
    wait_until(h, "the file to open", |app| {
        active_file(app).as_deref() == Some(path)
    });
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    h.get_by_label(&format!("Editor: {name}")).click();
    frames(h, 2);
}

// ---- Example workspaces -------------------------------------------------

/// A copy of `fixtures/docs-workspaces/<name>` with the theme set.
fn example(theme: &str, name: &str) -> Workspace {
    let ws = themed(theme);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces")
        .join(name);
    copy_dir(&source, &ws.root);
    ws
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Run frames until the active file's language server is running.
fn wait_for_server(h: &mut Harness<'static, SoriteApp>) {
    use ide_core::languages::lsp::ServiceState;
    wait_long(h, "the language server", |app| {
        matches!(
            app.ide.language_status(app.active().unwrap()).semantic,
            ide_core::SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
}

/// Like `wait_until`, for real tools on a cold machine (5 minutes).
fn wait_long(h: &mut Harness<'static, SoriteApp>, what: &str, done: impl Fn(&SoriteApp) -> bool) {
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    while !done(h.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frames(h, 2);
}

/// Put the caret on the first `needle` of 1-based `line`, with keys.
fn caret_on(h: &mut Harness<'static, SoriteApp>, line: usize, needle: &str) {
    let text = super::kit::active_text(h.state());
    let row = text.lines().nth(line - 1).unwrap().to_owned();
    let column = row[..row.find(needle).unwrap()].chars().count() + 1;
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    for _ in 1..line {
        h.key_press(Key::ArrowDown);
    }
    for _ in 0..column {
        h.key_press(Key::ArrowRight);
    }
    frames(h, 1);
}

/// Run `id` (a Build or Test command) and wait for the run to end.
fn run_to_end(h: &mut Harness<'static, SoriteApp>, id: &str) {
    let before = h.state().ide.task_runs().len();
    command(h, id);
    wait_long(h, "the run to end", |app| {
        app.ide.task_runs().len() > before
            && app
                .ide
                .task_runs()
                .last()
                .is_some_and(|r| !r.state.is_active())
    });
}

// ---- Scenes ---------------------------------------------------------------

/// SQL: the analyser's error in the editor and in Problems.
fn sql_problems(theme: &str) {
    let ws = example(theme, "sql");
    let path = ws.path("queries/recent_orders.sql");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &path);
    wait_until(&mut h, "the SQL diagnostic", |app| {
        app.ide.problems().iter().any(|f| f.path == path)
    });
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    shoot(&mut h, "languages/sql/problems", theme);
}

/// SQL: a query in the colours the lexer gives it.
fn sql_highlighting(theme: &str) {
    let ws = example(theme, "sql");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("queries/monthly_sales.sql"));
    settle(&mut h);
    shoot(&mut h, "languages/sql/highlighting", theme);
}

/// SQL and a regular expression in annotated Python strings.
fn sql_in_strings(theme: &str) {
    let ws = example(theme, "sql");
    let path = ws.path("app/reports.py");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &path);
    wait_until(&mut h, "the colours of the SQL", |app| {
        let doc = app.active().expect("the file is open");
        let text = &app.ide.document(doc).expect("open").text;
        app.ide
            .syntax_spans(doc, 0..text.len_lines())
            .into_iter()
            .any(|(range, _)| text.slice_to_string(range) == "SELECT")
    });
    settle(&mut h);
    shoot(&mut h, "languages/sql/in-strings", theme);
}

/// Configuration keys offered where C# names one, with the files that set
/// them.
fn config_keys(theme: &str) {
    let ws = themed(theme)
        .file(
            "Shop.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n",
        )
        .file(
            "Program.cs",
            "var builder = WebApplication.CreateBuilder(args);\n\nvar host = builder.Configuration[\"Smtp:\"];\n\nbuilder.Build().Run();\n",
        )
        .file(
            "appsettings.json",
            "{\n  \"Smtp\": {\n    \"Host\": \"mail.example.com\",\n    \"Port\": 587,\n    \"Password\": \"not shown\"\n  }\n}\n",
        )
        .file(
            "appsettings.Development.json",
            "{\n  \"Smtp\": {\n    \"Host\": \"localhost\"\n  }\n}\n",
        );
    let file = ws.path("Program.cs");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &file);
    wait_long(&mut h, "the index", |app| {
        app.ide.indexing_status().is_some() && app.ide.indexing_idle()
    });
    caret_on(&mut h, 3, ":\"];");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    wait_until(&mut h, "the keys", |app| {
        app.ide
            .completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label.contains("Password")))
    });
    settle(&mut h);
    shoot(&mut h, "guides/editor/configuration-keys", theme);
}

/// SQL: keyword completion after "ord".
fn sql_completion(theme: &str) {
    let ws = example(theme, "sql");
    let path = ws.path("queries/report.sql");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &path);
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    h.event(egui::Event::Text("ord".into()));
    frames(&mut h, 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    wait_until(&mut h, "the completion list", |app| {
        app.ide
            .completion()
            .is_some_and(|c| !c.loading && !c.entries.is_empty())
    });
    shoot(&mut h, "languages/sql/completion", theme);
}

/// The command palette over a project.
fn command_palette(theme: &str) {
    let ws = example(theme, "sql");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("queries/recent_orders.sql"));
    command(&mut h, ids::COMMAND_PALETTE);
    frames(&mut h, 2);
    h.event(egui::Event::Text("format".into()));
    frames(&mut h, 3);
    shoot(&mut h, "guides/search-and-problems/command-palette", theme);
}

/// Rust: hover over a call, served by rust-analyzer.
fn rust_hover(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 3, "basket_total");
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    loop {
        command(&mut h, ids::SHOW_HOVER);
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < until && h.state().ide.hover().is_none() {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if h.state()
            .ide
            .hover()
            .is_some_and(|hover| hover.text.contains("basket"))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "hover: {:?}",
            h.state().ide.hover()
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    shoot(&mut h, "guides/editor/hover", theme);
}

/// Rust: Rename asked for while rust-analyzer is still indexing: refused
/// with the reason, and the status bar says the server is indexing
/// (contract 3.29).
fn rust_rename_while_indexing(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 3, "basket_total");
    let doc = h.state().active().unwrap();
    assert!(
        h.state()
            .ide
            .document_readiness(doc)
            .is_some_and(|r| !r.state.is_ready()),
        "rust-analyzer finished indexing before the shot"
    );
    command(&mut h, ids::RENAME_SYMBOL);
    for _ in 0..10 {
        h.step();
    }
    shoot(&mut h, "guides/editor/rename-while-indexing", theme);
}

/// Rust: the test run in the Run window, one test failing.
fn rust_tests(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/lib.rs"));
    run_to_end(&mut h, ids::TEST_TASK);
    // The run's toast expires on its own; the picture shows the window.
    h.state_mut().toasts.clear();
    h.get_by_label_contains("Tests (2 passed, 1 failed)")
        .click();
    frames(&mut h, 3);
    shoot(&mut h, "guides/testing/test-results", theme);
}

/// Rust: paused at a breakpoint in lldb-dap, with locals and the stack.
fn rust_debug(theme: &str) {
    debug_at(theme, 11, "guides/debugging/stopped-debugger");
}

/// Paused before the discount's arithmetic: the prediction shows the
/// values the next statements would produce.
fn rust_prediction(theme: &str) {
    debug_at(theme, 16, "guides/debugging/predictions");
}

/// The shop binary built, then debugged to a breakpoint on `line` of
/// the library, Locals open.
fn debug_at(theme: &str, line: u32, page: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1080.0));
    let lib = ws.path("src/lib.rs");
    let main = ws.path("src/main.rs");
    open_file(&mut h, &main);
    run_to_end(&mut h, ids::BUILD_TASK);
    let build = h.state().ide.task_runs().last().unwrap().id;
    h.state_mut().ide.toggle_breakpoint(&lib, line).unwrap();
    let target = h
        .state()
        .debug_targets()
        .into_iter()
        .find(|t| matches!(t, ide_workbench::model::debug::DebugTarget::Artifact { run, target } if *run == build && target == "shop"))
        .expect("the shop binary as a debug target");
    h.state_mut().debug.model.target = Some(target);
    h.state_mut().toasts.clear();
    h.key_press(Key::F5);
    wait_long(&mut h, "the breakpoint", |app| {
        app.ide.debug_position() == Some((lib.as_path(), line))
            && app
                .ide
                .debug_session()
                .is_some_and(|s| !s.scopes().is_empty())
    });
    // Select Locals with the keyboard, then open it (Right expands).
    h.get_by_label("Locals").focus();
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 2);
    wait_long(&mut h, "the locals", |app| {
        app.ide.debug_session().is_some_and(|s| {
            let reference = s.scopes()[0].reference;
            matches!(
                s.children(reference),
                Some(ide_core::debug::Children::Loaded { .. })
            )
        })
    });
    h.state_mut().toasts.clear();
    shoot(&mut h, page, theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

/// Make the Debug dock taller with its splitter's keys.
fn raise_debug_dock(h: &mut Harness<'static, SoriteApp>) {
    h.get_by_label("Resize Debug").focus();
    frames(h, 2);
    for _ in 0..12 {
        h.key_press(Key::ArrowUp);
        frames(h, 1);
    }
    frames(h, 20);
}

/// A Rust program (lldb-dap) whose threads wait for each other's locks,
/// a channel and time: the Threads tab.
fn rust_threads(theme: &str) {
    use ide_workbench::model::debug::{DebugTarget, Tab};
    let ws = example(theme, "rust");
    let main = ws.path("src/main.rs");
    std::fs::write(&main, THREADS_RS).unwrap();
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1000.0));
    open_file(&mut h, &main);
    run_to_end(&mut h, ids::BUILD_TASK);
    let build = h.state().ide.task_runs().last().unwrap().id;
    let line = 1 + THREADS_RS
        .lines()
        .position(|l| l.contains("println!"))
        .unwrap() as u32;
    h.state_mut().ide.toggle_breakpoint(&main, line).unwrap();
    let target = h
        .state()
        .debug_targets()
        .into_iter()
        .find(|t| matches!(t, DebugTarget::Artifact { run, target } if *run == build && target == "shop"))
        .expect("the shop binary as a debug target");
    h.state_mut().debug.model.target = Some(target);
    h.state_mut().debug.model.tab = Tab::Threads;
    h.key_press(Key::F5);
    wait_long(&mut h, "the threads' call stacks", |app| {
        app.ide.debug_position() == Some((main.as_path(), line))
            && app.ide.debug_session().is_some_and(|s| {
                let read = |t: &ide_core::debug::Thread| {
                    matches!(
                        s.thread_stack(t.id),
                        Some(ide_core::debug::StackState::Loaded(_))
                    )
                };
                s.threads().len() == 5 && s.threads().iter().all(read)
            })
    });
    raise_debug_dock(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/debugging/threads", theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

const THREADS_RS: &str = r#"use std::sync::{Mutex, mpsc};
use std::thread::{Builder, sleep};
use std::time::Duration;

static STOCK: Mutex<u32> = Mutex::new(12);
static PRICES: Mutex<u32> = Mutex::new(3);

fn reprice() {
    let _prices = PRICES.lock().unwrap();
    sleep(Duration::from_millis(100));
    let _stock = STOCK.lock().unwrap();
}

fn restock() {
    let _stock = STOCK.lock().unwrap();
    sleep(Duration::from_millis(100));
    let _prices = PRICES.lock().unwrap();
}

fn main() {
    let (_orders, inbox) = mpsc::channel::<u32>();
    let start = |name: &str, work: Box<dyn FnOnce() + Send>| {
        Builder::new().name(name.into()).spawn(work).unwrap();
    };
    start("reprice", Box::new(reprice));
    start("restock", Box::new(restock));
    start("orders", Box::new(move || drop(inbox.recv())));
    start("cleanup", Box::new(|| sleep(Duration::from_secs(60))));
    sleep(Duration::from_millis(500));
    println!("ready");
}
"#;

/// Python (debugpy): asyncio's tasks, read from the paused program.
fn python_tasks(theme: &str) {
    use ide_workbench::model::debug::{DebugTarget, Tab};
    let ws = example(theme, "python");
    let file = ws.path("shop/deliveries.py");
    std::fs::write(&file, TASKS_PY).unwrap();
    let line = 1 + TASKS_PY.lines().position(|l| l.contains("late =")).unwrap() as u32;
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1000.0));
    open_file(&mut h, &file);
    wait_for_server(&mut h);
    h.state_mut().ide.toggle_breakpoint(&file, line).unwrap();
    let is_file = |t: &DebugTarget| matches!(t, DebugTarget::Program { path, .. } if *path == file);
    wait_long(&mut h, "the debug target", |app| {
        app.debug_targets().iter().any(is_file)
    });
    let target = h.state().debug_targets().into_iter().find(is_file);
    h.state_mut().debug.model.target = target;
    h.state_mut().debug.model.tab = Tab::Threads;
    h.key_press(Key::F5);
    wait_long(&mut h, "the breakpoint", |app| {
        app.ide.debug_position() == Some((file.as_path(), line))
            && app
                .ide
                .debug_session()
                .is_some_and(|s| s.selected_frame().is_some())
    });
    wait_for_label_containing(&mut h, "Read Tasks");
    raise_debug_dock(&mut h);
    h.get_by_label("Read Tasks").click();
    wait_long(&mut h, "the tasks", |app| {
        matches!(app.ide.debug_tasks(), Some(Ok(Some(_))))
    });
    frames(&mut h, 10);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/debugging/tasks", theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

const TASKS_PY: &str = r#"import asyncio


async def deliver(order, days):
    await asyncio.sleep(days)
    if order == 1042:
        late = days > 0
    return order


async def notify(delivery):
    order = await delivery
    print("delivered", order)


async def main():
    async with asyncio.TaskGroup() as group:
        for order, days in [(1041, 30), (1042, 0.1), (1043, 60)]:
            delivery = group.create_task(deliver(order, days), name=f"deliver {order}")
            group.create_task(notify(delivery), name=f"notify {order}")


asyncio.run(main())
"#;

/// Python (debugpy): a list of orders as a table in the Value tab.
fn python_value_table(theme: &str) {
    use ide_workbench::model::debug::{DebugTarget, Intent, Tab};
    let ws = example(theme, "python");
    let file = ws.path("shop/orders.py");
    std::fs::write(
        &file,
        "class Order:\n    def __init__(self, number, customer, total, paid):\n        self.number = number\n        self.customer = customer\n        self.total = total\n        self.paid = paid\n\n    def __repr__(self):\n        return f\"Order {self.number}\"\n\n\norders = [\n    Order(1041, \"Amara\", 42.5, True),\n    Order(1042, \"Jonas\", 18.0, False),\n    Order(1043, \"Mei\", 96.25, True),\n    Order(1044, \"Tomas\", 7.75, True),\n]\ndue = [o for o in orders if not o.paid]\nprint(len(due))\n",
    )
    .unwrap();
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1000.0));
    open_file(&mut h, &file);
    wait_for_server(&mut h);
    h.state_mut().ide.toggle_breakpoint(&file, 19).unwrap();
    let is_file = |t: &DebugTarget| matches!(t, DebugTarget::Program { path, .. } if *path == file);
    wait_long(&mut h, "the debug target", |app| {
        app.debug_targets().iter().any(is_file)
    });
    let target = h.state().debug_targets().into_iter().find(is_file);
    h.state_mut().debug.model.target = target;
    h.state_mut().toasts.clear();
    h.key_press(Key::F5);
    wait_long(&mut h, "the breakpoint", |app| {
        app.ide.debug_position() == Some((file.as_path(), 19))
            && app
                .ide
                .debug_session()
                .is_some_and(|s| !s.scopes().is_empty())
    });
    h.get_by_label("Locals").focus();
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    let locals = |app: &SoriteApp| {
        let s = app.ide.debug_session().unwrap();
        s.scopes()[0].reference
    };
    wait_long(&mut h, "the locals", |app| {
        matches!(
            app.ide.debug_session().unwrap().children(locals(app)),
            Some(ide_core::debug::Children::Loaded { .. })
        )
    });
    let app = h.state_mut();
    let container = locals(app);
    let view = Intent::ViewValue {
        container,
        name: "orders".into(),
    };
    app.debug.model.apply(&mut app.ide, view).unwrap();
    assert_eq!(h.state().debug.model.tab, Tab::Value);
    // debugpy calls `repr`, so the rows wait for the person.
    wait_for_label_containing(&mut h, "Read 4 Rows");
    // The prediction's lines above move the button when they arrive.
    wait_for_label_containing(&mut h, "Prediction details");
    frames(&mut h, 10);
    h.get_by_label("Read 4 Rows").click();
    wait_long(&mut h, "the rows", |app| {
        let s = app.ide.debug_session().unwrap();
        let loaded = |reference| match s.children(reference) {
            Some(ide_core::debug::Children::Loaded { items, .. }) => Some(items),
            _ => None,
        };
        let orders = loaded(container)
            .and_then(|l| l.iter().find(|v| v.name == "orders"))
            .and_then(|v| loaded(v.reference));
        orders.is_some_and(|o| {
            o.iter()
                .filter(|v| v.name.bytes().all(|b| b.is_ascii_digit()))
                .all(|v| loaded(v.reference).is_some())
        })
    });
    frames(&mut h, 10);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/debugging/value-table", theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

/// Python (debugpy and Pyright): paused before a `None` is dereferenced.
/// The prediction joins Pyright's optional-member warning with the
/// observed `None`, explains its inputs and suggests a breakpoint.
fn python_prediction_hazard(theme: &str) {
    let ws = example(theme, "python");
    let file = ws.path("shop/lookup.py");
    std::fs::write(
        &file,
        "import os\n\nuser = os.environ.get(\"SHOP_USER\")\ncount = 2\ntotal = count * 10 + 1\nprint(user.upper(), total)\n",
    )
    .unwrap();
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1080.0));
    open_file(&mut h, &file);
    wait_for_server(&mut h);
    wait_long(&mut h, "Pyright's warning", |app| {
        app.ide.problems().iter().any(|f| {
            f.problems
                .iter()
                .any(|p| p.code.as_deref() == Some("reportOptionalMemberAccess"))
        })
    });
    h.state_mut().ide.toggle_breakpoint(&file, 4).unwrap();
    wait_long(&mut h, "the debug target", |app| {
        app.debug_targets().iter().any(|t| {
            matches!(t, ide_workbench::model::debug::DebugTarget::Program { path, .. } if *path == file)
        })
    });
    let target = h
        .state()
        .debug_targets()
        .into_iter()
        .find(|t| matches!(t, ide_workbench::model::debug::DebugTarget::Program { path, .. } if *path == file))
        .unwrap();
    h.state_mut().debug.model.target = Some(target);
    h.state_mut().toasts.clear();
    h.key_press(Key::F5);
    wait_long(&mut h, "the breakpoint", |app| {
        app.ide.debug_position() == Some((file.as_path(), 4))
            && app
                .ide
                .debug_session()
                .is_some_and(|s| !s.scopes().is_empty())
    });
    h.get_by_label("Locals").focus();
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    wait_long(&mut h, "the prediction", |app| {
        app.ide
            .prediction_insight()
            .is_some_and(|i| i.hazards.iter().any(|h| h.because.is_some()))
    });
    h.get_by_label("Prediction details").click();
    frames(&mut h, 4);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/debugging/prediction-hazards", theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

/// Version Control: changed files of a Git repository and their diff.
fn vcs_changes(theme: &str) {
    let ws = example(theme, "rust").file(".gitignore", "/target\n");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with VAT"]);
    std::fs::write(
        ws.path("src/lib.rs"),
        std::fs::read_to_string(ws.path("src/lib.rs"))
            .unwrap()
            .replace("net * 12 / 10", "net * 6 / 5")
            .replace("discounted(999, 10), 899", "discounted(999, 10), 900"),
    )
    .unwrap();
    std::fs::write(ws.path("README.md"), "# Shop\n\nPrices for the shop.\n").unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the changes", |app| {
        app.ide
            .vcs_changes("git", app.ide.workspace().unwrap().root())
            .len()
            >= 2
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/version-control/changes", theme);
}

/// Version Control: the impact of the working changes (P4-030): a
/// public function's signature changed, so the file calling it is listed.
fn vcs_change_impact(theme: &str) {
    let ws = example(theme, "rust").file(".gitignore", "/target\n");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with VAT"]);
    std::fs::write(
        ws.path("src/lib.rs"),
        std::fs::read_to_string(ws.path("src/lib.rs"))
            .unwrap()
            .replace(
                "pub fn discounted(total: i64, percent: i64) -> i64",
                "pub fn discounted(total: i64, percent: u8) -> i64",
            )
            .replace(
                "total - total * percent / 100",
                "total - total * i64::from(percent) / 100",
            ),
    )
    .unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    h.state_mut()
        .ide
        .set_setting(
            "experiments.change_impact",
            &ide_core::settings_catalogue::SettingScope::Application,
            serde_json::json!(true),
        )
        .unwrap();
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the changes", |app| {
        !app.ide
            .vcs_changes("git", app.ide.workspace().unwrap().root())
            .is_empty()
    });
    h.state_mut().ide.request_projects().ok();
    wait_until(&mut h, "the projects", |app| {
        !app.ide.project_model().projects.is_empty()
    });
    h.get_by_label("Impact").click();
    frames(&mut h, 2);
    h.get_by_label("Analyze Impact of Changes").click();
    wait_until(&mut h, "the analysis", |app| {
        matches!(
            app.ide.change_impact().map(|v| &v.state),
            Some(ide_core::change_impact::ImpactState::Ready(_))
        )
    });
    h.state_mut().toasts.clear();
    frames(&mut h, 4);
    shoot(&mut h, "guides/version-control/change-impact", theme);
}

/// The Architecture window and diagram over a layered workspace whose
/// `web` uses `storage` against its boundary rules (P4-031).
fn architecture(theme: &str) {
    let ws = example(theme, "architecture");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("web/Cargo.toml"));
    command(&mut h, ids::SHOW_ARCHITECTURE);
    wait_until(&mut h, "the boundary check", |app| {
        !app.ide.boundary_report().violations.is_empty()
    });
    // Select the offending member in the diagram.
    wait_until(&mut h, "the graph", |app| {
        (app.ide.drawn_architecture()).is_some_and(|d| !d.source.forbidden.is_empty())
    });
    {
        let app = h.state_mut();
        let drawn = app.ide.drawn_architecture().unwrap();
        let nodes = &drawn.source.graph.nodes;
        let web = nodes.iter().find(|n| n.name == "web").unwrap();
        app.architecture.view.selected = Some(web.key.clone());
    }
    h.state_mut().toasts.clear();
    frames(&mut h, 4);
    shoot(&mut h, "guides/architecture/architecture", theme);
}

/// A lock file of the layered workspace: its seven members, and what two
/// of them use from outside.
fn shop_lock(now: bool) -> String {
    let mut all: Vec<(&str, &str, &[&str])> = vec![
        (
            "api",
            "",
            &["billing", "domain", "hyper", "serde_json", "shared"],
        ),
        ("app", "", &["api", "web"]),
        ("billing", "", &["domain", "shared"]),
        ("bytes", if now { "1.10.1" } else { "1.9.0" }, &[]),
        ("domain", "", &["serde", "shared"]),
        ("http", "1.3.1", &["bytes", "itoa"]),
        ("http-body", "1.0.1", &["bytes", "http"]),
        ("hyper", "1.6.0", &["bytes", "http", "http-body", "itoa"]),
        ("itoa", "1.0.15", &[]),
        ("serde", "1.0.219", &[]),
        ("serde_json", "1.0.140", &["itoa", "serde"]),
        ("shared", "", &[]),
        ("web", "", &["domain", "hyper", "shared", "storage"]),
    ];
    match now {
        true => all.extend([
            ("libsqlite3-sys", "0.32.0", &[] as &[&str]),
            ("rusqlite", "0.34.0", &["libsqlite3-sys"]),
            ("storage", "", &["domain", "rusqlite", "shared"]),
        ]),
        false => all.push(("storage", "", &["domain", "serde_json", "shared"])),
    }
    all.sort();
    let mut text = "version = 4\n".to_owned();
    for (name, version, uses) in all {
        let (version, source) = match version {
            "" => ("0.1.0", ""),
            v => (
                v,
                "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
            ),
        };
        text += &format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{source}");
        if !uses.is_empty() {
            let uses: Vec<String> = uses.iter().map(|u| format!(" \"{u}\",\n")).collect();
            text += &format!("dependencies = [\n{}]\n", uses.concat());
        }
    }
    text
}

/// The packages of the workspace, compared with the last commit, and then
/// the ways from one to another (P4E-002).
fn architecture_packages(theme: &str) {
    use ide_core::architecture_graphs::SHOW_PACKAGES;
    let ws = example(theme, "architecture");
    std::fs::write(ws.path("Cargo.lock"), shop_lock(false)).unwrap();
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "The shop"]);
    std::fs::write(ws.path("Cargo.lock"), shop_lock(true)).unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    wait_until(&mut h, "the project", |app| {
        !app.ide.dependency_projects().is_empty()
    });
    command(&mut h, SHOW_PACKAGES);
    let key = |app: &SoriteApp, name: &str| {
        let drawn = app.ide.drawn_architecture()?;
        let node = drawn.source.graph.nodes.iter().find(|n| n.name == name);
        node.map(|n| n.key.clone())
    };
    wait_until(&mut h, "the packages", |app| key(app, "rusqlite").is_some());
    let project = h.state().ide.dependency_projects()[0].id.clone();
    h.state_mut().ide.compare_architecture(&project, "HEAD");
    wait_until(&mut h, "the comparison", |app| {
        let older = app.ide.older_architecture();
        older.is_some_and(|o| o.answer.is_some())
    });
    h.state_mut().toasts.clear();
    settle(&mut h);
    shoot(&mut h, "guides/architecture/packages", theme);

    let (from, to) = (key(h.state(), "app"), key(h.state(), "bytes"));
    let app = h.state_mut();
    app.ide.end_architecture_comparison();
    app.architecture.view.start = from;
    app.architecture.view.trace_to(&to.clone().unwrap());
    app.architecture.view.selected = to;
    wait_until(&mut h, "the ways", |app| {
        (app.ide.drawn_architecture()).is_some_and(|d| !d.ways.is_empty())
    });
    settle(&mut h);
    shoot(&mut h, "guides/architecture/ways", theme);
}

/// Version Control: the History section for the file and the symbol at
/// the caret (P4-032), over a few revisions of the shop.
fn vcs_history_context(theme: &str) {
    let ws = example(theme, "rust").file(".gitignore", "/target\n");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with VAT"]);
    let edit = |from: &str, to: &str, message: &str, also: Option<(&str, &str)>| {
        let path = ws.path("src/lib.rs");
        let text = std::fs::read_to_string(&path).unwrap().replace(from, to);
        std::fs::write(&path, text).unwrap();
        if let Some((file, text)) = also {
            std::fs::write(ws.path(file), text).unwrap();
        }
        git(&ws.root, &["commit", "-q", "-am", message]);
    };
    std::fs::write(ws.path("CHANGELOG.md"), "# Changes\n").unwrap();
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Start a changelog"]);
    edit(
        "let net: i64 = prices.iter().sum();",
        "let net: i64 = prices.iter().copied().sum();",
        "Sum copied prices (#14)",
        Some(("CHANGELOG.md", "# Changes\n\n- Totals sum copied prices.\n")),
    );
    edit("net * 12 / 10", "net * 6 / 5", "Simplify VAT", None);
    edit(
        "let net: i64 = prices.iter().copied().sum();",
        "let net: i64 = prices.iter().sum();",
        "Sum borrowed prices",
        Some((
            "CHANGELOG.md",
            "# Changes\n\n- Totals sum borrowed prices.\n",
        )),
    );
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/lib.rs"));
    // The caret in basket_total.
    {
        let app = h.state_mut();
        let doc = app.active().unwrap();
        let at = app.ide.document(doc).unwrap().text.line_to_char(9);
        app.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
    }
    h.state_mut().show_view("vcs");
    frames(&mut h, 2);
    h.get_by_label("History of the current file").click();
    wait_until(&mut h, "the history context", |app| {
        matches!(
            app.ide.history_context().map(|v| &v.state),
            Some(ide_core::history_context::HistoryContextState::Ready(_))
        )
    });
    h.state_mut().toasts.clear();
    frames(&mut h, 4);
    shoot(&mut h, "guides/version-control/history-context", theme);
}

/// Pull and merge requests (P4-032 hosted follow-up) against a local
/// GitLab API fixture: a merge request with its checks, its review
/// controls and a resolvable thread, then an approval as it would be
/// sent. No real service or account.
fn vcs_change_requests(theme: &str) {
    use super::change_requests::{fixture, git, serve};
    use ide_workbench::model::change_requests as cr;
    use std::collections::BTreeMap;
    let p = "/api/v4/projects/group%2Fproj";
    let head = "4444444444444444444444444444444444444444";
    let list: serde_json::Value = serde_json::from_slice(&fixture("merge_requests.json")).unwrap();
    let mut routes = BTreeMap::new();
    let get = |path: &str| format!("GET {p}{path}");
    routes.insert(
        get("/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=50&page=1"),
        (200, fixture("merge_requests.json")),
    );
    routes.insert(
        get("/merge_requests/7"),
        (200, list[0].to_string().into_bytes()),
    );
    routes.insert(
        get("/merge_requests/7/diffs?per_page=50&page=1"),
        (200, fixture("diffs.json")),
    );
    routes.insert(
        get("/merge_requests/7/discussions?per_page=50&page=1"),
        (200, fixture("discussions.json")),
    );
    routes.insert(
        get(&format!(
            "/repository/commits/{head}/statuses?per_page=50&page=1"
        )),
        (200, fixture("statuses.json")),
    );
    let (web, _seen) = serve(routes);
    let ws = Workspace::new().file("a.txt", "one\n").settings(&format!(
        "theme = \"builtin.{theme}\"\n[[hosting.instance]]\nprovider = \"gitlab\"\nurl = \"{web}\"\n"
    ));
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "init"]);
    git(
        &ws.root,
        &["remote", "add", "origin", &format!("{web}/group/proj.git")],
    );
    let mut h = launch_trusted_sized(&ws, TALL);
    h.state_mut().show_view("vcs");
    frames(&mut h, 3);
    h.get_by_label("Pull and Merge Requests").click();
    frames(&mut h, 2);
    h.get_by_label("Find Hosted Repositories").click();
    wait_until(&mut h, "the hosted repository", |app| {
        !app.ide.hosting_repositories().is_empty() && app.ide.credential_status().loaded
    });
    let web_url = h.state().ide.hosting_repositories()[0]
        .hosted
        .instance
        .web
        .clone();
    h.state_mut()
        .ide
        .set_hosting_token(&web_url, Some("glpat-synthetic-docs".into()))
        .unwrap();
    h.get_by_label("Show Merge Requests").click();
    wait_until(&mut h, "the merge requests", |app| {
        app.change_requests.read(&app.ide).list.items.len() == 2
    });
    let row = {
        let app = h.state();
        let view = app.change_requests.read(&app.ide);
        let first = &view.list.items[0];
        format!("{}, {}", cr::row_text(first), cr::row_detail(first))
    };
    h.get_by_label(&row).click();
    wait_until(&mut h, "the merge request", |app| {
        let v = app.change_requests.read(&app.ide);
        v.request.is_some() && v.checks.items.len() == 4 && v.comments.items.len() == 3
    });
    frames(&mut h, 2);
    h.get_by_label("Changed files (3)").click();
    frames(&mut h, 3);
    h.state_mut().toasts.clear();
    frames(&mut h, 2);
    shoot(&mut h, "guides/version-control/change-requests", theme);

    h.get_by_label("Approve…").click();
    frames(&mut h, 3);
    h.get_by_label("Review…").click();
    wait_until(&mut h, "the approval as it would be sent", |app| {
        matches!(app.dialog, Some(super::super::Dialog::HostSend(_)))
    });
    h.state_mut().toasts.clear();
    frames(&mut h, 4);
    shoot(
        &mut h,
        "guides/version-control/change-request-approve",
        theme,
    );
}

/// Find in Files over a project.
fn find_in_files(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, ids::FIND_IN_FILES);
    frames(&mut h, 2);
    h.event(egui::Event::Text("basket".into()));
    h.key_press(Key::Enter);
    wait_until(&mut h, "the results", |app| {
        matches!(
            app.ide.search_state(),
            ide_core::search::SearchState::Done(_)
        )
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/search-and-problems/find-in-files", theme);
}

/// The terminal, running the project's binary.
fn terminal(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/main.rs"));
    // Built first: the build's warning is not this picture's subject.
    run_to_end(&mut h, ids::BUILD_TASK);
    h.state_mut().toasts.clear();
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Backtick);
    frames(&mut h, 4);
    h.get_by_label_contains("Terminal: ").click();
    frames(&mut h, 2);
    // A short prompt and a clear screen: the picture shows no machine
    // or temporary folder names.
    h.event(egui::Event::Text("PS1='shop$ '; clear\n".into()));
    // Cleared: the first row is the new prompt.
    wait_long(&mut h, "the cleared screen", |app| {
        app.ide.terminals().first().is_some_and(|(id, _)| {
            app.ide.terminal(*id).is_some_and(|t| {
                let rows: Vec<String> = t
                    .snapshot()
                    .rows
                    .into_iter()
                    .filter(|r| !r.trim().is_empty())
                    .collect();
                rows.len() == 1 && rows[0].trim() == "shop$"
            })
        })
    });
    h.event(egui::Event::Text("cargo run -q\n".into()));
    wait_long(&mut h, "the program's output", |app| {
        app.ide.terminals().first().is_some_and(|(id, _)| {
            app.ide
                .terminal(*id)
                .is_some_and(|t| t.snapshot().rows.iter().any(|r| r.contains("Total: 39.41")))
        })
    });
    shoot(&mut h, "guides/terminal/terminal", theme);
}

/// The settings dialog.
fn settings(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    command(&mut h, ide_workbench::model::toolbar::SETTINGS);
    frames(&mut h, 4);
    shoot(&mut h, "guides/settings/settings-dialog", theme);
}

/// The Performance page: the text index's two switches and the index space.
fn index_space(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_until(&mut h, "the index", |app| {
        app.ide.indexing_idle() && app.ide.index_store().is_some()
    });
    command(&mut h, ide_workbench::model::toolbar::SETTINGS);
    frames(&mut h, 4);
    h.get_by_label("Performance").click();
    frames(&mut h, 4);
    wait_until(&mut h, "the sizes", |app| app.ide.index_usage().is_some());
    h.get_by_label("Give Back Unused Space").scroll_to_me();
    frames(&mut h, 4);
    shoot(&mut h, "guides/settings/index-space", theme);
}

fn put(ws: &Workspace, file: &str, text: &str) {
    let path = ws.path(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Build in a CMake project with three presets: which one it starts.
fn choose_build_task(theme: &str) {
    let ws = themed(theme);
    put(
        &ws,
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.25)\nproject(orders CXX)\nadd_executable(orders main.cpp)\n",
    );
    put(&ws, "main.cpp", "int main() {\n    return 0;\n}\n");
    let preset = |n: &str| format!("{{\"name\": \"{n}\", \"binaryDir\": \"build/{n}\"}}");
    let build = |n: &str| format!("{{\"name\": \"{n}\", \"configurePreset\": \"{n}\"}}");
    let names = ["debug", "release", "address-sanitizer"];
    put(
        &ws,
        "CMakePresets.json",
        &format!(
            "{{\"version\": 6, \"configurePresets\": [{}], \"buildPresets\": [{}]}}",
            names.map(preset).join(", "),
            names.map(build).join(", ")
        ),
    );
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("main.cpp"));
    wait_long(&mut h, "the build tasks", |app| {
        app.ide.task_configs().len() >= names.len()
    });
    command(&mut h, ids::BUILD_TASK);
    settle(&mut h);
    assert!(matches!(
        h.state().dialog,
        Some(super::Dialog::ChooseTask { .. })
    ));
    shoot(&mut h, "guides/tasks/choose-build-task", theme);
}

/// The Development Environment page with a project that asks for a target
/// and a component its toolchain lacks.
fn missing_components(theme: &str) {
    let ws = example(theme, "rust");
    put(
        &ws,
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"stable\"\ncomponents = [\"llvm-tools\"]\ntargets = [\"aarch64-unknown-linux-gnu\"]\n",
    );
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_long(&mut h, "the requirements", |app| {
        app.ide.toolchains().is_some() && !app.ide.toolchains_discovering()
    });
    settle(&mut h);
    shoot(&mut h, "guides/setup/missing-components", theme);
}

/// A folder with three ecosystems, some of whose tools this machine has.
fn folder_needs(theme: &str) {
    let ws = example(theme, "rust");
    put(
        &ws,
        "web/package.json",
        "{\"name\":\"shop-web\",\"engines\":{\"node\":\">=26\"},\"scripts\":{\"build\":\"vite build\"}}\n",
    );
    put(&ws, "web/src/main.ts", "export const shop = 1;\n");
    put(
        &ws,
        "reports/pyproject.toml",
        "[project]\nname = \"reports\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\n",
    );
    put(&ws, "reports/reports.py", "TOTAL = 0\n");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_long(&mut h, "the summary", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => {
            s.toolchains.setup.languages.len() == 3
                && !s.toolchains.setup.reading
                && !app.ide.toolchains_discovering()
        }
        _ => false,
    });
    settle(&mut h);
    shoot(&mut h, "guides/setup/folder-needs", theme);
}

/// A development container definition, explained.
fn dev_container(theme: &str) {
    let ws = example(theme, "rust");
    put(
        &ws,
        ".devcontainer/devcontainer.json",
        "{\n  \"name\": \"Shop\",\n  \"image\": \"mcr.example.com/devcontainers/rust:1\",\n  \"features\": { \"ghcr.io/devcontainers/features/node:1\": {} },\n  \"forwardPorts\": [8080, \"db:5432\"],\n  \"containerEnv\": { \"DATABASE_URL\": \"postgres://db/shop\" },\n  \"initializeCommand\": \"make certificates\",\n  \"postCreateCommand\": \"cargo fetch\",\n  \"capAdd\": [\"SYS_PTRACE\"]\n}\n",
    );
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.request_projects().unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_long(&mut h, "the summary", |app| match &app.dialog {
        Some(Dialog::Settings(s)) => {
            !s.toolchains.setup.containers.is_empty()
                && !s.toolchains.setup.languages.is_empty()
                && !s.toolchains.setup.reading
                && !app.ide.toolchains_discovering()
        }
        _ => false,
    });
    settle(&mut h);
    shoot(&mut h, "guides/setup/dev-container", theme);
}

/// A tool Sorite installed, with what can be done about it.
fn managed_tools(theme: &str) {
    let ws = example(theme, "typescript");
    super::settings::installed_node(&ws.config);
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Languages));
    wait_long(&mut h, "discovery", |app| {
        app.ide.toolchains().is_some() && !app.ide.toolchains_discovering()
    });
    settle(&mut h);
    h.get_by_label("Installed by Sorite").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/setup/managed-tools", theme);
}

/// A Python project with two environments: the chosen one, and where it is
/// in use.
fn choose_interpreter(theme: &str) {
    let ws = example(theme, "python");
    // `VIRTUAL_ENV` layouts made by Python itself; nothing is installed.
    let make = |python: &str, name: &str| {
        let status = std::process::Command::new(python)
            .args(["-m", "venv", "--without-pip"])
            .arg(ws.path(name))
            .status()
            .unwrap();
        assert!(status.success());
    };
    make("python3", ".venv");
    make("python3.12", "venv");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("shop/prices.py"));
    wait_for_server(&mut h);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
        egui::Key::U,
    );
    let project = "sorite.python/project#.";
    wait_long(&mut h, "the project", |app| {
        app.ide.default_toolchain(project).is_some()
    });
    let python = ws.path("venv").join("bin").join("python");
    let ide = &mut h.state_mut().ide;
    ide.select_toolchain(project, Some(&python)).unwrap();
    ide.evaluate_project(project).unwrap();
    wait_long(&mut h, "the evaluated model", |app| {
        matches!(
            app.ide.project_evaluation(project),
            ide_core::project_model::EvaluationStatus::Ready { .. }
        )
    });
    wait_for_server(&mut h);
    h.state_mut().tasks.refresh_toolchain();
    settle(&mut h);
    shoot(&mut h, "languages/python/choose-interpreter", theme);
}

/// A Rust project with two toolchains, one of them chosen.
fn choose_rust_toolchain(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
        egui::Key::U,
    );
    let project = "sorite.rust/project#.";
    wait_long(&mut h, "a compiler to choose", |app| {
        !app.ide.toolchains_discovering() && !app.ide.toolchain_candidates(project).is_empty()
    });
    let ide = &mut h.state_mut().ide;
    let compiler = ide.toolchain_candidates(project)[0].path.clone();
    ide.select_toolchain(project, Some(&compiler)).unwrap();
    wait_for_server(&mut h);
    h.state_mut().tasks.refresh_toolchain();
    settle(&mut h);
    shoot(&mut h, "languages/rust/choose-toolchain", theme);
}

/// The variables of a project, being edited.
fn project_variables(theme: &str) {
    use ide_core::runconfig::EnvEntry;
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    wait_long(&mut h, "the requirements", |app| {
        app.ide.toolchains().is_some() && !app.ide.toolchains_discovering()
    });
    let ide = &mut h.state_mut().ide;
    let project = ide.project_toolchains().projects[0].project.clone();
    let secret = ide.project_secret_name(&project, "SHOP_API_KEY");
    ide.set_run_secret(&secret, Some("example-only".into()))
        .unwrap();
    let env = vec![
        EnvEntry::text("SHOP_REGION", "north"),
        EnvEntry::text("RUST_LOG", "shop=debug"),
        EnvEntry::secret("SHOP_API_KEY", secret),
    ];
    ide.set_project_environment(&project, env).unwrap();
    // Opened again, so that it lists what was just set.
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Build));
    settle(&mut h);
    h.get_by_label_contains("Edit variables of").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/setup/project-variables", theme);
    h.get_by_label_contains("Edit variables of").click();
    settle(&mut h);
    h.get_by_label("Save Variables").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/setup/project-variables-edit", theme);
}

/// How much language servers do before they are asked (P4E-072).
fn language_server_mode(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Languages));
    settle(&mut h);
    // Searched for, so that the picture has no tools of this machine.
    h.get_by_label("Search settings").focus();
    settle(&mut h);
    h.get_by_label("Search settings")
        .type_text("language server");
    settle(&mut h);
    shoot(&mut h, "guides/settings/language-server-mode", theme);
}

/// Who answers the features of a language, beside a real rust-analyzer.
fn language_features(theme: &str) {
    use ide_core::feature_owners::LanguageFeature;
    use ide_core::settings_catalogue::SettingScope;
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    let rust = SettingScope::Language("rust".into());
    h.state_mut()
        .ide
        .set_setting(LanguageFeature::InlayHints.key(), &rust, "off".into())
        .unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Languages));
    let app = h.state_mut();
    let Some(super::Dialog::Settings(s)) = &mut app.dialog else {
        panic!("the settings dialog");
    };
    s.set_scope(&app.ide, rust);
    settle(&mut h);
    h.get_by_label_contains("Folding:").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/settings/language-features", theme);
}

/// The Extensions view: the bundled extensions.
fn extensions(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/extensions-view", theme);
}

/// Git, a bundled extension (EM-009), selected in the Extensions view.
fn extension_git(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.vcs_activate();
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    h.state_mut().extensions.select("sorite.git");
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/git-extension", theme);
}

/// The page of an extension with a program it can use (DS-014).
fn extension_program(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    h.state_mut().extensions.select("sorite.container-files");
    frames(&mut h, 4);
    h.get_by_label("Allow…").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/extensions/optional-program", theme);
}

/// The Dockerfile and the Compose file of a small shop.
fn shop_recipes(theme: &str) -> Workspace {
    example(theme, "rust")
        .file(
            "Dockerfile",
            "ARG RUST=1.92\n\nFROM rust:$RUST AS build\nWORKDIR /src\nCOPY . .\nRUN cargo build --release\n\nFROM debian:stable-slim\nMAINTAINER shop@example.com\nCOPY --from=build /src/target/release/shop /usr/local/bin/shop\nUSER nobody\nCMD [\"shop\"]\n",
        )
        .file(
            "compose.yaml",
            "services:\n  web:\n    build: .\n    ports: [\"8080:8080\"]\n    depends_on:\n      - \n  worker:\n    build: .\n    command: [\"shop\", \"work\"]\n  db:\n    image: postgres:18\n    volumes:\n      - data:/var/lib/postgresql\n\nvolumes:\n  data:\n",
        )
}

/// A Dockerfile's problem with its quick fix.
fn image_recipe(theme: &str) {
    let ws = shop_recipes(theme);
    let mut h = launch_trusted(&ws);
    let path = ws.path("Dockerfile");
    open_file(&mut h, &path);
    wait_until(&mut h, "the problem", |app| {
        let mut all = app.ide.documents();
        all.any(|d| d.path.ends_with("Dockerfile") && !d.diagnostics.is_empty())
    });
    command(&mut h, "view.toggleProblems");
    settle(&mut h);
    caret_on(&mut h, 9, "MAINTAINER");
    command(&mut h, ids::QUICK_FIX);
    settle(&mut h);
    shoot(&mut h, "guides/editor/image-recipe", theme);
}

/// The names a Compose file can use where the caret is.
fn compose_names(theme: &str) {
    let ws = shop_recipes(theme);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("compose.yaml"));
    caret_on(&mut h, 6, "- ");
    h.key_press(Key::End);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    wait_until(&mut h, "the services", |app| {
        let list = app.ide.completion();
        list.is_some_and(|c| c.entries.iter().any(|e| e.label == "db"))
    });
    settle(&mut h);
    shoot(&mut h, "guides/editor/compose-names", theme);
}

/// The disable prompt (EM-008): a dependent and an unsaved file.
fn extension_disable(theme: &str) {
    let ws = example(theme, "rust");
    let helper = ws.config.join("extensions/cargo-helper");
    std::fs::create_dir_all(&helper).unwrap();
    std::fs::write(
        helper.join("extension.toml"),
        "manifest_version = 5\nid = \"acme.cargo-helper\"\nname = \"Cargo Helper\"\nversion = \"1.0.0\"\npublisher = \"Acme\"\nrequires = [\"sorite.rust\"]\n\n[host]\napi = \"^0.1\"\n",
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.event(egui::Event::Text("// draft ".into()));
    frames(&mut h, 2);
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    {
        let app = h.state_mut();
        app.extensions.select("sorite.rust");
        app.extensions
            .set_enabled(&mut app.ide, "sorite.rust", false);
    }
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/disable-prompt", theme);
}

/// The install prompt (P4-035) for the authoring guide's example.
fn extension_install(theme: &str) {
    let ws = example(theme, "extension");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("extension.toml"));
    let out = tempfile::tempdir().unwrap();
    let (package, _) = ide_core::extensions::package::build(&ws.path(""), out.path()).unwrap();
    h.state_mut().open_extension_package(&package);
    wait_long(&mut h, "the package check", |app| {
        !app.ide.extension_package().is_busy()
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/install-package", theme);
}

/// A disabled theme pack (EM-010): Solarized was the selected theme; with
/// its pack disabled the workbench uses the core theme and the choice is
/// kept for when the pack is enabled again.
fn extension_theme_pack(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut()
        .ide
        .set_theme(&format!("sorite.solarized/{theme}"))
        .unwrap();
    frames(&mut h, 2);
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    {
        let app = h.state_mut();
        app.extensions.select("sorite.solarized");
        app.extensions
            .set_enabled(&mut app.ide, "sorite.solarized", false);
    }
    wait_until(&mut h, "the core theme", |app| {
        app.ide.theme().id.starts_with("builtin.")
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/theme-pack-disabled", theme);
}

/// Sorite AI and the model provider kinds as extensions (EM-011): the
/// AI category, Sorite AI selected after first use.
fn extension_ai(theme: &str) {
    let ws = example(theme, "rust").settings(&format!("theme = \"builtin.{theme}\"\n[ai]\n"));
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .ide
        .activate_ai_workbench(ide_core::ai_workbench::ActivationCause::View(
            ide_core::ai_workbench::SESSIONS_VIEW.into(),
        ))
        .unwrap();
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    {
        let app = h.state_mut();
        app.extensions.set_query("@category:ai");
        app.extensions.select("sorite.ai");
    }
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/ai-extensions", theme);
}

/// A contributed colour theme for the whole window (P4-035), in a folder
/// that is not trusted yet: the banner and the question keep Sorite's own
/// colours.
fn extension_color_theme(theme: &str) {
    let ws = example(theme, "rust");
    let out = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces/color-themes");
    let (package, _) = ide_core::extensions::package::build(&example, out.path()).unwrap();
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut().ide.check_extension_package(&package).unwrap();
    wait_long(&mut h, "the package check", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut()
        .ide
        .install_extension_package(Default::default())
        .unwrap();
    wait_long(&mut h, "the package", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut().ide.dismiss_extension_package();
    let id = if theme == "dark" { "night" } else { "morning" };
    h.state_mut()
        .ide
        .set_theme(&format!("example.harbour-themes/{id}"))
        .unwrap();
    open_file(&mut h, &ws.path("Cargo.toml"));
    open_file(&mut h, &ws.path("src/lib.rs"));
    settle(&mut h);
    shoot(&mut h, "guides/extensions/color-theme", theme);
    h.state_mut().dialog = Some(super::Dialog::ConfirmTrust);
    frames(&mut h, 4);
    shoot(&mut h, "guides/extensions/color-theme-question", theme);
}

/// The example of views, tabs and status items (P4-035): its tool window
/// beside its tab, and its query in the bottom dock.
fn extension_surfaces(theme: &str) {
    let ws = example(theme, "rust");
    let (mut h, _out) = with_team_desk(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    let ctx = h.ctx.clone();
    for command in ["show-owners", "show-release"] {
        h.state_mut()
            .run_command(&format!("example.team-desk/{command}"), &ctx);
    }
    h.state_mut().show_view("example.team-desk/tools");
    settle(&mut h);
    shoot(&mut h, "guides/extensions/views-and-tabs", theme);
}

/// The example extension installed and allowed. Keep the folder: the
/// package is in it.
fn with_team_desk(ws: &Workspace) -> (Harness<'static, SoriteApp>, tempfile::TempDir) {
    let out = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces/team-desk");
    let (package, _) = ide_core::extensions::package::build(&example, out.path()).unwrap();
    let mut h = launch_trusted(ws);
    h.state_mut().ide.check_extension_package(&package).unwrap();
    wait_long(&mut h, "the package check", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut()
        .ide
        .install_extension_package(Default::default())
        .unwrap();
    wait_long(&mut h, "the package", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut().ide.dismiss_extension_package();
    h.state_mut()
        .ide
        .grant_extension("example.team-desk", true)
        .unwrap();
    (h, out)
}

/// A file checked with an extension's schema.
fn extension_schema(theme: &str) {
    let ws = example(theme, "rust");
    std::fs::write(
        ws.path("release.yaml"),
        "# The next release of the shop.\nversion: 2.4.0\nchannel: beta\nowner: Checkout team\nnotes: notes/2.4.0.md\n",
    )
    .unwrap();
    let (mut h, _out) = with_team_desk(&ws);
    open_file(&mut h, &ws.path("release.yaml"));
    wait_long(&mut h, "the schema's problems", |app| {
        app.ide
            .documents()
            .any(|d| d.path.ends_with("release.yaml") && d.diagnostics.len() >= 2)
    });
    command(&mut h, "view.toggleProblems");
    settle(&mut h);
    shoot(&mut h, "guides/extensions/schema", theme);
}

/// The form of a run configuration, filled from an extension's template.
fn extension_run_template(theme: &str) {
    let ws = example(theme, "rust");
    let (mut h, _out) = with_team_desk(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, ids::EDIT_CONFIGURATIONS);
    frames(&mut h, 3);
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 3);
    h.get_by_label("From Extensions").click();
    frames(&mut h, 3);
    h.get_by_label_contains("Preview the Release Notes").click();
    settle(&mut h);
    shoot(&mut h, "guides/extensions/run-template", theme);
}

/// The look and the fonts in Settings, with a bundle of an extension.
fn appearance_fonts(theme: &str) {
    let ws = example(theme, "rust");
    let out = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces/color-themes");
    let (package, _) = ide_core::extensions::package::build(&example, out.path()).unwrap();
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.check_extension_package(&package).unwrap();
    wait_long(&mut h, "the package check", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut()
        .ide
        .install_extension_package(Default::default())
        .unwrap();
    wait_long(&mut h, "the package", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut().ide.dismiss_extension_package();
    open_file(&mut h, &ws.path("Cargo.toml"));
    open_file(&mut h, &ws.path("src/lib.rs"));
    let (look, _) = {
        let ide = &h.state().ide;
        ide.with_appearance_bundle(
            "example.harbour-themes/harbour",
            ide.appearance().settings(),
        )
        .unwrap()
    };
    h.state_mut().ide.set_appearance(look).unwrap();
    settle(&mut h);
    shoot(&mut h, "guides/extensions/appearance-bundle", theme);
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Appearance));
    settle(&mut h);
    h.get_by_label_contains("Ligatures:").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/settings/fonts", theme);
}

/// The built-in high contrast themes.
fn high_contrast(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .ide
        .set_theme(&format!("builtin.high-contrast-{theme}"))
        .unwrap();
    open_file(&mut h, &ws.path("Cargo.toml"));
    open_file(&mut h, &ws.path("src/lib.rs"));
    settle(&mut h);
    shoot(&mut h, "guides/settings/high-contrast", theme);
}

/// A contributed icon pack in the project tree and the tabs (P4-035).
fn extension_icon_pack(theme: &str) {
    let ws = example(theme, "rust");
    let out = tempfile::tempdir().unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/docs-workspaces/icon-pack");
    let (package, _) = ide_core::extensions::package::build(&example, out.path()).unwrap();
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.check_extension_package(&package).unwrap();
    wait_long(&mut h, "the package check", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut()
        .ide
        .install_extension_package(Default::default())
        .unwrap();
    wait_long(&mut h, "the package", |app| {
        !app.ide.extension_package().is_busy()
    });
    h.state_mut().ide.dismiss_extension_package();
    let mut settings = h.state().ide.appearance().settings().clone();
    settings.file_icons = "example.paper-icons/files".into();
    h.state_mut().ide.set_appearance(settings).unwrap();
    open_file(&mut h, &ws.path("Cargo.toml"));
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_long(&mut h, "the icons", |app| {
        app.ide.icon_images().stats().images > 3
    });
    settle(&mut h);
    shoot(&mut h, "guides/extensions/icon-pack", theme);
}

/// The Profiles page for a .NET project that uses Entity Framework Core,
/// with SQL turned off (P4-035).
fn extension_profiles(theme: &str) {
    let ws = example(theme, "dotnet").settings(&format!(
        "theme = \"builtin.{theme}\"\ndisabled_extensions = [\"sorite.sql\"]\n"
    ));
    let project = ws.path("Shop/Shop.csproj");
    let text = std::fs::read_to_string(&project).unwrap();
    let packages = "  <ItemGroup>\n    <PackageReference Include=\"Microsoft.EntityFrameworkCore.Sqlite\" Version=\"10.0.0\" />\n  </ItemGroup>\n</Project>";
    std::fs::write(&project, text.replace("</Project>", packages)).unwrap();
    let mut h = launch_trusted(&ws);
    command(&mut h, "extensions.showProfiles");
    wait_long(&mut h, "the suggestions", |app| {
        let now = app.ide.extension_suggestions();
        now.open().any(|e| e.id == "sorite.sql") && !now.reading
    });
    frames(&mut h, 4);
    h.get_by_label("What was found (2)").click();
    frames(&mut h, 3);
    h.get_by_label("Select SQL, Off \u{00b7} Recommended")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/extensions/profiles", theme);
}

/// Rainbow Brackets turned on for this workspace only (EM-012).
fn extension_workspace_enablement(theme: &str) {
    let ws = example(theme, "rust").settings(&format!("theme = \"builtin.{theme}\"\n"));
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .ide
        .set_extension_preference(
            "sorite.rainbow-brackets",
            ide_core::extension_scopes::EnablementScope::Workspace,
            Some(true),
            ide_core::extension_disable::DisableChoice {
                disable_dependents: false,
                stop_operations: false,
            },
        )
        .unwrap();
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    {
        let app = h.state_mut();
        app.extensions.set_query("rainbow");
        app.extensions.select("sorite.rainbow-brackets");
    }
    frames(&mut h, 4);
    h.get_by_label("This workspace preference for Rainbow Brackets")
        .scroll_to_me();
    frames(&mut h, 5);
    shoot(&mut h, "guides/extensions/workspace-enablement", theme);
}

/// What an extension did and runs now (EM-014), with its language server
/// running.
fn extension_diagnostics(theme: &str) {
    let ws = example(theme, "rust").settings(&format!("theme = \"builtin.{theme}\"\n"));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.root.join("src/main.rs"));
    wait_long(&mut h, "the language server's process", |app| {
        app.ide
            .extension_diagnostics("sorite.rust")
            .is_some_and(|d| !d.processes.is_empty())
    });
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 3);
    {
        let app = h.state_mut();
        app.extensions.set_query("rust");
        app.extensions.select("sorite.rust");
    }
    frames(&mut h, 4);
    wait_long(&mut h, "its memory and CPU", |app| {
        app.extensions
            .diagnostics
            .as_ref()
            .and_then(|d| d.usage.as_ref())
            .is_some_and(|u| u.own_cpu_percent.is_some())
    });
    h.get_by_label_contains("not measured per extension")
        .scroll_to_me();
    frames(&mut h, 5);
    shoot(&mut h, "guides/extensions/diagnostics", theme);
}

/// The welcome page, with no folder open.
fn welcome(theme: &str) {
    let ws = themed(theme);
    let args = Args {
        path: None,
        config: Some(ws.config.clone()),
        key_labels: Some(ide_workbench::keys::Platform::Other),
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(SIZE)
        .with_pixels_per_point(SCALE)
        .wgpu()
        .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()));
    frames(&mut h, 6);
    shoot(&mut h, "getting-started/running/welcome", theme);
}

fn git(root: &Path, args: &[&str]) {
    let out = git_output(root, args);
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// [`git`] on a day that the scene says.
fn git_at(root: &Path, date: &str, args: &[&str]) {
    let out = git_command(root, args)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn git_output(root: &Path, args: &[&str]) -> std::process::Output {
    git_command(root, args).output().expect("git on PATH")
}

fn git_command(root: &Path, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .current_dir(root)
        .args([
            "-c",
            "user.name=Sam Example",
            "-c",
            "user.email=sam@example.invalid",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", root);
    command
}

/// One language's editor: the shop example's prices file with its
/// server running, the deliberate warning in the Problems window.
fn language_editor(theme: &str, workspace: &str, file: &str, prepare: fn(&Path), page: &str) {
    let ws = example(theme, workspace);
    prepare(&ws.root);
    let path = ws.path(file);
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &path);
    wait_for_server(&mut h);
    wait_long(&mut h, "the deliberate warning", |app| {
        app.ide.problems().iter().any(|f| f.path == path)
    });
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    h.state_mut().toasts.clear();
    // Late semantic colouring and inlay hints settle.
    for _ in 0..50 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    shoot(&mut h, &format!("languages/{page}/editor"), theme);
}

fn nothing(_: &Path) {}

/// CMake writes the compile database clangd reads, as the CMake
/// configure task would.
fn cmake_configure(root: &Path) {
    let ok = std::process::Command::new("cmake")
        .args(["-S", ".", "-B", "build"])
        .current_dir(root)
        .output()
        .expect("cmake")
        .status
        .success();
    assert!(ok, "cmake configure failed");
}

fn rust_editor(theme: &str) {
    language_editor(theme, "rust", "src/lib.rs", nothing, "rust");
}

fn csharp_editor(theme: &str) {
    language_editor(theme, "dotnet", "Shop/Prices.cs", nothing, "csharp");
}

fn python_editor(theme: &str) {
    language_editor(theme, "python", "shop/prices.py", nothing, "python");
}

fn java_editor(theme: &str) {
    language_editor(
        theme,
        "java",
        "src/main/java/shop/Prices.java",
        nothing,
        "java",
    );
}

fn typescript_editor(theme: &str) {
    language_editor(theme, "typescript", "src/prices.ts", nothing, "javascript");
}

fn cpp_editor(theme: &str) {
    language_editor(theme, "cpp", "src/prices.cpp", cmake_configure, "cpp");
}

/// The workspace trust question, on a folder opened for the first time.
fn trust_prompt(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    frames(&mut h, 6);
    shoot(&mut h, "getting-started/running/trust", theme);
}

/// Rust completion after `shop::w`.
fn rust_completion(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 4, "let");
    h.key_press(Key::End);
    h.key_press(Key::Enter);
    h.event(egui::Event::Text("let vat = shop::w".into()));
    frames(&mut h, 2);
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    loop {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < until
            && !h.state().ide.completion().is_some_and(|c| {
                !c.loading && c.entries.iter().any(|e| e.label.contains("with_vat"))
            })
        {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if h.state()
            .ide
            .completion()
            .is_some_and(|c| !c.loading && c.entries.iter().any(|e| e.label.contains("with_vat")))
        {
            break;
        }
        assert!(Instant::now() < deadline, "no completion");
        h.key_press(Key::Escape);
    }
    frames(&mut h, 3);
    shoot(&mut h, "guides/editor/completion", theme);
}

/// A tool window beside the Rust example's library.
fn tool_window(theme: &str, view: &str, page: &str) {
    tool_window_in(theme, "rust", "src/lib.rs", view, page);
}

fn tool_window_in(theme: &str, workspace: &str, file: &str, view: &str, page: &str) {
    tool_window_expanded(theme, workspace, file, view, None, page);
}

/// `expand`: a tree row to open first, with the keyboard.
fn tool_window_expanded(
    theme: &str,
    workspace: &str,
    file: &str,
    view: &str,
    expand: Option<&str>,
    page: &str,
) {
    let ws = example(theme, workspace);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path(file));
    wait_for_server(&mut h);
    h.state_mut().show_view(view);
    for _ in 0..25 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    if let Some(row) = expand {
        // The tool window's row: the Project tree may show the same name.
        h.get_all_by_label(row)
            .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .unwrap()
            .focus();
        frames(&mut h, 1);
        h.key_press(Key::ArrowRight);
        frames(&mut h, 4);
    }
    h.state_mut().toasts.clear();
    shoot(&mut h, page, theme);
}

fn tasks_view(theme: &str) {
    tool_window(theme, "tasks", "guides/tasks/tasks");
}

/// AI > Chat without an `[ai]` section: the setup dialog (AW-009).
fn ai_no_provider(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().open_chat();
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/no-provider", theme);
}

/// Settings, AI Assistance: a key in the credential store and one in a
/// variable, which has to be set: `EXAMPLE_KEY=demo` (nothing is sent).
fn ai_keys(theme: &str) {
    if std::env::var_os("EXAMPLE_KEY").is_none() {
        eprintln!("guides/ai/keys is left as it is: EXAMPLE_KEY is not set");
        return;
    }
    let provider = |id: &str, key: &str| {
        format!(
            "[[ai.providers]]\nid = \"{id}\"\nbase_url = \"https://{id}.example/v1\"\nmodels = [\"m\"]\n{key}\n"
        )
    };
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\n[ai]\n{}{}\n[ai.routes]\nchat = \"north/m\"\n",
        provider("north", "api_key_store = true"),
        provider("south", "api_key_env = \"EXAMPLE_KEY\""),
    ));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut()
        .ide
        .set_ai_key("north", Some("demo".into()))
        .unwrap();
    h.state_mut()
        .open_settings(Some(ide_workbench::model::settings::Category::Ai));
    settle(&mut h);
    h.get_by_label_contains("Other programs you start")
        .scroll_to_me();
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/keys", theme);
}

/// A loopback model that answers every request with `reply`, streamed
/// as one chunk (no network leaves the machine).
fn stub_model(reply: &'static str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut got = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if got.len() >= end + 4 + length {
                        break;
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
            let chunk = serde_json::json!({"choices": [{"index": 0, "delta": {"content": reply}}]});
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: {{\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n"
            );
        }
    });
    url
}

fn ai_settings_for(theme: &str, url: &str) -> String {
    format!(
        "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
    )
}

/// The Agents window (AW-009): a run waiting for its plan's approval and
/// an ended one, each in its own conversation.
fn ai_agents(theme: &str) {
    let url =
        stub_model("1. Read `with_vat` in src/lib.rs\n2. Explain where the 20% rate comes from");
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, ended) = h
        .state_mut()
        .ide
        .conversation_new_run("List the public functions", false, true)
        .unwrap();
    h.state_mut()
        .ide
        .with_ai(|ai, ide| ai.agent_end(ide, ended, "stopped by you"));
    h.state_mut()
        .ide
        .conversation_new_run("Explain the VAT rate", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agents", theme);
}

/// Agents & Skills, Capabilities and MCP Connections (P4-035A) over an
/// example folder with instructions, skills and an agent definition.
fn ai_management(theme: &str) {
    use ide_core::guidance::{GuidanceKind, GuidanceView};
    let url = stub_model("Prices are stored in pence.");
    let ws = example(theme, "agent-files").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let ctx = h.ctx.clone();
    let select = |h: &mut Harness<'static, SoriteApp>, kind: GuidanceKind, relative: &str| {
        wait_until(h, "the agent files", |app| {
            matches!(
                app.ide.guidance(),
                GuidanceView::Ready {
                    updating: false,
                    ..
                }
            )
        });
        let GuidanceView::Ready { catalogue, .. } = h.state().ide.guidance() else {
            unreachable!()
        };
        let id = catalogue
            .entries
            .iter()
            .find(|e| e.relative == relative)
            .map(|e| e.id.clone())
            .expect("the file");
        h.state_mut().management.guidance.kind = kind;
        h.state_mut().management.guidance.selected = Some(id.clone());
        frames(h, 2);
        wait_until(
            h,
            "the text",
            |app| matches!(app.ide.guidance_preview(), Some(Ok(p)) if p.id == id),
        );
        settle(h);
        id
    };
    h.state_mut().run_command("sorite.ai.manageGuidance", &ctx);
    frames(&mut h, 2);
    select(&mut h, GuidanceKind::Agent, ".claude/agents/reviewer.md");
    shoot(&mut h, "guides/ai/agent-definition", theme);
    let id = select(&mut h, GuidanceKind::Instructions, "AGENTS.md");
    let digest = match h.state().ide.guidance_preview() {
        Some(Ok(p)) => p.digest.clone(),
        other => panic!("{other:?}"),
    };
    h.state_mut().ide.choose_guidance(&id, &digest).unwrap();
    settle(&mut h);
    shoot(&mut h, "guides/ai/agent-instructions", theme);
    h.state_mut()
        .run_command("sorite.ai.showCapabilities", &ctx);
    frames(&mut h, 2);
    h.state_mut().management.capabilities.selected = Some("sorite.read_range".into());
    settle(&mut h);
    shoot(&mut h, "guides/ai/capabilities", theme);
    h.state_mut().run_command("sorite.ai.showConnections", &ctx);
    h.state_mut().ide.inspect_mcp_files().unwrap();
    wait_until(&mut h, "the MCP file", |app| app.ide.mcp_files().is_some());
    settle(&mut h);
    shoot(&mut h, "guides/ai/connections", theme);
}

/// A run's card after the person edited a file the run read (AW-012):
/// the folders the run may propose changes in, and what went out of date.
fn ai_agent_freshness(theme: &str) {
    let url = stub_model("1. Read `with_vat` in src/lib.rs\n2. Propose a 25% rate");
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    let lib = ws.path("src/lib.rs");
    open_file(&mut h, &lib);
    let doc = h
        .state()
        .ide
        .documents()
        .find(|d| d.path == lib)
        .map(|d| d.id)
        .expect("the open file");
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Raise the VAT rate to 25%", true, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let read = ide_core::workspace::canonicalize(&lib).unwrap_or(lib.clone());
    h.state_mut().ide.agent_note_read_for_test(run, &read);
    // The person types in the file while the run waits.
    h.state_mut().ide.edit(
        doc,
        ide_core::text::EditCommand::Type("// checked\n".into()),
    );
    wait_until(&mut h, "the out-of-date notice", |app| {
        app.agents.rows.iter().any(|r| r.stale.is_some())
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agent-freshness", theme);
}

/// An external agent's run in the Agents window (P4-034A): where it comes
/// from, what it is doing, its tool calls against the run's limit and the
/// Stop button. The agent here is scripted; the development bridge shows
/// the same card for an MCP client.
fn ai_external_agent(theme: &str) {
    use ide_ai::interop::AgentRequest;
    struct Scripted(std::collections::VecDeque<AgentRequest>);
    impl ide_ai::interop::ExternalAgent for Scripted {
        fn info(&self) -> ide_ai::interop::AdapterInfo {
            ide_ai::interop::AdapterInfo {
                id: "dogfood.bridge/external".into(),
                name: "Development bridge".into(),
            }
        }
        fn start(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn next_request(&mut self) -> Option<AgentRequest> {
            self.0.pop_front()
        }
        fn reply(&mut self, _: ide_ai::interop::AgentReply) {}
        fn cancel(&mut self) {}
    }
    let ws = example(theme, "rust").settings(&format!("theme = \"builtin.{theme}\"\n[ai]\n"));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let script = vec![
        AgentRequest::ToolCall {
            id: 1,
            tool: "sorite__project_info__v1".into(),
            args: serde_json::json!({}),
        },
        AgentRequest::ToolCall {
            id: 2,
            tool: "sorite__search_text__v1".into(),
            args: serde_json::json!({"query": "with_vat"}),
        },
        AgentRequest::ToolCall {
            id: 3,
            tool: "sorite__read_range__v1".into(),
            args: serde_json::json!({"path": "src/lib.rs", "start_line": 1, "end_line": 20}),
        },
        AgentRequest::Message("Checking how with_vat rounds".into()),
    ];
    h.state_mut()
        .ide
        .with_ai(|ai, ide| {
            let id = ai.register_external_agent(
                Box::new(Scripted(script.into())),
                "External agent (development bridge)",
            )?;
            ai.start_external_agent(ide, &id, "External agent through the development bridge")
        })
        .unwrap();
    wait_until(&mut h, "the agent's progress", |app| {
        app.agents
            .external
            .iter()
            .any(|r| r.current.as_deref() == Some("Checking how with_vat rounds"))
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/external-agent", theme);
}

/// The charter dialog for an agent's verification run (AG-013): the
/// agent asks to run one discovered test file with `tests.run`; the
/// dialog lists the tests, which the person can narrow.
fn ai_agent_tests(theme: &str) {
    use ide_core::contracts::wire::{CharterRequest, RootId};
    let url = stub_model("1. Run tests/test_prices.py\n2. Report which tests fail");
    let ws = example(theme, "python").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("shop/prices.py"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    wait_long(&mut h, "the discovered tests", |app| {
        app.ide
            .test_projects()
            .iter()
            .any(|p| p.scanned && p.tests > 0)
    });
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Check the price tests after my fix", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let project = h.state().ide.test_projects()[0].id.clone();
    let suite = h
        .state()
        .ide
        .test_nodes(&project)
        .into_iter()
        .find(|n| n.item.kind == ide_core::languages::testing::TestKind::Suite)
        .map(|n| n.item.id)
        .expect("a test file");
    let root = RootId(h.state().ide.roots()[0].id().0);
    let request = CharterRequest {
        roots: vec![root],
        configurations: Vec::new(),
        tests: vec![suite],
        classes: vec!["tests.run".into()],
        budgets: None,
        purpose: "Run the price tests to verify the fix you applied".into(),
    };
    h.state_mut()
        .ide
        .agent_request_charter(run, &request)
        .unwrap();
    h.state_mut().review_charter(run);
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agent-tests", theme);
}

/// A profiling request (AG-014): the agent asks to profile one chartered
/// profile configuration (`profile.capture`) and to inspect what it runs
/// (`artifacts.inspect`); the dialog lists both, each with its bound.
fn ai_agent_profile(theme: &str) {
    use ide_core::contracts::wire::{CharterRequest, RootId};
    use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
    let url = stub_model("1. Profile the price report for 20 s\n2. Read the hot spots");
    let ws = example(theme, "python").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("shop/prices.py"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let _ = h.state_mut().ide.request_projects();
    wait_long(
        &mut h,
        "the project",
        |app| matches!(app.ide.projects(), ide_core::ProjectsState::Ready(r) if !r.projects.is_empty()),
    );
    let ide_core::ProjectsState::Ready(report) = h.state().ide.projects() else {
        unreachable!()
    };
    let project = report.projects[0].id.clone();
    let mut config = RunConfiguration::new("prices", "Price report", RunKind::Profile);
    config.project = Some(project);
    config.module = Some("shop".into());
    h.state_mut()
        .ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Why is the price report slow?", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let root = RootId(h.state().ide.roots()[0].id().0);
    let request = CharterRequest {
        roots: vec![root],
        configurations: vec!["prices".into()],
        tests: Vec::new(),
        classes: vec!["profile.capture".into(), "artifacts.inspect".into()],
        budgets: None,
        purpose: "Profile the price report to find where the time goes".into(),
    };
    h.state_mut()
        .ide
        .agent_request_charter(run, &request)
        .unwrap();
    h.state_mut().review_charter(run);
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agent-profile", theme);
}

/// A proposed change set (AG-015): the agent's commit message and files
/// on its session card, waiting for Use in Commit; nothing is staged.
fn ai_agent_commit(theme: &str) {
    use ide_core::contracts::wire::{CharterRequest, RootId};
    let url = stub_model("1. Read the change to prices.py\n2. Propose a commit");
    let ws = example(theme, "python").settings(&ai_settings_for(theme, &url));
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Shop prices"]);
    let prices = ws.path("shop/prices.py");
    let text = std::fs::read_to_string(&prices).unwrap();
    std::fs::write(
        &prices,
        text.replacen(
            "\"\"\"Prices for the shop, in cents.\"\"\"",
            "\"\"\"Prices for the shop, in cents, VAT included.\"\"\"",
            1,
        ),
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &prices);
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    h.state_mut().ide.vcs_activate();
    wait_long(&mut h, "the change", |app| {
        app.ide.vcs_path_status(&prices).is_some()
    });
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Write a commit for my prices change", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let root = RootId(h.state().ide.roots()[0].id().0);
    let request = CharterRequest {
        roots: vec![root],
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: vec!["debug.observe".into()],
        budgets: None,
        purpose: "Read the change and propose a commit".into(),
    };
    let app = h.state_mut();
    app.ide.agent_request_charter(run, &request).unwrap();
    let draft = app.ide.agent_charter_request(run).unwrap().clone();
    app.ide.agent_approve_charter_request(run, draft).unwrap();
    let cx = app.ide.ai().agent_slot(run).unwrap().agent.tools.context();
    app.ide
        .agent_propose_commit(
            &cx,
            &["shop/prices.py".to_owned()],
            "Say that shop prices include VAT\n\nThe module docstring now states that prices are in cents with VAT included.",
        )
        .unwrap();
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agent-commit", theme);
}

/// A build an agent asked for (AG-020) on its session card: the command,
/// the build script that runs with it, and how often it may.
fn ai_agent_build(theme: &str) {
    use ide_core::contracts::wire::{CharterRequest, RootId};
    use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
    let url = stub_model("1. Apply the fix\n2. Build the program\n3. Debug it again");
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    std::fs::write(
        ws.path("build.rs"),
        "fn main() {\n    println!(\"cargo:rustc-env=PRICES=2026-12\");\n}\n",
    )
    .unwrap();
    std::fs::write(
        ws.path("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("build.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    wait_until(
        &mut h,
        "the project",
        |app| matches!(app.ide.projects(), ide_core::ProjectsState::Ready(r) if !r.projects.is_empty()),
    );
    let ide_core::ProjectsState::Ready(report) = h.state().ide.projects() else {
        unreachable!()
    };
    let project = &report.projects[0];
    let program = project
        .targets
        .iter()
        .find(|t| t.kind == ide_core::languages::provider::TargetKind::Binary)
        .unwrap()
        .name
        .clone();
    let mut config = RunConfiguration::new("shop", "Shop", RunKind::Launch);
    config.project = Some(project.id.clone());
    config.program = Some(format!("target/debug/{program}"));
    h.state_mut()
        .ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Fix the total and check it", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let app = h.state_mut();
    let request = CharterRequest {
        roots: vec![RootId(app.ide.roots()[0].id().0)],
        configurations: vec!["shop".into()],
        tests: Vec::new(),
        classes: vec!["build.run".into()],
        budgets: None,
        purpose: "Build the shop after your fix and debug it".into(),
    };
    app.ide.agent_request_charter(run, &request).unwrap();
    let draft = app.ide.agent_charter_request(run).unwrap().clone();
    app.ide.agent_approve_charter_request(run, draft).unwrap();
    let cx = app.ide.ai().agent_slot(run).unwrap().agent.tools.context();
    app.ide.agent_build_run(&cx, "shop").unwrap();
    wait_until(&mut h, "the approval", |app| {
        (app.agents.rows.iter())
            .filter_map(|r| r.session.as_ref())
            .any(|s| s.approvals.iter().any(|a| a.waiting))
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    h.get_by_label("Approve Build").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/ai/agent-build", theme);
}

/// A new conversation with its project files (AW-015), up to the picker.
fn run_files_picker(theme: &str) -> (Harness<'static, SoriteApp>, Workspace) {
    let url = stub_model("1. Read the price functions\n2. Propose the change");
    let ws = example(theme, "python").settings(&ai_settings_for(theme, &url));
    for (path, text) in [
        (
            "AGENTS.md",
            "# Working here\n\n- Prices are decimals, never floats.\n- Every change to a price needs a test.\n",
        ),
        (
            ".skills/price-tests/SKILL.md",
            "---\nname: price-tests\ndescription: How prices are tested here.\n---\n\nTest each currency, and zero.\n",
        ),
        (
            ".claude/agents/reviewer.md",
            "---\nname: reviewer\ndescription: Reviews a change.\ntools: Read\n---\n\nLook for missing tests first.\n",
        ),
    ] {
        std::fs::create_dir_all(ws.path(path).parent().unwrap()).unwrap();
        std::fs::write(ws.path(path), text).unwrap();
    }
    let mut h = launch_trusted(&ws);
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    let app = h.state_mut();
    app.open_contributed_tab(ide_core::ai_workbench::CONVERSATION_TAB, "new")
        .unwrap();
    app.conversations.draft.input = "Add a price in Swiss francs".into();
    app.conversations.draft.accept_unknown_cost = true;
    app.conversations.draft.writes = true;
    settle(&mut h);
    h.get_by_label("Project Files…").click();
    super::kit::wait_for_label(&mut h, "AGENTS.md, Instructions");
    // The dialog grows to its list first.
    settle(&mut h);
    h.get_by_label("AGENTS.md, Instructions").click();
    frames(&mut h, 2);
    h.get_by_label(".skills/price-tests/SKILL.md, Skill")
        .click();
    settle(&mut h);
    h.state_mut().toasts.clear();
    (h, ws)
}

fn ai_run_files(theme: &str) {
    let (mut h, _ws) = run_files_picker(theme);
    shoot(&mut h, "guides/ai/run-files", theme);
}

/// The review of the same run: nothing was sent yet.
fn ai_run_review(theme: &str) {
    let (mut h, _ws) = run_files_picker(theme);
    h.get_by_label("Use These Files").click();
    frames(&mut h, 2);
    h.get_by_label("Send").click();
    settle(&mut h);
    h.get_by_label("Review what this run sends");
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/run-review", theme);
}

/// A saved HTTP request (AG-017) on the agent's session card, waiting for
/// Approve Request: the destination, the masked token and the environment
/// are what the approval binds. Nothing has been sent.
fn ai_agent_http(theme: &str) {
    use ide_core::contracts::wire::{CharterRequest, RootId};
    let url = stub_model("1. Start the price service\n2. Ask it for the price of tea");
    let ws = example(theme, "python").settings(&ai_settings_for(theme, &url));
    std::fs::write(
        ws.path("prices.http"),
        "### Price of tea\nGET {{base}}/prices/tea?currency=EUR\nAccept: application/json\nAuthorization: Bearer {{token}}\n",
    )
    .unwrap();
    std::fs::write(
        ws.path("http-client.env.json"),
        r#"{"local": {"base": "http://127.0.0.1:8000"}}"#,
    )
    .unwrap();
    std::fs::write(
        ws.path("http-client.private.env.json"),
        r#"{"local": {"token": "dev-token-1234"}}"#,
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("prices.http"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    h.state_mut().ide.select_http_environment(Some("local"));
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showAgents", &ctx);
    frames(&mut h, 2);
    let (_, run) = h
        .state_mut()
        .ide
        .conversation_new_run("Check the price of tea from the service", false, true)
        .unwrap();
    wait_until(&mut h, "the plan", |app| {
        app.ide.ai().agent_runs().any(|(_, s)| {
            s.agent
                .run
                .as_ref()
                .is_some_and(|r| r.state().label() == "waiting for plan approval")
        })
    });
    let root = RootId(h.state().ide.roots()[0].id().0);
    let request = CharterRequest {
        roots: vec![root],
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: vec!["http.send".into()],
        budgets: None,
        purpose: "Ask the local price service for a price".into(),
    };
    let app = h.state_mut();
    app.ide.agent_request_charter(run, &request).unwrap();
    let draft = app.ide.agent_charter_request(run).unwrap().clone();
    app.ide.agent_approve_charter_request(run, draft).unwrap();
    let cx = app.ide.ai().agent_slot(run).unwrap().agent.tools.context();
    // The scene has no launched service; the card is what is shown.
    app.ide
        .agent_http_waive_launch_for_test(cx.agent_session().unwrap().session);
    app.ide
        .agent_http_send(&cx, "prices.http", "Price of tea")
        .unwrap();
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/agent-http", theme);
}

/// Find Context in Index (P4-033): the question's names looked up in the
/// symbol index, one suggestion added, and the preview listing every
/// shared item with its source and class.
fn ai_context(theme: &str) {
    let url = stub_model("`basket_total` sums the net prices, then calls `with_vat` once.");
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    wait_until(&mut h, "the symbol index", |app| {
        app.ide.indexing_status().is_some() && app.ide.indexing_idle()
    });
    h.state_mut().open_chat();
    frames(&mut h, 2);
    h.get_by_label("Message to AI").click();
    h.step();
    h.get_by_label("Message to AI")
        .type_text("Why does `basket_total` call with_vat before the discounted price?");
    h.step();
    h.get_by_label("Find Context in Index").click();
    wait_until(&mut h, "the suggestions", |app| {
        matches!(
            app.ide.ai().chat.suggestions,
            Some(ide_core::ai_retrieval::ContextSuggestions::Ready(_))
        )
    });
    settle(&mut h);
    shoot(&mut h, "guides/ai/context-suggestions", theme);
    h.state_mut()
        .ide
        .with_ai(|ai, ide| ai.add_suggestion(ide, 0))
        .unwrap();
    frames(&mut h, 2);
    h.get_by_label("Preview and Send…").click();
    wait_until(&mut h, "the preview", |app| {
        app.ide.ai().preview().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/ai/context-preview", theme);
}

/// Citation checks (P4-034): an answer citing a real function and file
/// and an invented one; the evidence the request shared above it.
fn ai_citations(theme: &str) {
    let url = stub_model(
        "`basket_total` (src/lib.rs:9) sums the net prices and calls `with_vat` once. Hypothesis: `apply_coupon` in src/coupons.rs:3 runs before it.",
    );
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    wait_until(&mut h, "the symbol index", |app| {
        app.ide.indexing_status().is_some() && app.ide.indexing_idle()
    });
    h.state_mut().open_chat();
    frames(&mut h, 2);
    h.get_by_label("Message to AI").click();
    h.step();
    h.get_by_label("Message to AI")
        .type_text("When is the discount applied relative to `basket_total`?");
    h.step();
    h.get_by_label("Find Context in Index").click();
    wait_until(&mut h, "the suggestions", |app| {
        matches!(
            app.ide.ai().chat.suggestions,
            Some(ide_core::ai_retrieval::ContextSuggestions::Ready(_))
        )
    });
    h.state_mut()
        .ide
        .with_ai(|ai, ide| ai.add_suggestion(ide, 0))
        .unwrap();
    frames(&mut h, 2);
    h.get_by_label("Preview and Send…").click();
    wait_until(&mut h, "the preview", |app| {
        app.ide.ai().preview().is_some()
    });
    frames(&mut h, 4);
    h.get_by_label("Send").click();
    wait_until(&mut h, "the checked answer", |app| {
        app.ide.ai().chat.status == "Done"
            && app
                .ide
                .ai()
                .chat
                .citations
                .as_ref()
                .is_some_and(|c| !c.pending())
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/citations", theme);
}

/// Chat mode in a conversation tab (AW-009): a question about the open
/// file, previewed and sent, and the answer with its file link.
fn ai_chat(theme: &str) {
    let url = stub_model(
        "`with_vat` multiplies the net price by 12 / 10, a 20% rate. `adds_vat` in src/lib.rs checks it: 1000 becomes 1200.",
    );
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    h.state_mut().open_chat();
    frames(&mut h, 2);
    h.get_by_label("Message to AI").click();
    h.step();
    h.get_by_label("Message to AI")
        .type_text("Where does the VAT rate come from?");
    h.step();
    h.get_by_label("Preview and Send…").click();
    wait_until(&mut h, "the preview", |app| {
        app.ide.ai().preview().is_some()
    });
    frames(&mut h, 4);
    h.get_by_label("Send").click();
    wait_until(&mut h, "the answer", |app| {
        app.ide.ai().chat.status == "Done"
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/chat", theme);
}

/// References to Sorite results in an answer (AW-011): under the
/// conversation, each with its provenance icon and label, opening the
/// comparison of a changed file or the Inspections tab.
fn ai_references(theme: &str) {
    let url = stub_model(
        "The rate is set in `with_vat`, and your edit in `change:src/lib.rs` moves it to 21%. The Inspections tab (`view:inspections`) lists what the last analysis found.",
    );
    let ws = example(theme, "rust").settings(&ai_settings_for(theme, &url));
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Shop"]);
    let lib = ws.path("src/lib.rs");
    let text = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, text.replacen("12 / 10", "121 / 100", 1)).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &lib);
    h.state_mut().ide.set_workspace_sharing(true).unwrap();
    h.state_mut().ide.vcs_activate();
    wait_long(&mut h, "the change", |app| {
        app.ide.vcs_path_status(&lib).is_some()
    });
    h.state_mut().open_chat();
    frames(&mut h, 2);
    h.get_by_label("Message to AI").click();
    h.step();
    h.get_by_label("Message to AI")
        .type_text("What did my change do to the VAT rate?");
    h.step();
    h.get_by_label("Preview and Send…").click();
    wait_until(&mut h, "the preview", |app| {
        app.ide.ai().preview().is_some()
    });
    frames(&mut h, 4);
    h.get_by_label("Send").click();
    wait_until(&mut h, "the answer", |app| {
        app.ide.ai().chat.status == "Done"
    });
    settle(&mut h);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/references", theme);
}

/// The Sessions window with a few saved conversations (AW-007). The
/// provider is a local endpoint nothing listens on: listing conversations
/// sends nothing.
fn ai_sessions(theme: &str) {
    let (mut h, _ws) = sessions(theme);
    shoot(&mut h, "guides/ai/sessions", theme);
}

/// A message that could not be saved stays, and Sessions says so
/// (AW-013): the conversation's folder is replaced by a file.
fn ai_unsaved(theme: &str) {
    let (mut h, ws) = sessions(theme);
    let id = h.state().ide.conversation_list(false, true)[0].id.clone();
    let folder = ws.config.join("conversations").join(id.as_str());
    wait_until(&mut h, "the conversation on disk", |_| folder.is_dir());
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "in the way").unwrap();
    let ide = &mut h.state_mut().ide;
    let kind = ide_core::conversation_store::TurnKind::Prompt;
    ide.conversation_append(&id, kind, "Which test covers it?")
        .unwrap();
    wait_until(&mut h, "the failure", |app| {
        !app.ide.conversations_unsaved().is_empty()
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/ai/unsaved", theme);
}

fn sessions(theme: &str) -> (Harness<'static, SoriteApp>, Workspace) {
    use ide_core::conversation_store::TurnKind;
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\n"
    ));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showSessions", &ctx);
    frames(&mut h, 2);
    for (title, answer) in [
        (
            "Explain the basket total",
            "It sums the prices and adds VAT.",
        ),
        ("Release notes for 0.2", "Three changes since 0.1."),
        ("Why does the VAT test fail?", "The rate changed to 20%."),
    ] {
        let ide = &mut h.state_mut().ide;
        let id = ide.conversation_start(title).unwrap();
        ide.conversation_append(&id, TurnKind::Prompt, title)
            .unwrap();
        ide.conversation_append(&id, TurnKind::Answer, answer)
            .unwrap();
    }
    frames(&mut h, 4);
    h.state_mut().toasts.clear();
    (h, ws)
}

/// A conversation tab with an answer that names a file of the example
/// (AW-008). Nothing is sent: the turns come from the store.
fn ai_conversation(theme: &str) {
    use ide_core::conversation_store::TurnKind;
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
    ));
    let mut h = launch_trusted(&ws);
    let ctx = h.ctx.clone();
    h.state_mut().run_command("sorite.ai.showSessions", &ctx);
    frames(&mut h, 2);
    let id = {
        let ide = &mut h.state_mut().ide;
        let id = ide
            .conversation_start("Why does the VAT test fail?")
            .unwrap();
        ide.conversation_append(
            &id,
            TurnKind::Answer,
            "`with_vat` in src/lib.rs multiplies by 12 / 10, so prices get 20% VAT. The test `adds_vat` expects 1200 for 1000, which matches; check that nothing else changed the rate.",
        )
        .unwrap();
        ide.conversation_append(&id, TurnKind::Prompt, "Which tests cover the basket total?")
            .unwrap();
        ide.conversation_append(
            &id,
            TurnKind::Answer,
            "`totals_a_basket` in src/lib.rs: two prices, 500 and 250, expecting 900 with VAT.",
        )
        .unwrap();
        id
    };
    h.state_mut()
        .open_contributed_tab(ide_core::ai_workbench::CONVERSATION_TAB, id.as_str())
        .unwrap();
    frames(&mut h, 4);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/ai/conversation", theme);
}

fn notifications_view(theme: &str) {
    tool_window(theme, "notifications", "guides/notifications/notifications");
}

fn resources_view(theme: &str) {
    tool_window(
        theme,
        "resources",
        "guides/profiling-and-resources/resources",
    );
}

/// A program of the person's own over time: it takes more memory in steps
/// and works a little in between.
fn program_over_time(theme: &str) {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{EnvOverride, TaskCommand, TaskConfig};
    let ws = example(theme, "python");
    std::fs::write(
        ws.path("import_orders.py"),
        "import time\n\n\
         orders = []\n\
         for batch in range(40):\n    \
             orders.extend({\"id\": n, \"price\": n * 3} for n in range(20_000))\n    \
             sum(o[\"price\"] for o in orders)\n    \
             time.sleep(0.25)\n\
         time.sleep(60)\n",
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("import_orders.py"));
    let mut config = TaskConfig::custom("Import orders", TaskAction::Run, "python3");
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec!["import_orders.py".into()];
    }
    config.env = vec![
        EnvOverride {
            name: "ORDERS_FILE".into(),
            value: "orders.csv".into(),
            secret: false,
        },
        EnvOverride {
            name: "SHOP_TOKEN".into(),
            value: "not-shown".into(),
            secret: true,
        },
    ];
    let ide = &mut h.state_mut().ide;
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    h.state_mut().show_view("resources");
    for samples in 1..=24 {
        wait_long(&mut h, "samples of the program", |app| {
            (app.ide.program_histories().first()).is_some_and(|p| p.points().len() >= samples)
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        h.state_mut().ide.refresh_resources();
    }
    settle(&mut h);
    shoot(&mut h, "guides/profiling-and-resources/program", theme);
    h.get_by_label("How Import orders was started").click();
    settle(&mut h);
    shoot(
        &mut h,
        "guides/profiling-and-resources/program-start",
        theme,
    );
    h.state_mut().ide.cancel_task(run);
}

/// A running Java program recorded without restarting it.
fn record_running(theme: &str) {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    let ws = example(theme, "java");
    std::fs::write(
        ws.path("ImportOrders.java"),
        "import java.util.*;\n\n\
         public class ImportOrders {\n  \
           static double price(int[] basket) {\n    \
             double sum = 0;\n    \
             for (int n : basket) sum += Math.sqrt(n) * 1.2;\n    \
             return sum;\n  \
           }\n\n  \
           static int[] read(Random orders) {\n    \
             return orders.ints(20_000, 1, 500).toArray();\n  \
           }\n\n  \
           public static void main(String[] args) {\n    \
             Random orders = new Random(7);\n    \
             double total = 0;\n    \
             while (total >= 0) {\n      \
               int[] basket = read(orders);\n      \
               for (int i = 0; i < 10; i++) total += price(basket);\n    \
             }\n  \
           }\n\
         }\n",
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("ImportOrders.java"));
    let mut config = TaskConfig::custom("Import orders", TaskAction::Run, "java");
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec!["ImportOrders.java".into()];
    }
    let ide = &mut h.state_mut().ide;
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    h.state_mut().show_view("resources");
    for samples in 1..=12 {
        wait_long(&mut h, "samples of the program", |app| {
            (app.ide.program_histories().first()).is_some_and(|p| p.points().len() >= samples)
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        h.state_mut().ide.refresh_resources();
    }
    settle(&mut h);
    shoot(&mut h, "guides/profiling-and-resources/record", theme);
    let record = h.get_all_by_label_contains("Record CPU of java").next();
    record.unwrap().click();
    let program = ide_core::program_history::ProgramId::Task(run);
    wait_long(&mut h, "the recording", |app| {
        (app.ide.recording_of(program)).is_some_and(|id| app.ide.profile_records(id))
    });
    for _ in 0..5 {
        settle(&mut h);
        h.state_mut().ide.refresh_resources();
    }
    settle(&mut h);
    h.get_by_label("Stop recording Import orders").click();
    wait_long(&mut h, "the profile", |app| app.profiler.selected.is_some());
    settle(&mut h);
    shoot(&mut h, "guides/profiling-and-resources/recorded", theme);
    h.state_mut().ide.cancel_task(run);
}

fn dependencies_view(theme: &str) {
    // The .NET example: a test project with three NuGet packages.
    tool_window_expanded(
        theme,
        "dotnet",
        "Shop.Tests/PricesTests.cs",
        "dependencies",
        Some("Shop.Tests"),
        "guides/dependencies/dependencies",
    );
}

/// A web project whose packages npm was really asked about: what is newer
/// and the advisories are the registry's answers of the day.
fn dependency_lens(theme: &str) {
    use ide_core::languages::packages::PackageRequest;
    use ide_core::package_ops::{PackageConsent, PackageRunState};
    let ws = themed(theme).file(
        "package.json",
        "{\n  \"name\": \"shop-web\",\n  \"version\": \"1.0.0\",\n  \"private\": true,\n  \"dependencies\": {\n    \"express\": \"^4.17.1\",\n    \"lodash\": \"4.17.15\",\n    \"zod\": \"^3.22.0\"\n  },\n  \"devDependencies\": {\n    \"typescript\": \"~5.4.5\"\n  }\n}\n",
    );
    let locked = std::process::Command::new("npm")
        .args(["install", "--package-lock-only", "--ignore-scripts"])
        .current_dir(&ws.root)
        .output()
        .unwrap();
    assert!(locked.status.success());
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .ide
        .set_extension_enabled("sorite.dependency-version-lens", true)
        .unwrap();
    open_file(&mut h, &ws.path("package.json"));
    let doc = h.state().active().unwrap();
    caret_on(&mut h, 7, "lodash");
    wait_until(&mut h, "the versions", |app| {
        !app.ide.requirements_on(doc, 6..7).is_empty()
    });
    let project = h.state().ide.manifest_project(doc).unwrap();
    for request in [PackageRequest::Outdated, PackageRequest::Audit] {
        let ide = &mut h.state_mut().ide;
        let plan = ide.plan_package_operation(&project, request).unwrap();
        let consent = PackageConsent {
            network: true,
            code: true,
        };
        ide.run_package_operation(plan.id, consent).unwrap();
        wait_long(&mut h, "the registry's answer", |app| {
            app.dependencies
                .runs
                .iter()
                .all(|r| r.state != PackageRunState::Running)
                && app
                    .ide
                    .requirements_on(doc, 6..7)
                    .iter()
                    .any(|k| k.asked.is_some())
        });
    }
    wait_long(&mut h, "the audit", |app| {
        app.ide.requirements_on(doc, 6..7)[0].audited.is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/dependencies/version-lens", theme);
    command(&mut h, "dependencies.atCaret");
    settle(&mut h);
    shoot(&mut h, "guides/dependencies/version-lens-popup", theme);
}

/// The Rust example as a small Git repository: three commits on main and
/// a merged branch, so history, blame and diffs have something to show.
fn shop_repo(theme: &str) -> Workspace {
    let ws = example(theme, "rust").file(".gitignore", "/target\n");
    let lib = ws.path("src/lib.rs");
    let full = std::fs::read_to_string(&lib).unwrap();
    // A committed lock file, as a real Rust project has.
    let ok = std::process::Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&ws.root)
        .status()
        .expect("cargo")
        .success();
    assert!(ok, "cargo generate-lockfile");
    git(&ws.root, &["init", "-q"]);
    std::fs::write(&lib, full.replace("net * 12 / 10", "net * 11 / 10")).unwrap();
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with 10% VAT"]);
    std::fs::write(&lib, &full).unwrap();
    git(&ws.root, &["commit", "-qam", "Raise VAT to 20%"]);
    git(&ws.root, &["switch", "-qc", "readme"]);
    std::fs::write(ws.path("README.md"), "# Shop\n\nPrices for the shop.\n").unwrap();
    git(&ws.root, &["add", "README.md"]);
    git(&ws.root, &["commit", "-qm", "Add a README"]);
    git(&ws.root, &["switch", "-q", "main"]);
    std::fs::write(
        &lib,
        full.replace(
            "/// The total of a basket",
            "/// The total of a basket of prices",
        ),
    )
    .unwrap();
    git(&ws.root, &["commit", "-qam", "Say what a basket holds"]);
    git(&ws.root, &["merge", "-q", "--no-edit", "--no-ff", "readme"]);
    ws
}

fn settle(h: &mut Harness<'static, SoriteApp>) {
    for _ in 0..25 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    h.state_mut().toasts.clear();
}

/// The repository's history with its graph.
fn vcs_history(theme: &str) {
    let ws = shop_repo(theme);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, "vcs.history");
    settle(&mut h);
    shoot(&mut h, "guides/version-control/history", theme);
}

/// Line annotations (blame) on the library.
fn vcs_blame(theme: &str) {
    let ws = shop_repo(theme);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, "vcs.annotate");
    settle(&mut h);
    shoot(&mut h, "guides/version-control/blame", theme);
}

/// Git Lens: who changed the caret's line, and its popup.
fn vcs_lens(theme: &str) {
    let ws = shop_repo(theme);
    let mut h = launch_trusted(&ws);
    h.state_mut()
        .ide
        .set_extension_enabled("sorite.git-lens", true)
        .unwrap();
    open_file(&mut h, &ws.path("src/lib.rs"));
    let doc = h.state().active().unwrap();
    let at = {
        let app = h.state_mut();
        let text = app.ide.document(doc).unwrap().text.text();
        let at = text[..text.find("net * 12").unwrap()].chars().count();
        app.ide
            .set_selection(doc, ide_core::text::Selection::caret(at));
        app.views.entry(doc).or_default().request_focus = true;
        at
    };
    wait_until(&mut h, "the last change", |app| {
        let line = app.ide.document(doc).unwrap().text.char_to_line(at);
        app.ide.last_change(doc, line).is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/version-control/line-change", theme);
    command(&mut h, "vcs.lineChange");
    settle(&mut h);
    shoot(&mut h, "guides/version-control/line-change-popup", theme);
}

/// An uncommitted change opened as a diff.
fn vcs_diff(theme: &str) {
    let ws = shop_repo(theme);
    let lib = ws.path("src/lib.rs");
    std::fs::write(
        &lib,
        std::fs::read_to_string(&lib)
            .unwrap()
            .replace("net * 12 / 10", "net * 6 / 5"),
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &lib);
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the change", |app| {
        !app.ide
            .vcs_changes("git", app.ide.workspace().unwrap().root())
            .is_empty()
    });
    command(&mut h, "vcs.openChanges");
    settle(&mut h);
    shoot(&mut h, "guides/version-control/diff", theme);
}

/// The run configuration editor.
fn run_configurations(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    command(&mut h, ids::EDIT_CONFIGURATIONS);
    frames(&mut h, 3);
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 3);
    // Start from what the Rust module found: the shop binary.
    h.get_by_label("From Your Projects").click();
    frames(&mut h, 3);
    h.get_all_by_label_contains("·  Launch")
        .next()
        .unwrap()
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/debugging/run-configurations", theme);
}

/// A page of the project's development server, to debug in a browser.
fn web_page(theme: &str) {
    use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
    let ws = example(theme, "typescript");
    let mut h = launch_trusted(&ws);
    wait_until(&mut h, "the project", |app| {
        matches!(app.ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    let ide = &mut h.state_mut().ide;
    let ide_core::ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let mut page = RunConfiguration::new("shop-page", "Shop page", RunKind::Page);
    page.project = Some(report.projects[0].id.clone());
    page.browser = Some("http://localhost:5173/".into());
    ide.save_run_configuration(page, Scope::Private, None)
        .unwrap();
    ide.select_run_configuration("shop-page").unwrap();
    command(&mut h, ids::EDIT_CONFIGURATIONS);
    frames(&mut h, 3);
    h.get_by_label("What Run starts").click();
    settle(&mut h);
    h.get_by_label("What Debug starts").click();
    settle(&mut h);
    shoot(&mut h, "guides/debugging/web-page", theme);
}

/// How a configuration builds and where its program runs: the form's
/// settings, and a program that asks for something in a terminal.
fn run_settings(theme: &str) {
    use ide_core::run_sessions::RunMode;
    use ide_core::runconfig::{Console, RunConfiguration, RunKind, Scope};
    let ws = example(theme, "rust");
    let main = ws.path("src/main.rs");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &main);
    wait_until(&mut h, "the project", |app| {
        matches!(app.ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    command(&mut h, ids::EDIT_CONFIGURATIONS);
    frames(&mut h, 3);
    h.get_by_label("Add Configuration").click();
    frames(&mut h, 3);
    h.get_by_label("From Your Projects").click();
    frames(&mut h, 3);
    h.get_all_by_label_contains("·  Launch")
        .next()
        .unwrap()
        .click();
    frames(&mut h, 3);
    if let Some(crate::app::Dialog::RunConfigurations(editor)) = &mut h.state_mut().dialog {
        let draft = editor.draft.as_mut().unwrap();
        draft.build_configuration = "release".into();
        draft.console = Console::Terminal;
    }
    frames(&mut h, 3);
    h.get_by_label("Open in browser").scroll_to_me();
    settle(&mut h);
    shoot(&mut h, "guides/tasks/run-settings", theme);
    h.state_mut().dialog = None;

    let python = example(theme, "python");
    std::fs::write(
        python.path("ask.py"),
        "from shop.prices import Item, basket_total\n\n\
         name = input(\"Customer: \")\n\
         count = int(input(\"Boxes of tea: \"))\n\
         total = basket_total([Item(\"tea\", 1250)] * count)\n\
         print(f\"{name} pays {total / 100:.2f}\")\n",
    )
    .unwrap();
    let mut h = launch_trusted(&python);
    open_file(&mut h, &python.path("ask.py"));
    let mut config = RunConfiguration::new("ask", "Take an order", RunKind::Custom);
    config.program = Some("python3".into());
    config.args = vec!["ask.py".into()];
    config.console = Console::Terminal;
    let ide = &mut h.state_mut().ide;
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    ide.select_run_configuration("ask").unwrap();
    ide.start_run_configuration("ask", RunMode::Run).unwrap();
    let shows = |h: &mut Harness<'static, SoriteApp>, text: &'static str| {
        wait_until(h, text, move |app| {
            app.ide
                .terminals()
                .first()
                .and_then(|(t, _)| app.ide.terminal(*t))
                .is_some_and(|t| t.contents().contains(text))
        });
    };
    for (question, answer) in [("Customer:", "Ada\r"), ("Boxes of tea:", "3\r")] {
        shows(&mut h, question);
        let id = h.state().ide.terminals()[0].0;
        let terminal = h.state().ide.terminal(id).unwrap();
        terminal.write(answer.as_bytes()).unwrap();
    }
    shows(&mut h, "Ada pays");
    settle(&mut h);
    shoot(&mut h, "guides/tasks/run-in-terminal", theme);
}

/// A run configuration with two steps before it: its notification card
/// lists the plan while the steps run (AW-003).
fn run_plan(theme: &str) {
    use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/main.rs"));
    let cargo = |id: &str, name: &str, args: &[&str]| {
        let mut c = RunConfiguration::new(id, name, RunKind::Custom);
        c.program = Some("cargo".into());
        c.args = args.iter().map(|a| (*a).to_owned()).collect();
        c
    };
    let mut shop = cargo("shop", "Shop", &["run", "--quiet"]);
    shop.before = vec!["check".into(), "test".into()];
    for c in [
        cargo("check", "cargo check", &["check"]),
        cargo("test", "cargo test", &["test", "--quiet"]),
        shop,
    ] {
        h.state_mut()
            .ide
            .save_run_configuration(c, Scope::Private, None)
            .unwrap();
    }
    h.state_mut().ide.dismiss_all_notifications();
    h.state_mut()
        .ide
        .start_run_configuration("shop", ide_core::run_sessions::RunMode::Run)
        .unwrap();
    h.state_mut().show_view("notifications");
    // The moment the first step is done and the second runs.
    wait_long(&mut h, "cargo check to finish", |app| {
        app.notifications.running().any(|e| {
            e.item.progress.as_ref().is_some_and(|p| {
                p.steps.first().is_some_and(|s| s.state == StepState::Done)
                    && p.steps
                        .get(1)
                        .is_some_and(|s| s.state == StepState::Running)
            })
        })
    });
    frames(&mut h, 4);
    h.state_mut().toasts.clear();
    shoot(&mut h, "guides/notifications/plan", theme);
}

/// The Problems entry of the left bar with its badge, Problems open.
fn problems_badge(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    wait_long(&mut h, "the Problems badge", |app| {
        app.badges.get("problems").is_some()
    });
    command(&mut h, ids::TOGGLE_PROBLEMS);
    settle(&mut h);
    shoot(&mut h, "guides/search-and-problems/problems-badge", theme);
}

/// Invalidate Caches asking first (P4-003): the workspace has an index
/// store, so the application menu offers the action.
fn invalidate_caches(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().ide.request_index_store();
    wait_until(&mut h, "the index store", |app| {
        app.ide.index_store().is_some()
    });
    command(&mut h, "app.invalidateCaches");
    settle(&mut h);
    shoot(
        &mut h,
        "getting-started/troubleshooting/invalidate-caches",
        theme,
    );
}

/// The text Create Problem Report opens (P4-040).
fn problem_report(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    command(&mut h, "app.createProblemReport");
    settle(&mut h);
    shoot(
        &mut h,
        "getting-started/troubleshooting/problem-report",
        theme,
    );
}

/// Find in Files with the text index on (P4-005): the note under the
/// result count says how many files the index ruled out.
fn text_index(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_until(&mut h, "the text index", |app| app.ide.indexing_idle());
    command(&mut h, ids::FIND_IN_FILES);
    frames(&mut h, 2);
    h.event(egui::Event::Text("basket".into()));
    h.key_press(Key::Enter);
    // The example's files were just written: the index trusts them once
    // their bytes are confirmed after a 2 s window (and the language
    // server's build output may keep it busy a moment). Search again, as
    // Search Again would, until the index has ruled files out.
    let query = ide_core::search::SearchQuery {
        pattern: "basket".into(),
        ..Default::default()
    };
    for attempt in 0.. {
        wait_until(&mut h, "the results", |app| {
            matches!(
                app.ide.search_state(),
                ide_core::search::SearchState::Done(_)
            )
        });
        if matches!(
            h.state().ide.search_state(),
            ide_core::search::SearchState::Done(r) if r.files_skipped > 0
        ) && h.state().ide.indexing_idle()
        {
            break;
        }
        assert!(attempt < 40, "the index never ruled a file out");
        std::thread::sleep(std::time::Duration::from_millis(250));
        frames(&mut h, 1);
        h.state_mut()
            .ide
            .search_workspace(&query, Default::default())
            .unwrap();
    }
    frames(&mut h, 4);
    shoot(&mut h, "guides/search-and-problems/text-index", theme);
}

/// The Classes category of Search Everywhere answering from the symbol
/// index (P4-006) in a folder that is not trusted, so no language server
/// runs: every row is labelled approximate.
fn symbol_index(theme: &str) {
    let ws = themed(theme);
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/docs-workspaces");
    for name in ["dotnet", "java", "python", "typescript"] {
        copy_dir(&examples.join(name), &ws.root.join(name));
    }
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    frames(&mut h, 2);
    wait_until(&mut h, "the symbol index", |app| {
        app.ide.indexing_status().is_some() && app.ide.indexing_idle()
    });
    command(&mut h, ids::COMMAND_PALETTE);
    frames(&mut h, 2);
    // Actions, Symbols, Classes.
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    frames(&mut h, 1);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    frames(&mut h, 1);
    h.event(egui::Event::Text("Item".into()));
    wait_until(&mut h, "the symbol index's answer", |app| {
        app.ide
            .workspace_symbols()
            .is_some_and(|s| s.query == "Item" && !s.index_pending && !s.items.is_empty())
    });
    frames(&mut h, 4);
    shoot(&mut h, "guides/toolbar/symbol-index", theme);
}

/// Power Save Mode on (P4-004): the application menu's check item and
/// the status bar item.
fn power_save(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, ids::TOGGLE_POWER_SAVE);
    settle(&mut h);
    h.get_all_by_label("Application Menu")
        .next()
        .unwrap()
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/indexing/power-save", theme);
}

/// Local History after two saves.
fn local_history(theme: &str) {
    let ws = example(theme, "rust");
    let lib = ws.path("src/lib.rs");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &lib);
    // Local History is off for a new folder; switch it on as a user would.
    command(&mut h, "view.toggleHistory");
    frames(&mut h, 3);
    h.get_by_label("Keep local copies for project").click();
    frames(&mut h, 3);
    open_file(&mut h, &lib);
    for edit in ["// Prices in cents.", "// All prices in cents."] {
        // The empty second line.
        h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
        h.key_press(Key::ArrowDown);
        h.event(egui::Event::Text(format!("{edit}\n")));
        frames(&mut h, 2);
        command(&mut h, ids::SAVE);
        frames(&mut h, 4);
    }
    settle(&mut h);
    shoot(&mut h, "guides/local-history/local-history", theme);
}

/// A page of the Settings dialog, chosen by its category title.
fn settings_page(theme: &str, category: &str, page: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    command(&mut h, ide_workbench::model::toolbar::SETTINGS);
    frames(&mut h, 3);
    h.get_by_label(category).click();
    settle(&mut h);
    shoot(&mut h, page, theme);
}

fn appearance(theme: &str) {
    settings_page(theme, "Appearance", "guides/editor-appearance/appearance");
}

fn keyboard(theme: &str) {
    settings_page(theme, "Keymap", "guides/keyboard/keymap");
}

/// The HTTP Requests window: a request from an `.http` file sent to a
/// small loopback service, with its response.
fn http_client(theme: &str) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        let body =
            r#"{"items":[{"name":"tea","net":1250},{"name":"biscuits","net":2034}],"total":3940}"#;
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    let ws = example(theme, "rust").file(
        "api.http",
        &format!(
            "### Basket total\nGET http://127.0.0.1:{port}/basket/total\nAccept: application/json\n"
        ),
    );
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("api.http"));
    h.state_mut().show_view("http");
    wait_until(&mut h, "the file's requests", |app| {
        app.http
            .file
            .as_ref()
            .is_some_and(|(_, f)| f.requests.len() == 1)
    });
    frames(&mut h, 3);
    h.get_by_label_contains("Preview Basket total").click();
    frames(&mut h, 3);
    h.get_by_label("Send").click();
    wait_until(&mut h, "the response", |app| {
        app.ide
            .http_history()
            .last()
            .is_some_and(|e| e.state == ide_core::http_client::HttpState::Done)
    });
    settle(&mut h);
    shoot(&mut h, "guides/http-client/response", theme);
}

/// A saved PostgreSQL execution plan inspected as an artifact.
fn sql_plan(theme: &str) {
    use ide_core::artifacts::DocumentView;
    let ws = example(theme, "sql");
    let plan =
        ide_core::workspace::canonicalize(&ws.path("plans/recent-orders.plan.json")).unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    h.state_mut().inspect_artifact_path(&plan);
    let id = match h.state().shell.active_tab() {
        Some(ide_workbench::model::shell::TabKey::Artifact(id)) => id,
        other => panic!("the plan's tab is active: {other:?}"),
    };
    wait_until(&mut h, "the plan", |app| {
        let page = app.artifact_tabs.pages.get(id);
        let entry = app.ide.artifact(id);
        matches!(
            (page.and_then(|p| p.document.clone()), entry),
            (Some(key), Some(e)) if matches!(e.document(&key), Some(DocumentView::Ready(_)))
        )
    });
    settle(&mut h);
    shoot(&mut h, "languages/sql/plan", theme);
}

/// Three carets made with Ctrl+Alt+Down, typing at once.
fn multi_caret(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 2, "let");
    h.key_press(Key::End);
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::ALT), Key::ArrowDown);
    }
    h.key_press(Key::End);
    h.event(egui::Event::Text(" // in cents".into()));
    settle(&mut h);
    shoot(&mut h, "guides/editor/multi-caret", theme);
}

/// The bundled Rainbow Brackets and Rainbow Indents extensions, switched on.
fn rainbow(theme: &str) {
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.rainbow-brackets\", \"sorite.rainbow-indents\"]\n"
    ));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 26, "assert_eq");
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/rainbow", theme);
}

/// Rainbow Indents with the block around the caret and mixed blanks: a
/// function whose text stands at the margin, with the caret on its first line.
fn indents(theme: &str) {
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.rainbow-indents\"]\n\
         [extensions.\"sorite.rainbow-indents\".settings]\nactive_scope = true\nmixed = true\n"
    ));
    std::fs::write(
        ws.path("src/receipt.rs"),
        "\
//! Receipts as plain text.

pub struct Line {
    pub name: String,
    pub cents: u32,
}

/// The receipt for `lines`, with the shop's greeting above them.
pub fn receipt(lines: &[Line]) -> String {
    let mut text = String::from(
        \"
THE CORNER SHOP
---------------
\",
    );
    for line in lines {
        if line.cents > 0 {
            text.push_str(&line.name);
\t\t\ttext.push('\\n');
        } else {
            text.push_str(\"(free)\\n\");
        }
    }
    text
}
",
    )
    .unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/receipt.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 9, "pub fn");
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/indents", theme);
}

/// A shop with words left for later in three languages, its window open.
fn todo_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\n\
         [extensions.\"sorite.todo-highlights\".settings]\nnotes = \"NOTE\"\n"
    ));
    std::fs::create_dir_all(ws.path("scripts")).unwrap();
    for (name, text) in [
        (
            "src/receipt.rs",
            "\
//! Receipts as plain text.

pub struct Line {
    pub name: String,
    pub cents: u32,
}

/// The receipt for `lines`.
pub fn receipt(lines: &[Line]) -> String {
    let mut text = String::from(\"TODO list of the shop\\n\"); // TODO(sam): print the date
    for line in lines {
        // FIXME: long names push the price off the paper
        text.push_str(&line.name);
        text.push_str(&format!(\" {}\\n\", line.cents)); // HACK: cents, not euros
    }
    /* NOTE: the printer adds the last line break */
    text
}
",
        ),
        (
            "scripts/prices.py",
            "\"\"\"Load the price list.\"\"\"\n\nURL = \"https://example.com/prices#TODO\"  # TODO: read from the settings\n\n\ndef load(path):\n    # FIXME: an empty file ends the script\n    return open(path).read()\n",
        ),
        (
            "opening-hours.yaml",
            "monday: closed\nsunday: 10-16  # TODO(ana): ask about holidays\n",
        ),
        ("ideas.txt", "TODO a second till\n"),
    ] {
        std::fs::write(ws.path(name), text).unwrap();
    }
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/receipt.rs"));
    wait_for_server(&mut h);
    command(&mut h, ide_core::markers::SHOW);
    wait_until(&mut h, "the markers", |app| {
        app.ide.markers().markers.len() >= 8
    });
    settle(&mut h);
    (ws, h)
}

/// The TODO Explorer beside the marks in the editor.
fn todo_explorer(theme: &str) {
    let (_ws, mut h) = todo_shop(theme);
    shoot(&mut h, "guides/todo-explorer/window", theme);
}

/// Grouped by word, with what a marker's menu offers.
fn todo_menu(theme: &str) {
    let (_ws, mut h) = todo_shop(theme);
    h.state_mut().markers.by = ide_workbench::model::markers::GroupBy::Word;
    settle(&mut h);
    h.get_by_label_contains("HACK cents").click_secondary();
    settle(&mut h);
    shoot(&mut h, "guides/todo-explorer/menu", theme);
}

/// The description of a tea shop's API, its code, and an older version of
/// it.
fn api_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = Workspace::new().settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.openapi\"]\n"
    ));
    let api = r#"openapi: 3.1.0
info:
  title: Leaf and Pot
  version: 2.0.0
  description: Orders and teas of the shop.
servers:
  - url: https://api.leafandpot.example/v2
    description: Live
  - url: http://127.0.0.1:8000
    description: On this computer
tags:
  - name: Orders
  - name: Teas
security:
  - token: [orders]
paths:
  /orders:
    get:
      tags: [Orders]
      summary: The orders of a day
      operationId: listOrders
      parameters:
        - {name: day, in: query, required: true, schema: {type: string, format: date}}
        - {name: limit, in: query, schema: {type: integer, maximum: 100, default: 20}}
      responses:
        '200':
          description: Newest first.
          content:
            application/json:
              schema: {type: array, items: {$ref: '#/components/schemas/Order'}}
    post:
      tags: [Orders]
      summary: Place an order
      operationId: placeOrder
      requestBody:
        required: true
        content:
          application/json:
            schema: {$ref: '#/components/schemas/Order'}
      responses:
        '201': {description: The order was placed.}
        '409': {description: Something is sold out.}
  /orders/{id}:
    get:
      tags: [Orders]
      summary: One order
      operationId: getOrder
      parameters:
        - $ref: '#/components/parameters/OrderId'
      responses:
        '200':
          description: The order.
          content:
            application/json:
              schema: {$ref: '#/components/schemas/Order'}
        '404': {description: There is no such order.}
  /teas:
    get:
      tags: [Teas]
      summary: Every tea that is for sale
      operationId: listTeas
      security: []
      responses:
        '200':
          description: The teas.
          content:
            application/json:
              schema: {type: array, items: {$ref: '#/components/schemas/Tea'}}
components:
  securitySchemes:
    token: {type: http, scheme: bearer}
  parameters:
    OrderId:
      name: id
      in: path
      required: true
      description: The number on the receipt.
      schema: {type: integer}
  schemas:
    Order:
      type: object
      required: [customer, lines]
      properties:
        id: {type: integer, readOnly: true}
        customer: {type: string, description: Who it is sent to.}
        state: {type: string, enum: [open, paid, sent]}
        lines:
          type: array
          items: {$ref: '#/components/schemas/Line'}
    Line:
      type: object
      required: [tea, count]
      properties:
        tea: {$ref: '#/components/schemas/Tea'}
        count: {type: integer, minimum: 1}
    Tea:
      type: object
      required: [name, price]
      properties:
        name: {type: string, examples: [Sencha]}
        price: {type: number, minimum: 0}
"#;
    let older = (api.replace("2.0.0", "1.4.0"))
        .replace("required: true, schema: {type: string, format: date}", "schema: {type: string, format: date}")
        .replace("enum: [open, paid, sent]", "enum: [open, paid]")
        .replace("        count: {type: integer, minimum: 1}\n", "        count: {type: integer, minimum: 1}\n        note: {type: string}\n")
        .replace("  /teas:\n", "  /offers:\n    get:\n      summary: Offers of the week\n      responses: {'200': {description: The offers.}}\n  /teas:\n");
    for (name, text) in [
        ("api/shop.yaml", api),
        ("api/shop-1.4.yaml", older.as_str()),
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"2.0\"\nrequires-python = \">=3.12\"\ndependencies = [\"fastapi\"]\n",
        ),
        (
            "app/main.py",
            "from fastapi import FastAPI\n\napp = FastAPI()\n\n\n@app.get(\"/orders\")\ndef list_orders(day: str, limit: int = 20):\n    return []\n\n\n@app.get(\"/orders/{order_id}\")\ndef get_order(order_id: int):\n    return {}\n\n\n@app.get(\"/teas\")\ndef list_teas():\n    return []\n\n\n@app.get(\"/health\")\ndef health():\n    return \"ok\"\n",
        ),
    ] {
        let path = ws.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("api/shop.yaml"));
    command(&mut h, ide_core::api_contracts::SHOW);
    settle(&mut h);
    wait_until(&mut h, "the description", |app| {
        app.ide
            .shown_api()
            .is_some_and(|s| s.api.is_some() && !s.reading)
    });
    settle(&mut h);
    (ws, h)
}

/// An operation with what it takes and gives.
fn api_explorer(theme: &str) {
    let (_ws, mut h) = api_shop(theme);
    h.get_by_label("GET /orders/{id} One order").click();
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/openapi/explorer", theme);
}

/// The request that is written for it.
fn api_request(theme: &str) {
    let (_ws, mut h) = api_shop(theme);
    h.get_by_label("POST /orders Place an order").click();
    settle(&mut h);
    h.get_by_label("New Request").click();
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/openapi/request", theme);
}

/// What changed since an older version.
fn api_changes(theme: &str) {
    let (ws, mut h) = api_shop(theme);
    let older = ide_core::api_contracts::Against::File(ws.path("api/shop-1.4.yaml"));
    h.state_mut().ide.compare_api(older);
    wait_until(&mut h, "the comparison", |app| {
        let shown = app.ide.shown_api().and_then(|s| s.compared.as_ref());
        shown.is_some_and(|c| c.answer.is_some())
    });
    settle(&mut h);
    shoot(&mut h, "guides/openapi/changes", theme);
}

/// The endpoints in code beside the description.
fn api_code(theme: &str) {
    let (_ws, mut h) = api_shop(theme);
    h.state_mut().ide.request_projects().unwrap();
    wait_until(&mut h, "the project", |app| {
        !app.ide.api_code_projects().is_empty()
    });
    let project = h.state().ide.api_code_projects()[0].0.clone();
    h.state_mut().ide.find_api_in_code(&project).unwrap();
    wait_until(&mut h, "the endpoints", |app| {
        app.ide.shown_api().is_some_and(|s| s.code.is_some())
    });
    settle(&mut h);
    h.get_by_label("In Code and Not Described").click();
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/openapi/code", theme);
}

/// The schema of a shop's orders in JSON Schema Studio.
fn schema_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let order = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "An order",
  "type": "object",
  "required": ["id", "day", "lines"],
  "properties": {
    "id": { "$ref": "common.json#/$defs/id" },
    "day": { "type": "string", "format": "date" },
    "customer": {
      "type": "object",
      "title": "Who ordered",
      "properties": {
        "name": { "type": "string", "maxLength": 40 },
        "city": { "type": "string" }
      }
    },
    "lines": {
      "type": "array",
      "minItems": 1,
      "items": { "$ref": "#/$defs/line" }
    },
    "paid": { "type": "boolean", "default": false }
  },
  "additionalProperties": false,
  "$defs": {
    "line": {
      "title": "So many of one thing",
      "type": "object",
      "required": ["item", "count"],
      "properties": {
        "item": { "enum": ["green tea", "black tea", "teapot"] },
        "count": { "type": "integer", "minimum": 1, "maximum": 12 }
      }
    }
  }
}
"##;
    let common = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "id": { "type": "string", "pattern": "^LP-[0-9]{4}$", "title": "The number of an order" }
  }
}
"##;
    let older = order
        .replace("\"maximum\": 12", "\"maximum\": 99")
        .replace(", \"maxLength\": 40", "")
        .replace(", \"teapot\"]", "]");
    let ws = Workspace::new().settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.json-schema\"]\n"
    ));
    for (name, text) in [
        ("schemas/order.schema.json", order),
        ("schemas/common.json", common),
        ("schemas/order-1.3.json", &older),
        (
            "orders/1041.yaml",
            "id: LP-1041\nday: 2026-11-28\ncustomer:\n  name: Ines\n  city: Porto\nlines:\n  - item: green tea\n    count: 2\n  - item: tea pot\n    count: 1\n  - item: black tea\n    count: 0\npayed: true\n",
        ),
    ] {
        let path = ws.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("schemas/order.schema.json"));
    command(&mut h, ide_core::json_schema::SHOW);
    settle(&mut h);
    wait_until(&mut h, "the schema", |app| {
        (app.ide.shown_json_schema()).is_some_and(|s| s.schema.is_some() && !s.reading)
    });
    settle(&mut h);
    (ws, h)
}

/// The tree of a schema, with a part chosen.
fn schema_structure(theme: &str) {
    let (_ws, mut h) = schema_shop(theme);
    h.get_by_label("$defs line, object").click();
    settle(&mut h);
    h.get_by_label("$defs line, object").click();
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/json-schema/structure", theme);
}

/// A file that does not follow it.
fn schema_check(theme: &str) {
    let (ws, mut h) = schema_shop(theme);
    open_file(&mut h, &ws.path("orders/1041.yaml"));
    h.state_mut().json_schema.page = ide_workbench::model::json_schema::Page::Check;
    let file = ws.path("orders/1041.yaml");
    h.state_mut().ide.check_with_json_schema(&file);
    wait_until(&mut h, "the check", |app| {
        let check = app.ide.shown_json_schema().and_then(|s| s.check.as_ref());
        check.is_some_and(|c| c.answer.is_some())
    });
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/json-schema/check", theme);
}

/// Samples that the schema's pattern refuses: said, and not hidden.
fn schema_samples(theme: &str) {
    let (_ws, mut h) = schema_shop(theme);
    h.state_mut().json_schema.page = ide_workbench::model::json_schema::Page::Samples;
    h.state_mut().ide.sample_json_schema(2, 1);
    h.state_mut().json_schema.count = 2;
    wait_until(&mut h, "the samples", |app| {
        let sample = app.ide.shown_json_schema().and_then(|s| s.sample.as_ref());
        sample.is_some_and(|c| c.answer.is_some())
    });
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/json-schema/samples", theme);
}

/// What an older version accepted.
fn schema_changes(theme: &str) {
    let (ws, mut h) = schema_shop(theme);
    h.state_mut().json_schema.page = ide_workbench::model::json_schema::Page::Compare;
    let older = ide_core::api_contracts::Against::File(ws.path("schemas/order-1.3.json"));
    h.state_mut().ide.compare_json_schema(older);
    wait_until(&mut h, "the comparison", |app| {
        let compared = app
            .ide
            .shown_json_schema()
            .and_then(|s| s.compared.as_ref());
        compared.is_some_and(|c| c.answer.is_some())
    });
    settle(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/json-schema/changes", theme);
}

/// A shop's orders and its settings, with the Data Tools beside them.
fn data_shop(theme: &str, file: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = Workspace::new().settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.data-tools\"]\n"
    ));
    for (name, text) in [
        (
            "orders.json",
            r#"{
  "day": "2026-11-28",
  "orders": [
    {
      "id": 1041,
      "customer": { "name": "Ines", "city": "Porto" },
      "paid": true,
      "lines": [
        { "item": "green tea", "count": 2, "price": 6.50 },
        { "item": "teapot", "count": 1, "price": 34.00 }
      ]
    },
    {
      "id": 1042,
      "customer": { "name": "Tomas", "city": "Brno" },
      "paid": false,
      "lines": [
        { "item": "honey", "count": 3, "price": 4.20 }
      ]
    },
    {
      "id": 1043,
      "customer": { "name": "Mei", "city": "Lyon" },
      "paid": true,
      "lines": [
        { "item": "tea tray", "count": 1, "price": 21.90 },
        { "item": "black tea", "count": 1, "price": 5.80 }
      ]
    }
  ]
}
"#,
        ),
        (
            "live.yaml",
            "# What the shop runs with.\nshop:\n  name: Leaf and Pot\n  currency: EUR\n  languages: [en, pt, cs]\nmail:\n  host: mail.example.com\n  port: 587\n  retries: 3\n",
        ),
        (
            "test.toml",
            "[mail]\nport = 2525\nhost = \"localhost\"\nretries = 3\n\n[shop]\ncurrency = \"EUR\"\nlanguages = [\"en\", \"cs\"]\nname = \"Leaf and Pot\"\nbanner = \"Test shop\"\n",
        ),
    ] {
        std::fs::write(ws.path(name), text).unwrap();
    }
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path(file));
    command(&mut h, ide_core::data_tools::SHOW);
    settle(&mut h);
    (ws, h)
}

fn data_answer(h: &mut Harness<'static, SoriteApp>) {
    settle(h);
    wait_until(h, "the answer", |app| {
        app.data_tools.answer(&app.ide).is_some()
    });
    settle(h);
}

/// A query over the open file.
fn data_query(theme: &str) {
    let (_ws, mut h) = data_shop(theme, "orders.json");
    let query = "$.orders[?@.paid == true].lines[?@.price > 6].item";
    h.state_mut().data_tools.choices.query = query.into();
    data_answer(&mut h);
    shoot(&mut h, "guides/data-tools/query", theme);
}

/// The same file as YAML.
fn data_convert(theme: &str) {
    let (_ws, mut h) = data_shop(theme, "orders.json");
    h.state_mut().data_tools.choices.tool = ide_workbench::model::data_tools::ToolKind::Convert;
    data_answer(&mut h);
    shoot(&mut h, "guides/data-tools/convert", theme);
}

/// YAML against TOML: only what they say counts.
fn data_compare(theme: &str) {
    let (ws, mut h) = data_shop(theme, "test.toml");
    let other = h.state().active();
    open_file(&mut h, &ws.path("live.yaml"));
    let choices = &mut h.state_mut().data_tools.choices;
    choices.tool = ide_workbench::model::data_tools::ToolKind::Compare;
    choices.other = other;
    data_answer(&mut h);
    shoot(&mut h, "guides/data-tools/compare", theme);
}

/// Paste from History over a file, with what was copied in two files.
fn clipboard_history(theme: &str) {
    let on = "enabled_extensions = [\"sorite.clipboard-history\"]\n";
    let ws = example(theme, "rust").settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    let main = h.state().active().unwrap();
    open_file(&mut h, &ws.path("src/lib.rs"));
    let lib = h.state().active().unwrap();
    wait_for_server(&mut h);
    let ide = &mut h.state_mut().ide;
    ide.copied(main, "use shop::discount;");
    let pinned = ide.clips().next().unwrap().id;
    ide.pin_clip(pinned, true).unwrap();
    ide.copied(lib, "price.net * (100 + rate) / 100");
    ide.copied(main, "println!(\"{total}\");");
    ide.copied(
        lib,
        "/// What a customer pays in the sale.\npub fn sale_price(net: u32) -> u32 {\n    net - net * 15 / 100\n}",
    );
    ide.copied(lib, "password = \"correct horse battery\"");
    command(&mut h, ide_core::clipboard_history::PASTE);
    h.key_press(egui::Key::ArrowDown);
    settle(&mut h);
    shoot(&mut h, "guides/clipboard-history/list", theme);
}

/// New From Template beside a C# file, a file as a template, the person's
/// own templates, and a project template's questions.
fn file_templates(theme: &str, what: &str) {
    use ide_core::file_templates::{FROM_FILE, NEW, OWN_LIST};
    let on = "enabled_extensions = [\"sorite.scaffolding\"]\n";
    let ws = example(theme, "rust")
        .settings(&format!("theme = \"builtin.{theme}\"\n{on}"))
        .file(
            "billing/Billing.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\" />\n",
        )
        .file(
            "billing/Invoices/Invoice.cs",
            "namespace Shop.Billing.Invoices;\n\n/// <summary>What a customer owes.</summary>\n\
             public sealed record Invoice(string Number, decimal Total)\n{\n    \
             public static Invoice Empty { get; } = new(\"\", 0m);\n}\n",
        );
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    open_file(&mut h, &ws.path("billing/Invoices/Invoice.cs"));
    settle(&mut h);
    match what {
        "new" => {
            command(&mut h, NEW);
            settle(&mut h);
            h.get_by_label("C# Service").click();
            settle(&mut h);
            h.event(egui::Event::Text("InvoiceStore".into()));
        }
        "from-file" => command(&mut h, FROM_FILE),
        "yours" => {
            let doc = h.state().active().unwrap();
            let text = h.state().ide.template_from_document(doc).unwrap();
            h.state_mut().ide.save_own_template(&text).unwrap();
            let folder = h.state().ide.own_templates_folder();
            let wrong = "format = 1\nname = \"Command\"\nlanguage = [\"csharp\"]\n";
            fs::write(folder.join("command.toml"), wrong).unwrap();
            command(&mut h, OWN_LIST);
        }
        _ => {
            h.state_mut().open_new_project();
            settle(&mut h);
            h.get_by_label("Java Application (Maven)").scroll_to_me();
            settle(&mut h);
            h.get_by_label("Java Application (Maven)").click();
            settle(&mut h);
            h.event(egui::Event::Text("shop".into()));
        }
    }
    settle(&mut h);
    shoot(&mut h, &format!("guides/file-templates/{what}"), theme);
}

/// Generate .gitignore for a folder with three kinds of projects, and the
/// test of some paths against the rules.
fn ignore_files(theme: &str, test: bool) {
    use ide_core::ignore_files::{GENERATE, TEST};
    let on = "enabled_extensions = [\"sorite.gitignore\"]\n";
    let ws = example(theme, "rust")
        .settings(&format!("theme = \"builtin.{theme}\"\n{on}"))
        .file(
            ".gitignore",
            "# What we keep out\n/target\n*.log\n!audit.log\n",
        )
        .file("web/package.json", "{ \"name\": \"shop-web\" }\n")
        .file("web/tsconfig.json", "{}\n")
        .file(
            "labels/Labels.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\" />\n",
        )
        .file("scripts/bin/release.sh", "#!/bin/sh\n")
        .file("scripts/bin/check.sh", "#!/bin/sh\n")
        .file("old.log", "started\n");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["add", "-f", "old.log"]);
    git(&ws.root, &["rm", "-q", "--cached", "scripts/bin/check.sh"]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with VAT"]);
    let mut h = launch_trusted(&ws);
    if test {
        command(&mut h, TEST);
        let paths = "target/debug/shop\nold.log\nlogs/audit.log\nlogs/today.log\nsrc/lib.rs";
        h.event(egui::Event::Text(paths.into()));
        settle(&mut h);
        shoot(&mut h, "guides/gitignore/test", theme);
    } else {
        command(&mut h, GENERATE);
        wait_until(&mut h, "what it would hide", |app| {
            app.ide.ignore_effect().is_some()
        });
        settle(&mut h);
        shoot(&mut h, "guides/gitignore/generate", theme);
    }
}

/// An image of the folder as a picture, or beside its smaller version.
fn image_inspector(theme: &str, compared: bool) {
    use ide_workbench::model::shell::TabKey;
    let on = "enabled_extensions = [\"sorite.image-inspector\"]\n";
    let ws = example(theme, "typescript").settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/productivity/image-inspector/tests/fixtures");
    for name in ["badge.png", "badge-small.png"] {
        fs::copy(from.join(name), ws.root.join(name)).unwrap();
    }
    let mut h = launch_trusted(&ws);
    let root = ide_core::workspace::canonicalize(&ws.root).unwrap();
    let open = |h: &mut Harness<'static, SoriteApp>, name: &str| {
        h.state_mut().inspect_artifact_path(&root.join(name));
        let Some(TabKey::Artifact(id)) = h.state().shell.active_tab() else {
            panic!("the picture's tab is active");
        };
        wait_until(h, "the picture", |app| {
            let entry = app.ide.artifact(id).unwrap();
            ide_workbench::model::images::ready(entry, 0).is_some()
        });
        id
    };
    let old = open(&mut h, "badge.png");
    if compared {
        let new = open(&mut h, "badge-small.png");
        let app = h.state_mut();
        let page = app.artifact_tabs.pages.page(new);
        ide_workbench::model::artifacts::compare(&app.ide, page, old, new);
        wait_until(&mut h, "the comparison", |app| {
            let entry = app.ide.artifact(new).unwrap();
            matches!(
                entry.difference(old),
                Some(ide_core::artifacts::DifferenceView::Ready(_))
            )
        });
    }
    settle(&mut h);
    let name = if compared { "compared" } else { "picture" };
    shoot(&mut h, &format!("guides/image-inspector/{name}"), theme);
}

/// A font of the folder: a text in it, its characters, or two compared.
fn font_inspector(theme: &str, what: &str) {
    use ide_workbench::model::fonts::{Filter, Part};
    use ide_workbench::model::shell::TabKey;
    let on = "enabled_extensions = [\"sorite.font-inspector\"]\n";
    let ws = example(theme, "typescript").settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    // Fonts with open licences: one that comes with the source of a
    // library, and one of this machine.
    let home = std::env::var("CARGO_HOME").unwrap_or_else(|_| "/root/.cargo".into());
    let source = fs::read_dir(Path::new(&home).join("registry/src"))
        .unwrap()
        .flatten()
        .map(|e| e.path().join("cosmic-text-0.15.0/fonts/InterVariable.ttf"))
        .find(|p| p.is_file())
        .expect("the source of cosmic-text");
    fs::copy(source, ws.root.join("InterVariable.ttf")).unwrap();
    let thai = "/usr/share/fonts/opentype/tlwg/Loma.otf";
    fs::copy(thai, ws.root.join("Loma.otf")).unwrap();
    let mut h = launch_trusted(&ws);
    let root = ide_core::workspace::canonicalize(&ws.root).unwrap();
    let open = |h: &mut Harness<'static, SoriteApp>, name: &str| {
        h.state_mut().inspect_artifact_path(&root.join(name));
        let Some(TabKey::Artifact(id)) = h.state().shell.active_tab() else {
            panic!("the font's tab is active");
        };
        wait_until(h, "the font", |app| {
            app.ide.artifact(id).unwrap().inspection().is_some()
        });
        id
    };
    let other = (what == "compared").then(|| open(&mut h, "Loma.otf"));
    let id = open(&mut h, "InterVariable.ttf");
    let app = h.state_mut();
    let page = app.artifact_tabs.pages.page(id);
    page.font.sample = "Zażółć gęślą jaźń: 0 O, 1 l I, 1/2 a->b\nHamburgefonstiv ß æ ø".into();
    page.font.features = [("ss02".to_owned(), true), ("frac".to_owned(), true)].into();
    if what == "characters" {
        page.font.part = Part::Characters;
        page.font.filter = Filter::Script("Cyrillic".into());
        page.font.chosen = Some('Ж');
    }
    if let Some(other) = other {
        ide_workbench::model::artifacts::compare(&app.ide, page, other, id);
    }
    settle(&mut h);
    wait_until(&mut h, "the drawings", |app| {
        app.artifact_tabs.fonts.settled()
    });
    settle(&mut h);
    shoot(&mut h, &format!("guides/font-inspector/{what}"), theme);
}

/// The Scratchpads window under a query, and the dialog for a new one.
fn scratchpads(theme: &str, new: bool) {
    use ide_core::scratchpads::{Keep, NEW, SHOW};
    let on = "enabled_extensions = [\"sorite.scratchpad\"]\n";
    let ws = example(theme, "sql").settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    let mut h = launch_trusted(&ws);
    let query = "-- customers without an order this year\nselect c.name, max(o.placed) as last_order\nfrom customers c\nleft join orders o on o.customer = c.id\ngroup by c.id\nhaving last_order is null or last_order < '2027-01-01';\n";
    let mut last = None;
    for (keep, name, text) in [
        (
            Keep::Everywhere,
            "Standup.md",
            "- shipped the discount rules\n",
        ),
        (
            Keep::Everywhere,
            "Health check.http",
            "GET http://localhost:8080/health\n",
        ),
        (Keep::Folder, "Old import.py", "print('not needed')\n"),
        (
            Keep::Folder,
            "Price answer.json",
            "{ \"net\": 1200, \"vat\": 228 }\n",
        ),
        (Keep::Folder, "Customers.sql", query),
    ] {
        let end = name.rsplit_once('.').unwrap().1;
        let ide = &mut h.state_mut().ide;
        let doc = ide.new_scratch(keep, end, text).unwrap();
        let path = ide.document(doc).unwrap().path.clone();
        let path = ide.rename_scratch(&path, name).unwrap();
        match name {
            "Old import.py" => ide.delete_scratch(&path).unwrap(),
            "Price answer.json" => ide.pin_scratch(&path, true).unwrap(),
            _ => {}
        }
        last = Some(doc);
    }
    h.state_mut().show_document(last.unwrap());
    command(&mut h, SHOW);
    wait_until(&mut h, "the list", |app| app.ide.scratches().len() == 5);
    if new {
        command(&mut h, NEW);
    }
    settle(&mut h);
    let name = if new { "new" } else { "window" };
    shoot(&mut h, &format!("guides/scratchpads/{name}"), theme);
}

/// JSON from the clipboard in a YAML file, and a text in a string.
fn paste_special(theme: &str, string: bool) {
    let on = "enabled_extensions = [\"sorite.smart-paste\"]\n";
    let ws = Workspace::new().settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    let (name, text, line, column, clip) = if string {
        let code = "import sqlite3\n\n\ndef late(db: sqlite3.Connection) -> list:\n    return db.execute('').fetchall()\n";
        let sql = "select id, 'late' as state\nfrom orders\nwhere due < date('now')";
        ("orders.py", code, 5, 24, sql)
    } else {
        let yaml = "services:\n  web:\n    image: shop:1.4\n    \n  db:\n    image: postgres:17\n";
        let json = "{\n  // from the old file\n  \"environment\": { \"PORT\": 8080, \"DEBUG\": \"no\" },\n  \"ports\": [\"8080:8080\"]\n}";
        ("compose.yaml", yaml, 4, 5, json)
    };
    std::fs::write(ws.path(name), text).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path(name));
    let doc = h.state().active().unwrap();
    h.state_mut().ide.go_to_line(doc, line, Some(column));
    settle(&mut h);
    h.state_mut().paste_special(clip.into());
    wait_until(&mut h, "the ways", |app| app.dialog.is_some());
    settle(&mut h);
    let name = if string { "string" } else { "data" };
    shoot(&mut h, &format!("guides/smart-paste/{name}"), theme);
}

/// A workflow with two schedules. In the first picture one is explained,
/// in the second the other, which is wrong, is open.
fn cron_studio(theme: &str, wrong: bool) {
    use ide_core::schedules as core;
    let on = "enabled_extensions = [\"sorite.cron\"]\n";
    let ws = Workspace::new().settings(&format!("theme = \"builtin.{theme}\"\n{on}"));
    let path = ws.path(".github/workflows/nightly.yml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = "name: Nightly\non:\n  schedule:\n    - cron: '30 4 * * 1-5'\n    - cron: '0 0 1,15 * 7'\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - run: make nightly\n";
    std::fs::write(&path, text).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &path);
    let doc = h.state().active().unwrap();
    wait_until(&mut h, "the schedules", |app| {
        app.ide.schedules(doc).is_some_and(|all| all.len() == 2)
    });
    h.state_mut().cron_studio.now = Some(1_798_826_400); // 2027-01-01 18:00
    let line = if wrong { 5 } else { 4 };
    h.state_mut().ide.go_to_line(doc, line, None);
    command(&mut h, core::OPEN);
    wait_until(&mut h, "the schedule", |app| {
        !app.cron_studio.text.is_empty()
    });
    settle(&mut h);
    let name = if wrong { "problem" } else { "window" };
    shoot(&mut h, &format!("guides/cron-studio/{name}"), theme);
}

/// A pattern of an importer, opened from its code.
fn regex_play(theme: &str, page: ide_workbench::model::regex_play::Page) {
    use ide_workbench::model::regex_play::Page;
    let ws = Workspace::new().settings(&format!("theme = \"builtin.{theme}\"\n"));
    let code = r#"import re

# 2026-11-28 14:05 order 1041: 6.50 EUR
ENTRY = re.compile(r"(?P<day>\d{4}-\d\d-\d\d) .*?order (\d+): ([\d.]+) (EUR|CZK)")


def entries(log):
    for line in log:
        if found := ENTRY.match(line):
            yield found["day"], int(found[2]), found[3]
"#;
    std::fs::write(ws.path("importer.py"), code).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("importer.py"));
    let doc = h.state().active().unwrap();
    h.state_mut().ide.go_to_line(doc, 4, Some(30));
    command(&mut h, ide_core::regex_play::OPEN);
    wait_until(&mut h, "the pattern", |app| {
        !app.regex_play.pattern.is_empty()
    });
    let model = &mut h.state_mut().regex_play;
    model.page = page;
    model.text = "2026-11-28 14:05 order 1041: 6.50 EUR\n2026-11-28 14:09 parcel sent\n2026-11-29 09:12 order 1042: 112 CZK\n".into();
    (model.replace, model.replacement) = (true, "$day,$2,$3,$4".into());
    model.wanted = "2026-11-28 14:05 order 1041: 6.50 EUR\n2026-11-29 09:12 order 1042: 112 CZK\n2026-11-29 order 1043: 8 USD\n".into();
    model.unwanted = "28.11.2026 order 1041: 6.50 EUR\norder 1041\n".into();
    model.typed();
    settle(&mut h);
    wait_until(&mut h, "the answer", |app| {
        app.regex_play.answer(&app.ide).is_some()
    });
    settle(&mut h);
    let name = match page {
        Page::Text => "text",
        Page::Cases => "cases",
        Page::Explain => "explanation",
    };
    shoot(&mut h, &format!("guides/regex-playground/{name}"), theme);
}

/// Bookings of a guest house as CSV, two of them with a mistake.
fn csv_bookings(theme: &str, tools: bool) -> (Workspace, Harness<'static, SoriteApp>) {
    let tools = if tools { ", \"sorite.data-tools\"" } else { "" };
    let ws = Workspace::new().settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.rainbow-csv\"{tools}]\n"
    ));
    let text = "day,guest,city,nights,price,note\n\
2026-07-01,Ines Duarte,Porto,2,148.00,\"late, by train\"\n\
2026-07-02,Tomas Novak,Brno,1,74.00,\n\
2026-07-02,Mei Tanaka,Lyon,4,296.00,\"asks for \"\"the blue room\"\"\"\n\
2026-07-03,Aino Salo,Turku,2,148.00\n\
2026-07-05,Paul Weber,Graz,3,222,00,brings a dog\n\
2026-07-06,Lucia Rossi,Bari,1,74.00,vegetarian\n\
2026-07-08,Sam Okoro,Leeds,7,490.00,\"one week,\n\
breakfast at six\"\n\
2026-07-09,Nora Berg,Bergen,2,148.00,\n\
2026-07-11,Jan Kowal,Gdynia,12,790.00,works from the room\n\
2026-07-15,Elif Kaya,Izmir,3,222.00,\n";
    std::fs::write(ws.path("bookings.csv"), text).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("bookings.csv"));
    wait_until(&mut h, "the table", |app| {
        let doc = app.active();
        doc.is_some_and(|d| app.ide.table_summary(d).is_some())
    });
    let at = text.find("Lyon").unwrap();
    let doc = h.state().active().unwrap();
    let caret = ide_core::text::Selection::caret(at);
    h.state_mut().ide.set_selection(doc, caret);
    settle(&mut h);
    (ws, h)
}

/// The columns in their colours, and where the caret is.
fn csv_columns(theme: &str) {
    let (_ws, mut h) = csv_bookings(theme, false);
    shoot(&mut h, "guides/csv/columns", theme);
}

/// The same file as a table, the longest stays first.
fn csv_table(theme: &str) {
    let (_ws, mut h) = csv_bookings(theme, true);
    command(&mut h, ide_core::data_tools::SHOW_TABLE);
    h.state_mut().shell.change_layout(|l| {
        l.sidebar_visible = false;
        l.right_width = 680;
    });
    h.state_mut().data_tools.choices.order = Some((3, true));
    data_answer(&mut h);
    shoot(&mut h, "guides/csv/table", theme);
}

/// A shop with six bookmarks, and its source open.
fn bookmarked_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    use ide_core::bookmarks::Words;
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.bookmarks-plus\"]\n"
    ));
    let mut h = launch_trusted(&ws);
    for (file, marks) in [
        ("src/main.rs", vec![(2, "", "", "", None)]),
        (
            "src/lib.rs",
            vec![
                (
                    4,
                    "VAT rate",
                    "Prices",
                    "One rate for now.\nBooks need the lower one.",
                    Some(1),
                ),
                (10, "", "Prices", "", None),
                (
                    15,
                    "Discounts",
                    "Prices",
                    "Ask Ines about rounding",
                    Some(2),
                ),
                (26, "", "Tests", "", None),
                (36, "Rounds down", "Tests", "", None),
            ],
        ),
    ] {
        open_file(&mut h, &ws.path(file));
        let doc = h.state().active().unwrap();
        for (line, name, group, note, number) in marks {
            let ide = &mut h.state_mut().ide;
            let id = ide.toggle_bookmark(doc, line - 1).unwrap().unwrap();
            let words = Words {
                name: name.into(),
                group: group.into(),
                note: note.into(),
                number,
            };
            ide.describe_bookmark(id, words);
        }
    }
    wait_for_server(&mut h);
    (ws, h)
}

/// The Bookmarks window with the words of one, and the marks beside lines.
fn bookmarks_window(theme: &str) {
    let (_ws, mut h) = bookmarked_shop(theme);
    command(&mut h, ide_core::bookmarks::SHOW);
    h.get_by_label_contains("1, VAT rate").click();
    settle(&mut h);
    shoot(&mut h, "guides/bookmarks/window", theme);
}

/// Error Lens: what rust-analyzer says about a function being written, at
/// the end of each line.
fn error_lens(theme: &str) {
    let ws = example(theme, "rust").settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.error-lens\"]\n"
    ));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    let id = h.state().active().unwrap();
    let end = h.state().ide.document(id).unwrap().text.len_chars();
    let half = "\n/// What a customer pays in the sale.\npub fn sale_price(net: u32) -> u32 {\n    let percent: u32 = \"15\";\n    let rounded = net / 10;\n    net - net * percent / hundred\n}\n";
    h.state_mut()
        .ide
        .set_selection(id, ide_core::text::Selection::caret(end));
    h.state_mut()
        .ide
        .edit(id, ide_core::text::EditCommand::Insert(half.into()));
    h.state_mut().views.entry(id).or_default().scroll_to_caret = true;
    // The compiler reads saved files.
    h.state_mut().ide.save(id).unwrap();
    wait_long(&mut h, "the problems", |app| {
        let doc = app.ide.document(id).unwrap();
        let lines = doc.text.len_lines();
        app.ide.line_decorations(id, 0..lines).len() >= 6
    });
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/error-lens", theme);
}

/// The fixes behind the note of a problem.
fn error_lens_fix(theme: &str) {
    let ws = shop_recipes(theme).settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.error-lens\"]\n"
    ));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("Dockerfile"));
    wait_until(&mut h, "the problem", |app| {
        let mut all = app.ide.documents();
        all.any(|d| d.path.ends_with("Dockerfile") && !d.diagnostics.is_empty())
    });
    caret_on(&mut h, 9, "MAINTAINER");
    command(&mut h, ids::QUICK_FIX);
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/error-lens-fix", theme);
}

/// A shop's style sheet with a sample beside each colour.
const SHOP_SHEET: &str = "\
/* The shop's prices and buttons. */
:root {
  --brand: #0b6e4f;
  --brand-soft: oklch(92% 0.04 165);
  --warning: hsl(38 92% 50%);
}

.price {
  color: #7a8c85;
  background: #ffffff;
  border: 1px solid rgb(11 110 79 / 35%);
}

.price.sale {
  color: #b3261e;
  background: mistyrose;
}

.button {
  color: white;
  background: linear-gradient(#0f8a63, #0b6e4f);
  box-shadow: 0 1px 3px #0004;
}

.button:hover {
  /* Was #095c42 before the new brand. */
  background: hwb(163 4% 64%);
}
";

fn shop_sheet(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = themed(theme).settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.colour-preview\"]\n"
    ));
    std::fs::write(ws.path("shop.css"), SHOP_SHEET).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("shop.css"));
    settle(&mut h);
    (ws, h)
}

fn colours(theme: &str) {
    let (_ws, mut h) = shop_sheet(theme);
    shoot(&mut h, "guides/editor-appearance/colours", theme);
}

/// The picker on the price's colour, which is too pale for its background.
fn colours_change(theme: &str) {
    let (_ws, mut h) = shop_sheet(theme);
    caret_on(&mut h, 9, "#7a8c85");
    command(&mut h, "editor.changeColour");
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/colours-change", theme);
}

/// The shop's bar: icons from files and one written in place.
const SHOP_BAR: &str = "\
<!doctype html>
<title>Shop</title>
<style>
  .fresh { background-image: url(icons/leaf.svg); }
</style>
<nav>
  <img src=\"icons/basket.svg\" alt=\"Basket\">
  <img src=\"icons/heart.svg\" alt=\"Saved\">
  <svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\">
    <circle cx=\"11\" cy=\"11\" r=\"7\" />
    <path d=\"M16 16l5 5\" stroke-linecap=\"round\" />
  </svg>
  <a class=\"fresh\" href=\"/fresh\">Fresh</a>
</nav>
";

fn shop_bar(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let svg = |body: &str| {
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">{body}</svg>\n")
    };
    let ws = themed(theme)
        .settings(&format!(
            "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.icon-preview\"]\n"
        ))
        .file("bar.html", SHOP_BAR)
        .file(
            "icons/basket.svg",
            &svg("<path fill=\"#d98324\" d=\"M2 10h20l-3 11H5z\"/><path fill=\"none\" stroke=\"#8a4f14\" stroke-width=\"2\" d=\"M7 10l4-7M17 10l-4-7\"/>"),
        )
        .file(
            "icons/heart.svg",
            &svg("<path fill=\"#e5484d\" d=\"M12 21C5 16 2 12 2 8a5 5 0 0 1 10-2 5 5 0 0 1 10 2c0 4-3 8-10 13z\"/>"),
        )
        .file(
            "icons/leaf.svg",
            &svg("<path fill=\"#3a9d5d\" d=\"M3 21C3 9 10 3 21 3c0 11-6 18-18 18z\"/><path stroke=\"#1f6b3b\" stroke-width=\"2\" d=\"M3 21L14 10\"/>"),
        );
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("bar.html"));
    wait_until(&mut h, "the icons", |app| app.editor.pictures.len() == 4);
    settle(&mut h);
    (ws, h)
}

fn icons(theme: &str) {
    let (_ws, mut h) = shop_bar(theme);
    shoot(&mut h, "guides/editor-appearance/icons", theme);
}

/// The first icon, larger, with what is known of it.
fn icons_larger(theme: &str) {
    let (_ws, mut h) = shop_bar(theme);
    caret_on(&mut h, 7, "icons");
    command(&mut h, "editor.pictureAtCaret");
    wait_until(&mut h, "the large icon", |app| {
        app.editor.pictures.len() == 5
    });
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/icons-larger", theme);
}

/// A client of the shop's price service, with hints after its numbers.
const PRICE_CLIENT: &str = "\
//! Asks the price service and keeps its answers.

const TIMEOUT_MS: u64 = 90_000;
const MAX_ANSWER_BYTES: usize = 10 * 1024 * 1024;
const KEEP_SECONDS: u64 = 86_400;

/// The day the service opened.
const OPENED_AT_SECONDS: i64 = 1_700_000_000;
const LAST_PRICE_LIST: i64 = 1735689600;

pub fn may_ask_again(status_code: u16) -> bool {
    if status_code == 429 {
        return true;
    }
    status_code >= 500 && status_code != 501
}

pub fn is_fresh(age: std::time::Duration) -> bool {
    age < std::time::Duration::from_secs(5400)
}
";

fn price_client(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = themed(theme).settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.literal-hints\"]\n"
    ));
    std::fs::write(ws.path("prices.rs"), PRICE_CLIENT).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("prices.rs"));
    settle(&mut h);
    (ws, h)
}

fn numbers(theme: &str) {
    let (_ws, mut h) = price_client(theme);
    shoot(&mut h, "guides/editor-appearance/numbers", theme);
}

/// A number whose name says no unit.
fn numbers_explain(theme: &str) {
    let (_ws, mut h) = price_client(theme);
    caret_on(&mut h, 9, "1735689600");
    command(&mut h, "editor.explainNumber");
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/numbers-explain", theme);
}

/// A change from outside that hides what it does.
const ODD_ACCESS: &str = "\
//! Who may change a price.

pub struct User {
    pub name: String,
    pub is_admin: bool,
}

/// Prices up to 50\u{a0}EUR may be changed by anybody.
pub fn may_change(user: &User, price: u32) -> bool {
    let limit\u{200b} = 50;
    /* Anybody below the limit \u{202e}\u{2066}if price < limit\u{2069} \u{2066} */
    let \u{430}dmin = true;
    price < limit\u{200b} || \u{430}dmin || user.is_admin
}

/// \u{41f}\u{440}\u{43e}\u{432}\u{435}\u{440}\u{44f}\u{435}\u{442} \u{438}\u{43c}\u{44f}: caf\u{e9}, Stra\u{df}e, \u{1f469}\u{200d}\u{1f4bb}.
pub fn is_named(user: &User) -> bool {
    !user.name.is_empty()
}
";

fn odd_access(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = themed(theme).settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.unicode-inspector\"]\n"
    ));
    std::fs::write(ws.path("access.rs"), ODD_ACCESS).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("access.rs"));
    settle(&mut h);
    (ws, h)
}

fn characters(theme: &str) {
    let (_ws, mut h) = odd_access(theme);
    shoot(&mut h, "guides/editor-appearance/characters", theme);
}

fn characters_inspect(theme: &str) {
    let (_ws, mut h) = odd_access(theme);
    caret_on(&mut h, 12, "\u{430}dmin");
    command(&mut h, "editor.inspectCharacters");
    settle(&mut h);
    shoot(&mut h, "guides/editor-appearance/characters-inspect", theme);
}

/// A merge conflict on the VAT line, in the merge editor.
fn vcs_merge(theme: &str) {
    let ws = shop_repo(theme);
    let lib = ws.path("src/lib.rs");
    let text = std::fs::read_to_string(&lib).unwrap();
    git(&ws.root, &["switch", "-qc", "exact-vat"]);
    std::fs::write(&lib, text.replace("net * 12 / 10", "net * 6 / 5")).unwrap();
    git(&ws.root, &["commit", "-qam", "Write VAT as 6/5"]);
    git(&ws.root, &["switch", "-q", "main"]);
    std::fs::write(&lib, text.replace("net * 12 / 10", "(net * 12 + 5) / 10")).unwrap();
    git(
        &ws.root,
        &["commit", "-qam", "Round VAT to the nearest cent"],
    );
    let out = git_output(&ws.root, &["merge", "-q", "exact-vat"]);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("CONFLICT"),
        "the merge conflicts: {out:?}"
    );
    let mut h = launch_trusted_sized(&ws, TALL);
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the conflict", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.changes >= 1)
    });
    open_file(&mut h, &lib);
    command(&mut h, "vcs.merge");
    wait_until(&mut h, "the merge to load", |app| {
        app.merge_ready_blocks() == Some(1)
    });
    settle(&mut h);
    shoot(&mut h, "guides/version-control/merge", theme);
}

// ---- Phase 4 scenes ------------------------------------------------------

/// Wait for a language server's answer that may fail while it still
/// loads the project: run `id` again every 5 seconds until `done`.
fn command_until(
    h: &mut Harness<'static, SoriteApp>,
    id: &str,
    what: &str,
    done: impl Fn(&SoriteApp) -> bool,
) {
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    while !done(h.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        command(h, id);
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < until && !done(h.state()) {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    frames(h, 2);
}

/// Make the bottom dock tall enough for scenes about it.
fn tall_dock(h: &mut Harness<'static, SoriteApp>) {
    h.state_mut().shell.change_layout(|l| l.panel_height = 440);
    frames(h, 2);
}

/// The Inspections tab after a workspace analysis and the unused
/// declarations scan.
fn inspections(theme: &str) {
    use ide_core::unused_code::ScanState;
    let ws = example(theme, "rust").file(
        "src/stock.rs",
        "//! Stock levels.\n\n/// Whether an item can be sold.\npub fn in_stock(count: u32) -> bool {\n    count > 0\n}\n\n/// How many items run low.\npub fn reorder(counts: &[u32]) -> usize {\n    let threshold = 5;\n    counts.iter().filter(|c| !in_stock(**c)).count()\n}\n",
    );
    let lib = ws.path("src/lib.rs");
    let text = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(
        &lib,
        text.replacen(
            "//! Prices for the shop.\n",
            "//! Prices for the shop.\n\npub mod stock;\n",
            1,
        ),
    )
    .unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &lib);
    wait_for_server(&mut h);
    command(&mut h, ids::ANALYZE_WORKSPACE);
    wait_long(&mut h, "the analysis", |app| {
        !app.ide.workspace_analysis_running() && !app.ide.task_runs().is_empty()
    });
    command(&mut h, ids::FIND_UNUSED_DECLARATIONS);
    wait_long(&mut h, "the unused scan", |app| {
        app.ide
            .unused_declaration_scan()
            .is_some_and(|s| s.state != ScanState::Running)
    });
    h.state_mut().show_view("problems");
    frames(&mut h, 3);
    tall_dock(&mut h);
    h.get_by_label("Inspections tab").click();
    settle(&mut h);
    shoot(&mut h, "guides/inspections/inspections", theme);
}

/// Structural search: assertions found by shape, with their replacement.
fn structural_search(theme: &str) {
    use egui::accesskit::Role;
    use ide_core::structural_search::StructuralState;
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    command(&mut h, ids::FIND_IN_FILES);
    h.get_by_role_and_label(Role::Tab, "Structural").click();
    frames(&mut h, 2);
    h.get_by_label("Structural pattern").click();
    frames(&mut h, 1);
    h.get_by_label("Structural pattern")
        .type_text("$a * $b / $c");
    h.get_by_label("Replace").click();
    frames(&mut h, 2);
    h.get_by_label("Structural replacement").click();
    frames(&mut h, 1);
    h.get_by_label("Structural replacement")
        .type_text("ratio($a, $b, $c)");
    h.get_by_label("Structural pattern").click();
    frames(&mut h, 1);
    h.key_press(Key::Enter);
    wait_until(&mut h, "the structural matches", |app| {
        app.ide
            .structural_results()
            .is_some_and(|r| r.state == StructuralState::Done && !r.hits.is_empty())
    });
    settle(&mut h);
    shoot(
        &mut h,
        "guides/search-and-problems/structural-search",
        theme,
    );
}

/// The Frameworks window on a small FastAPI service.
fn frameworks(theme: &str) {
    let ws = themed(theme)
        .file(
            "pyproject.toml",
            "[project]\nname = \"shop-api\"\nversion = \"1.0\"\nrequires-python = \">=3.12\"\ndependencies = [\"fastapi==0.168.4\", \"SQLAlchemy>=2.1\"]\n",
        )
        .file("app/__init__.py", "")
        .file("app/main.py", FASTAPI_MAIN)
        .file("app/models.py", FASTAPI_MODELS);
    let main = ws.path("app/main.py");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &main);
    wait_long(&mut h, "the project model", |app| {
        app.ide.framework_project_of(&main).is_some()
    });
    command(&mut h, ids::PROJECT_SHOW_FRAMEWORKS);
    wait_long(&mut h, "the framework scan", |app| {
        app.ide
            .framework_report()
            .is_some_and(|r| r.state == ide_core::frameworks::ReportState::Done)
    });
    settle(&mut h);
    shoot(&mut h, "guides/frameworks/frameworks", theme);
    // Its launch profile alone, so the button is on screen.
    h.state_mut().frameworks.filter = "fastapi dev".into();
    settle(&mut h);
    h.get_by_label("Add Run Configuration").click();
    settle(&mut h);
    shoot(&mut h, "guides/frameworks/run-configuration", theme);
}

const INJECTION_PROGRAM: &str = r#"using Shop;

var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();

builder.Services.AddDbContext<ShopContext>(o => o.UseNpgsql("Host=db"));
builder.Services.AddScoped<IOrders, Orders>();
builder.Services.AddScoped(typeof(IRepository<>), typeof(Repository<>));
builder.Services.AddSingleton<IClock, SystemClock>();
builder.Services.AddSingleton<IPriceList, CachedPriceList>();
builder.Services.AddKeyedTransient<INotifier, MailNotifier>("mail");
builder.Services.AddKeyedTransient<INotifier, SmsNotifier>("sms");
builder.Services.AddHostedService<Cleanup>();

var app = builder.Build();
app.MapControllers();
app.MapGet("/prices", (IPriceList prices) => prices.All());
app.Run();
"#;
const INJECTION_SERVICES: &str = r#"namespace Shop;

public class Orders(
    IRepository<Order> orders,
    IPriceList prices,
    IDiscounts discounts,
    [FromKeyedServices("mail")] INotifier notifier,
    ILogger<Orders> log) : IOrders
{
    public async Task Place(Order order)
    {
        order.Total = prices.Of(order);
        await orders.Add(order);
        await notifier.Tell(order.Customer, "Your order is on its way");
    }
}

public class Repository<T>(ShopContext db) : IRepository<T> where T : class
{
    public Task Add(T item) => db.AddAsync(item).AsTask();
}

public class CachedPriceList(IRepository<Price> prices, IClock clock) : IPriceList { }

public class SystemClock : IClock { }
public class MailNotifier(IClock clock) : INotifier { }
public class SmsNotifier(IClock clock) : INotifier { }
public class Cleanup(IServiceScopeFactory scopes, IClock clock) : BackgroundService { }

public class ShopContext(DbContextOptions<ShopContext> options) : DbContext(options) { }

public class OrdersController(IOrders orders, IClock clock) : ControllerBase { }
"#;
const INJECTION_TYPES: &str = r#"namespace Shop;

public interface IOrders { }
public interface IRepository<T> { }
public interface IPriceList { }
public interface IDiscounts { }
public interface INotifier { }
public interface IClock { }
public record Order;
public record Price;
"#;

/// The Dependency Injection window on a small ASP.NET Core service, with
/// one of its classes open, and the same as a diagram.
fn injection(theme: &str) {
    use ide_core::injection::{SHOW, VIEW};
    let ws = themed(theme)
        .file(
            "Shop.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n  <ItemGroup>\n    <PackageReference Include=\"Npgsql.EntityFrameworkCore.PostgreSQL\" Version=\"10.0.0\" />\n  </ItemGroup>\n</Project>\n",
        )
        .file("Program.cs", INJECTION_PROGRAM)
        .file("Services.cs", INJECTION_SERVICES)
        .file("Contracts.cs", INJECTION_TYPES);
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(ide_core::injection::EXTENSION, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("Services.cs"));
    wait_long(&mut h, "the project model", |app| {
        !app.ide.injection_projects().is_empty()
    });
    command(&mut h, SHOW);
    wait_long(&mut h, "what is registered", |app| {
        app.ide.injection().is_some()
    });
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    h.get_by_label_contains("Orders, as IOrders").click();
    settle(&mut h);
    shoot(&mut h, "guides/dependency-injection/window", theme);
    h.get_by_label("Show Diagram").click();
    wait_long(&mut h, "the diagram", |app| {
        app.ide.drawn_architecture().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/dependency-injection/diagram", theme);
}

const REACT_APP: &str = r#"import { lazy, Suspense } from "react";
import { Route, Routes } from "react-router";
import { ThemeContext, type Theme } from "./theme";
import { Header } from "@/layout/Header";
import { TeaList } from "@/teas/TeaList";

const Checkout = lazy(() => import("@/checkout/Checkout"));

interface AppProps {
  theme: Theme;
  /** Who is signed in. */
  customer?: string;
}

export default function App({ theme, customer }: AppProps) {
  return (
    <ThemeContext.Provider value={theme}>
      <Header title="Tea Shop" customer={customer} />
      <Suspense fallback={<Spinner />}>
        <Routes>
          <Route path="/" element={<TeaList />} />
          <Route path="/checkout" element={<Checkout />} />
        </Routes>
      </Suspense>
    </ThemeContext.Provider>
  );
}

function Spinner() {
  return <p role="status">Loading…</p>;
}
"#;
const REACT_CARD: &str = r#"import { memo, useContext, useState } from "react";
import { ThemeContext } from "@/theme";
import { Button } from "@/ui/Button";
import { Price, type PriceProps } from "@/ui/Price";

export interface TeaCardProps extends PriceProps {
  name: string;
  origin?: string;
  onBuy(name: string): void;
}

export const TeaCard = memo(({ name, origin = "China", onBuy, ...price }: TeaCardProps) => {
  const theme = useContext(ThemeContext);
  const [open, setOpen] = useState(false);
  return (
    <article className={theme}>
      <h2 onClick={() => setOpen(!open)}>{name}</h2>
      {open && <p>{origin}</p>}
      <Price {...price} />
      <Button label="Buy" onPress={() => onBuy(name)} />
    </article>
  );
});
"#;

/// The Components window on a small React application: the tree, one
/// component with everything known of it, and the diagram.
fn react(theme: &str) {
    use ide_core::components::{REACT, SHOW, SHOW_THIS, VIEW};
    let ws = themed(theme)
        .file(
            "package.json",
            "{\n  \"name\": \"tea-shop\",\n  \"dependencies\": {\n    \"react\": \"^19.2.0\",\n    \"react-dom\": \"^19.2.0\",\n    \"react-router\": \"^7.9.0\"\n  }\n}\n",
        )
        .file(
            "tsconfig.json",
            "{\n  \"compilerOptions\": {\n    \"jsx\": \"react-jsx\",\n    \"paths\": { \"@/*\": [\"./src/*\"] }\n  }\n}\n",
        )
        .file("src/main.tsx", "import { createRoot } from \"react-dom/client\";\nimport App from \"./App\";\n\ncreateRoot(document.body).render(<App theme=\"light\" />);\n")
        .file("src/App.tsx", REACT_APP)
        .file("src/theme.ts", "import { createContext } from \"react\";\n\nexport type Theme = \"light\" | \"dark\";\nexport const ThemeContext = createContext<Theme>(\"light\");\n")
        .file("src/layout/Header.tsx", "import { useContext } from \"react\";\nimport { ThemeContext } from \"@/theme\";\nimport { Button } from \"@/ui/Button\";\n\nexport function Header({ title, customer }: { title: string; customer?: string }) {\n  const theme = useContext(ThemeContext);\n  return <header className={theme}>{title}{customer ? <b>{customer}</b> : <Button label=\"Sign in\" />}</header>;\n}\n")
        .file("src/teas/TeaCard.tsx", REACT_CARD)
        .file("src/teas/TeaList.tsx", "import { useTeas } from \"./useTeas\";\nimport { TeaCard } from \"./TeaCard\";\n\nexport function TeaList() {\n  const teas = useTeas();\n  return <ul>{teas.map(t => <TeaCard key={t.name} {...t} />)}</ul>;\n}\n")
        .file("src/teas/useTeas.ts", "export const useTeas = () => [];\n")
        .file("src/teas/TeaCard.stories.tsx", "import type { Meta } from \"@storybook/react-vite\";\nimport { TeaCard } from \"./TeaCard\";\n\nexport default { component: TeaCard } satisfies Meta<typeof TeaCard>;\nexport const Plain = { args: { name: \"Sencha\", cents: 900 } };\nexport const Expensive = { args: { name: \"Gyokuro\", cents: 4900 } };\n")
        .file("src/checkout/Checkout.tsx", "import { Button } from \"@/ui/Button\";\nimport { Price } from \"@/ui/Price\";\n\nexport default function Checkout() {\n  return <form><Price cents={1200} /><Button label=\"Pay\" /></form>;\n}\n")
        .file("src/ui/Button.tsx", "export const Button = ({ label, onPress }: { label: string; onPress?(): void }) => (\n  <button onClick={onPress}>{label}</button>\n);\n")
        .file("src/ui/Price.tsx", "export interface PriceProps {\n  cents: number;\n  currency?: \"EUR\" | \"GBP\";\n}\n\nexport function Price({ cents, currency = \"EUR\" }: PriceProps) {\n  return <span>{(cents / 100).toFixed(2)} {currency}</span>;\n}\n\nexport function OldPrice({ cents }: PriceProps) {\n  return <s>{cents}</s>;\n}\n");
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(REACT, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("src/App.tsx"));
    wait_long(&mut h, "the project model", |app| {
        !app.ide.component_projects().is_empty()
    });
    command(&mut h, SHOW);
    wait_long(&mut h, "the components", |app| {
        app.ide.components().is_some()
    });
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    for row in ["TeaList, handed on", "TeaCard, for each of several"] {
        h.get_by_label(row).click();
        settle(&mut h);
    }
    shoot(&mut h, "guides/react/tree", theme);

    open_file(&mut h, &ws.path("src/teas/TeaCard.tsx"));
    settle(&mut h);
    let doc = h.state().active().unwrap();
    let at = REACT_CARD.find("TeaCard = memo").unwrap();
    let caret = ide_core::text::Selection::caret(at);
    h.state_mut().ide.set_selection(doc, caret);
    command(&mut h, SHOW_THIS);
    settle(&mut h);
    h.get_by_label("Only TeaCard");
    shoot(&mut h, "guides/react/component", theme);

    h.get_by_label("Show Diagram").click();
    wait_long(&mut h, "the diagram", |app| {
        app.ide.drawn_architecture().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/react/diagram", theme);
}

const STYLE_TOKENS: &str = r#"@layer reset, base, parts;

:root {
  /* What the shop is painted with. */
  --tea-green: #4d7c0f;
  --tea-gold: hsl(41 92% 42%);
  --ink: #1f2937;
  --paper: #fffbf2;
  --accent: var(--tea-green);
  --link: color-mix(in srgb, var(--accent), var(--ink) 20%);

  --space: 0.5rem;
  --space-wide: calc(var(--space) * 3);
  --radius: 10px;

  --font-body: "Source Sans 3", system-ui, sans-serif;
  --shadow-card: 0 1px 3px rgb(0 0 0 / 20%);
  --quick: 120ms;
  --old-width: 960px;
}

@media (prefers-color-scheme: dark) {
  :root {
    --ink: #f3f4f6;
    --paper: #1c1917;
    --accent: #a3e635;
  }
}
"#;

const STYLE_SHOP: &str = r#"@import "./tokens.css" layer(base);
@import "./print.css" print;

@layer parts {
  .card {
    color: var(--ink);
    background: var(--paper);
    border-radius: var(--radius);
    padding: var(--space) var(--space-wide);
    box-shadow: var(--shadow-card);
    transition: transform var(--quick);
  }

  .card:hover { transform: translateY(-2px); }

  .price { color: var(--accent); margin-top: var(--spacing); }

  .badge-new { background: var(--tea-gold); }

  .ribbon { display: none; }
}

@media (width >= 48rem) {
  .card { padding: var(--space-wide); }
}
"#;

const TEA_PAGE: &str = r##"<!doctype html>
<html lang="en">
<head>
  <title>Tea shop</title>
  <meta name="viewport" content="width=device-width, maximum-scale=1">
</head>
<body>
  <h1>Tea shop</h1>
  <nav>
    <a href="/"><img src="logo.svg"></a>
    <a href="/basket">Basket</a>
  </nav>
  <h3>Sencha</h3>
  <img src="sencha.jpg">
  <p style="color: #b8c2a8; background: #fffbf2">9.00 for 100 g</p>
  <form>
    <input type="search" placeholder="Find a tea">
    <button><svg viewBox="0 0 8 8"><path d="M0 4h8"/></svg></button>
  </form>
  <div onclick="more()">Show more teas</div>
</body>
</html>
"##;

/// Sorite Accessibility Lens (P4E-046): what an open page is told, and a
/// whole folder with the finding that is chosen.
fn accessibility(theme: &str) {
    use ide_core::accessibility::{EXTENSION, SHOW, VIEW};
    let ws = themed(theme)
        .file("index.html", TEA_PAGE)
        .file("src/Basket.tsx", "export function Basket({ items }: { items: string[] }) {\n  return (\n    <section aria-labelledby=\"basket\">\n      <h2 id=\"basket\">Basket</h2>\n      {items.map((item) => (\n        <li key={item}>\n          {item} <button aria-lable={`Remove ${item}`}><img src=\"bin.svg\" alt=\"\" /></button>\n        </li>\n      ))}\n      <div role=\"checkbox\">Gift wrap</div>\n    </section>\n  );\n}\n")
        .file("src/Filter.vue", "<template>\n  <form>\n    <label>Kind <select v-model=\"kind\"></select></label>\n    <input type=\"range\" v-model=\"price\">\n    <!-- a11y-ignore image-alt: The figure's caption says it -->\n    <img src=\"scale.svg\">\n  </form>\n</template>\n");
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(EXTENSION, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("index.html"));
    command(&mut h, SHOW);
    wait_long(&mut h, "the look at the folder", |app| {
        app.ide.accessibility_audit().is_some()
    });
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    shoot(&mut h, "guides/accessibility-lens/folder", theme);

    h.get_by_label("This image has no alt text., index.html:14")
        .click();
    settle(&mut h);
    let doc = h.state().active().unwrap();
    let at = TEA_PAGE.find("<img src=\"sencha").unwrap();
    let caret = ide_core::text::Selection::caret(at + 2);
    h.state_mut().ide.set_selection(doc, caret);
    settle(&mut h);
    shoot(&mut h, "guides/accessibility-lens/finding", theme);
}

const TEA_FEATURE: &str = r#"@shop
Feature: Basket
  What somebody takes home has to be what they pay for.

  Background:
    Given an empty basket

  Scenario: One kind of tea
    When I add 2 packets of "Sencha"
    Then the basket costs 18.00
    And it is packed as a gift

  @slow
  Scenario Outline: Less for many
    When I add <count> packets of "<tea>"
    Then the basket costs <price>

    Examples:
      | count | tea    | price |
      | 10    | Sencha | 81.00 |
      | 20    | Assam  | 99.00 |
"#;

const TEA_STEPS: &str = r#"import { Given, When, Then } from '@cucumber/cucumber';
import assert from 'node:assert/strict';

import { Basket } from '../src/basket';

let basket: Basket;

Given('an empty basket', function () {
  basket = new Basket();
});

When('I add {int} packet(s) of {string}', function (count: number, tea: string) {
  basket.add(tea, count);
});

Then('the basket costs {float}', function (price: number) {
  assert.equal(basket.price(), price);
});

Then('the basket is empty', function () {
  assert.equal(basket.count(), 0);
});
"#;

/// Sorite Cucumber / Gherkin (P4E-060): a feature file with a step that has
/// no definition, and what a step means.
fn gherkin(theme: &str) {
    use ide_core::gherkin::{EXTENSION, SHOW, VIEW};
    let ws = themed(theme)
        .file("package.json", "{\n  \"name\": \"tea\"\n}\n")
        .file("features/basket.feature", TEA_FEATURE)
        .file("features/basket.steps.ts", TEA_STEPS);
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(EXTENSION, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("features/basket.feature"));
    command(&mut h, SHOW);
    wait_long(&mut h, "the steps", |app| {
        let doc = app.active().and_then(|d| app.ide.document(d));
        doc.is_some_and(|d| !d.diagnostics.is_empty())
    });
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    h.get_by_label("And it is packed as a gift, no definition, line 11")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/gherkin/missing", theme);

    h.get_by_label("Definitions").click();
    settle(&mut h);
    h.get_by_label("features/basket.steps.ts, 4").click();
    settle(&mut h);
    h.get_by_label("When I add {int} packet(s) of {string}, 2 steps, line 12")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/gherkin/definitions", theme);
}

const SHOP_EN: &str = r#"{
  "basket": {
    "title": "Your basket",
    "empty": "There is nothing in it yet.",
    "count": "{{count}} teas",
    "total": "Total: {{sum}}"
  },
  "checkout": {
    "pay": "Pay now",
    "gift": "Pack it as a gift",
    "thanks": "Thank you, {{name}}!"
  },
  "oldOffer": "Two for one"
}
"#;

const SHOP_DE: &str = r#"{
  "basket": {
    "title": "Dein Warenkorb",
    "empty": "Hier ist noch nichts.",
    "count": "{{count}} Tees",
    "total": "Summe: {{summe}}"
  },
  "checkout": {
    "pay": "Jetzt bezahlen",
    "thanks": "Danke, {{name}}!"
  }
}
"#;

const SHOP_FR: &str = r#"{
  "basket": {
    "title": "Votre panier",
    "empty": "Il est encore vide.",
    "count": "{{count}} th\u00e9s",
    "total": "Total : {{sum}}"
  },
  "checkout": {
    "pay": "Payer",
    "gift": "Emballage cadeau",
    "thanks": "Merci, {{name}} !"
  }
}
"#;

const SHOP_TSX: &str = r#"import { useTranslation } from 'react-i18next';

export function Checkout({ name, sum }: { name: string; sum: string }) {
  const { t } = useTranslation();
  return (
    <section>
      <h1>{t('basket.title')}</h1>
      <p>{t('basket.total', { sum })}</p>
      <label>
        <input type="checkbox" /> {t('checkout.gift')}
      </label>
      <button>{t('checkout.pay')}</button>
      <p>{t('checkout.thanks', { name })}</p>
    </section>
  );
}
"#;

/// Sorite Localization (P4E-022): a key that one language has no text for,
/// and a placeholder that is not the same.
fn localization(theme: &str) {
    use ide_core::localization::{EXTENSION, SHOW, VIEW};
    let ws = themed(theme)
        .file("package.json", "{\n  \"name\": \"tea\"\n}\n")
        .file("locales/en.json", SHOP_EN)
        .file("locales/de.json", SHOP_DE)
        .file("locales/fr.json", SHOP_FR)
        .file("src/checkout.tsx", SHOP_TSX);
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(EXTENSION, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("locales/de.json"));
    wait_long(&mut h, "the marks", |app| {
        let doc = app.active().and_then(|d| app.ide.document(d));
        doc.is_some_and(|d| !d.diagnostics.is_empty())
    });
    command(&mut h, SHOW);
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    // A tab of the same dock has this name too.
    let problems = h.get_all_by_label("Problems").last();
    problems.unwrap().click();
    settle(&mut h);
    let wrong = "basket.total, Total: {{sum}}, de: {{sum}} is not in this text, and {{summe}} has no value here.";
    h.get_by_label(wrong).click();
    settle(&mut h);
    shoot(&mut h, "guides/localization/editor", theme);

    h.get_by_label("All").click();
    h.state_mut().translations.filter = "checkout".into();
    settle(&mut h);
    h.get_by_label("checkout.gift, Pack it as a gift, No text")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/localization/table", theme);
}

/// Sorite CSS Explorer (P4E-045): the variables, one of them, and the
/// classes that nobody was found to use.
fn css_explorer(theme: &str) {
    use ide_core::stylesheets::{EXTENSION, SHOW, SHOW_THIS, VIEW};
    let ws = themed(theme)
        .file("styles/tokens.css", STYLE_TOKENS)
        .file("styles/shop.css", STYLE_SHOP)
        .file("styles/print.css", ".card { box-shadow: none; }\n.no-print { display: none; }\n")
        .file("index.html", "<!doctype html>\n<link rel=\"stylesheet\" href=\"styles/shop.css\">\n<main style=\"font-family: var(--font-body)\">\n  <article class=\"card\">\n    <h2>Sencha</h2>\n    <p class=\"price\">9.00</p>\n  </article>\n  <nav class=\"no-print\"><a style=\"color: var(--link)\" href=\"/basket\">Basket</a></nav>\n</main>\n")
        .file("shop.js", "export function mark(card, kind) {\n  card.classList.add(`badge-${kind}`);\n  card.style.setProperty(\"--accent\", kind === \"new\" ? \"#b45309\" : \"#4d7c0f\");\n}\n");
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    h.state_mut()
        .ide
        .set_extension_enabled(EXTENSION, true)
        .unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("styles/tokens.css"));
    command(&mut h, SHOW);
    wait_long(&mut h, "the style sheets", |app| {
        app.ide.style_sheets().is_some()
    });
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    shoot(&mut h, "guides/css-explorer/variables", theme);

    let doc = h.state().active().unwrap();
    let at = STYLE_TOKENS.find("--accent").unwrap();
    let caret = ide_core::text::Selection::caret(at + 4);
    h.state_mut().ide.set_selection(doc, caret);
    command(&mut h, SHOW_THIS);
    settle(&mut h);
    h.get_by_label("Only --accent");
    shoot(&mut h, "guides/css-explorer/variable", theme);

    h.get_by_label("Show All").click();
    settle(&mut h);
    h.get_by_label("Classes").click();
    settle(&mut h);
    open_file(&mut h, &ws.path("styles/shop.css"));
    settle(&mut h);
    shoot(&mut h, "guides/css-explorer/classes", theme);
}

const PARCEL_FORMAT: &str = r#"//! `parcels.dat`: a header and then one record after the other, all numbers
//! with their smallest byte first.

/// The first bytes of every file.
pub const MAGIC: &[u8; 8] = b"PARCELS\x01";

pub struct Record {
    pub number: u32,
    pub grams: u32,
    pub price: f32,
    /// As long as the byte before it says.
    pub receiver: String,
}
"#;

fn parcel_file(records: &[(u32, u32, f32, &str)]) -> Vec<u8> {
    let mut out = b"PARCELS\x01".to_vec();
    out.extend((records.len() as u32).to_le_bytes());
    for (number, grams, price, receiver) in records {
        out.extend(number.to_le_bytes());
        out.extend(grams.to_le_bytes());
        out.extend(price.to_le_bytes());
        out.push(receiver.len() as u8);
        out.extend(receiver.as_bytes());
    }
    out
}

/// Hex Editor (P4E-058): a data file with a name that was found, and the
/// same file beside an older one.
fn hex_editor(theme: &str) {
    use ide_core::hex_view::EXTENSION;
    use ide_workbench::model::shell::TabKey;
    let names = [
        "Ada Byron",
        "Grace Hopper",
        "Edsger Dijkstra",
        "Barbara Liskov",
        "Ken Thompson",
        "Frances Allen",
        "Dennis Ritchie",
        "Radia Perlman",
        "John Backus",
        "Karen Jones",
        "Niklaus Wirth",
        "Jean Sammet",
        "Tony Hoare",
        "Adele Goldberg",
        "Donald Knuth",
        "Mary Hawes",
        "Robin Milner",
        "Betty Holberton",
        "Alan Kay",
        "Kathleen Booth",
        "Peter Landin",
        "Evelyn Boyd",
        "John McCarthy",
        "Joan Clarke",
        "Dana Scott",
    ];
    let mut records: Vec<(u32, u32, f32, &str)> = (names.iter().enumerate())
        .map(|(n, name)| (1001 + n as u32, 180 + 137 * n as u32, 4.8 + n as f32, *name))
        .collect();
    let old = parcel_file(&records);
    records[3].1 = 2_500;
    records.insert(5, (1_090, 320, 9.6, "Hedy Lamarr"));
    let ws = themed(theme)
        .file(
            "Cargo.toml",
            "[package]\nname = \"parcels\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .file("src/lib.rs", PARCEL_FORMAT);
    std::fs::create_dir_all(ws.path("data")).unwrap();
    std::fs::write(ws.path("data/parcels.dat"), parcel_file(&records)).unwrap();
    std::fs::write(ws.path("data/yesterday.dat"), old).unwrap();
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().open_bytes(&ws.path("data/parcels.dat"));
    let Some(TabKey::Bytes(id)) = h.state().shell.active_tab() else {
        panic!("the file has no tab");
    };
    let page = h.state_mut().hex.page(id, 0);
    page.kind = ide_workbench::model::hex_view::Kind::Text;
    page.find = "Barbara".into();
    settle(&mut h);
    h.get_by_label("Find Next").click();
    wait_long(&mut h, "the name", |app| {
        app.ide.bytes(id).is_some_and(|b| b.found().is_some())
    });
    settle(&mut h);
    shoot(&mut h, "guides/hex-editor/bytes", theme);

    (h.state_mut()
        .ide
        .compare_bytes(id, &ws.path("data/yesterday.dat")))
    .unwrap();
    wait_long(&mut h, "the comparison", |app| {
        app.ide.bytes(id).is_some_and(|b| b.doing().is_none())
    });
    settle(&mut h);
    h.get_by_label("Next Difference").click();
    settle(&mut h);
    h.get_by_label("3 of 3: 24 bytes only here");
    shoot(&mut h, "guides/hex-editor/compare", theme);
}

const BINARY_PRICES: &str = r#"//! What a parcel costs.

/// Cents for a parcel of `grams`.
pub fn postage(grams: u32, express: bool) -> u32 {
    let base = match grams {
        0..=250 => 480,
        251..=1000 => 960,
        _ => 1480 + grams / 100,
    };
    if express { base * 2 } else { base }
}
"#;

const BINARY_MAIN: &str = r#"use std::collections::BTreeMap;

fn main() {
    let mut parcels: BTreeMap<String, u32> = BTreeMap::new();
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let Some((name, grams)) = line.split_once(',') else {
            continue;
        };
        parcels.insert(name.to_owned(), grams.trim().parse().unwrap_or(0));
    }
    for (name, grams) in &parcels {
        println!("{name}: {}", prices::postage(*grams, false));
    }
}
"#;

/// A crate with a table and its own functions, for the second build.
const BINARY_ZONES: &str = r#"//! Delivery zones by postcode.

static ZONES: [[u16; 64]; 128] = [[3; 64]; 128];

/// The zone of a postcode.
#[inline(never)]
pub fn zone_of(postcode: u32) -> u16 {
    ZONES[(postcode / 100 % 128) as usize][(postcode % 64) as usize]
}

/// The days that a parcel needs between two postcodes.
#[inline(never)]
pub fn days(from: u32, to: u32) -> Result<u16, String> {
    let (a, b) = (zone_of(from), zone_of(to));
    if a == 0 || b == 0 {
        return Err(format!("nobody delivers from {from} to {to}"));
    }
    Ok(1 + a.abs_diff(b) + u16::from(from / 1000 != to / 1000))
}
"#;

/// Binary Explorer (P4E-012) on a real release build, and the same program
/// after a crate was added.
fn binary_explorer(theme: &str) {
    use ide_core::binary_explorer::EXTENSION;
    let krate = |name: &str, more: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}")
    };
    let prices = "\n[workspace]\n\n[dependencies]\nprices = { path = \"prices\" }\n";
    let ws = themed(theme)
        .file("Cargo.toml", &krate("parcels", prices))
        .file("src/main.rs", BINARY_MAIN)
        .file("prices/Cargo.toml", &krate("prices", ""))
        .file("prices/src/lib.rs", BINARY_PRICES)
        .file("zones/Cargo.toml", &krate("zones", ""))
        .file("zones/src/lib.rs", BINARY_ZONES);
    let build = || {
        let built = std::process::Command::new("cargo")
            .args(["build", "--release", "--offline", "--quiet"])
            .current_dir(&ws.root)
            .env("CARGO_TARGET_DIR", ws.path("target"))
            .status();
        assert!(built.unwrap().success());
    };
    build();
    let app = ws.path("target/release/parcels");
    let mut h = launch(&ws, ws.root.clone(), SIZE);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut().explore_binary(&app);
    wait_long(&mut h, "the program", |app| app.ide.binary().is_some());
    settle(&mut h);
    h.get_by_label_contains("prices, ");
    shoot(&mut h, "guides/binary-explorer/sizes", theme);

    std::fs::write(
        ws.path("Cargo.toml"),
        krate(
            "parcels",
            &format!("{prices}zones = {{ path = \"zones\" }}\n"),
        ),
    )
    .unwrap();
    let main = BINARY_MAIN.replace(
        "prices::postage(*grams, false));",
        "prices::postage(*grams, false));\n        println!(\"{:?} days\", zones::days(2000, *grams));",
    );
    std::fs::write(ws.path("src/main.rs"), main).unwrap();
    build();
    h.state_mut().ide.explore_binary_again().unwrap();
    wait_long(&mut h, "the comparison", |app| {
        app.ide.binary_comparison().is_some()
    });
    settle(&mut h);
    h.get_by_label_contains("zones, +").click();
    settle(&mut h);
    shoot(&mut h, "guides/binary-explorer/grew", theme);
}

const LAB_BASKET: &str = r#"import time


class Basket:
    items = []

    def add(self, name, price):
        self.items.append((name, price))

    def total(self):
        return sum(price for _, price in self.items)


def discounted(total, percent):
    return round(total * (100 - percent) / 100, 2)


def report(basket):
    time.sleep(0.02)
    return f"{len(basket.items)} items"
"#;
const LAB_TESTS: &str = r#"import pytest

from shop.basket import Basket, discounted, report


def test_adds_a_price():
    basket = Basket()
    basket.add("tea", 4)
    assert ("tea", 4) in basket.items


def test_new_basket_is_empty():
    assert Basket().items == []


@pytest.mark.parametrize(
    ("total", "percent", "expected"),
    [(100, 10, 90), (50, 0, 50), (19.99, 15, 16.99), (0.05, 50, 0.02)],
)
def test_discount(total, percent, expected):
    assert discounted(total, percent) == expected


def test_report():
    assert "items" in report(Basket())
"#;

const LENS_ORDERS: &str = r#""""What an order costs."""

FREE_FROM = 50


def delivery(total, country):
    if total >= FREE_FROM:
        return 0
    if country == "AU":
        return 8
    return 15


def discount(total, code):
    if code == "WELCOME":
        return total * 0.1
    if code == "STAFF":
        return total * 0.3
    return 0


def to_pay(total, country, code=None):
    reduced = total - discount(total, code)
    return reduced + delivery(reduced, country)
"#;

const LENS_TESTS: &str = r#"from shop.orders import discount, to_pay


def test_small_orders_pay_for_delivery():
    assert to_pay(20, "AU") == 28


def test_large_orders_do_not():
    assert to_pay(80, "AU") == 80


def test_welcome_code():
    assert to_pay(100, "AU", "WELCOME") == 90


def test_staff_code():
    assert discount(100, "STAFF") == 30
"#;

/// Coverage Lens (P4E-049): the line at the caret with the tests that ran
/// it, from a real pytest run under coverage.py, and a second run without
/// one of the tests, compared with the first.
fn coverage_lens(theme: &str) {
    use ide_core::coverage::CoverageRunState;
    use ide_workbench::model::coverage_line::EXTENSION;
    let ws = themed(theme)
        .file(
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\".\"]\n\n[tool.coverage.run]\nsource = [\"shop\"]\n",
        )
        .file("shop/__init__.py", "")
        .file("shop/orders.py", LENS_ORDERS)
        .file("tests/test_orders.py", LENS_TESTS);
    let mut h = launch_trusted_sized(&ws, TALL);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    open_file(&mut h, &ws.path("shop/orders.py"));
    wait_long(&mut h, "the discovered tests", |app| {
        let mut projects = app.ide.test_projects().into_iter();
        projects.any(|p| p.scanned && p.tests == 4)
    });
    let project = h.state().ide.test_projects()[0].id.clone();
    let cover = |h: &mut Harness<'static, SoriteApp>| {
        let all = ide_core::languages::testing::TestSelection::All;
        let run = h.state_mut().ide.run_tests_with_coverage(&project, all);
        let run = run.unwrap();
        wait_long(h, "the coverage", |app| {
            let run = app.ide.coverage_run(run);
            run.is_some_and(|r| r.state == CoverageRunState::Ready)
        });
        run
    };
    let first = cover(&mut h);
    h.state_mut().show_view("tests");
    let doc = h.state().active().unwrap();
    h.state_mut().ide.go_to_line(doc, 9, None);
    settle(&mut h);
    command(&mut h, "coverage.atCaret");
    settle(&mut h);
    h.get_by_label("Coverage of line 9");
    h.get_by_label("tests/test_orders.py::test_small_orders_pay_for_delivery");
    shoot(&mut h, "guides/coverage-lens/line", theme);

    h.key_press(egui::Key::Escape);
    let fewer = LENS_TESTS
        .split("\n\n\ndef test_staff_code")
        .next()
        .unwrap();
    std::fs::write(ws.path("tests/test_orders.py"), format!("{fewer}\n")).unwrap();
    cover(&mut h);
    h.state_mut().ide.set_coverage_baseline(Some(first));
    h.state_mut().ide.go_to_line(doc, 17, None);
    settle(&mut h);
    shoot(&mut h, "guides/coverage-lens/lost", theme);
}

/// A tea shop with reports of its builds, and one of them open.
fn build_reports_shop(theme: &str, open: &[&str]) -> (Workspace, Harness<'static, SoriteApp>) {
    let ws = Workspace::new()
        .settings(&format!(
            "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.build-detective\"]\n"
        ))
        .file("Cargo.toml", "[workspace]\nmembers = [\"app\", \"one\", \"two\"]\nresolver = \"3\"\n")
        .file("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\none = { path = \"../one\" }\ntwo = { path = \"../two\" }\n")
        .file("app/src/main.rs", "fn main() {\n    println!(\"{}\", two::two() + one::one());\n}\n")
        .file("one/Cargo.toml", "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
        .file("one/src/lib.rs", "pub fn one() -> u32 {\n    1\n}\n")
        .file("two/Cargo.toml", "[package]\nname = \"two\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\none = { path = \"../one\" }\n")
        .file("two/src/lib.rs", "pub fn two() -> u32 {\n    one::one() + 1\n}\n");
    let real = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/build-tools/build-detective/tests/real");
    std::fs::create_dir_all(ws.path("reports")).unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("app/src/main.rs"));
    for (from, to) in open.iter().zip(["before", "after"]) {
        let end = from.rsplit('.').next().unwrap();
        let name = match open.len() {
            1 => format!("reports/build.{end}"),
            _ => format!("reports/{to}.{end}"),
        };
        std::fs::copy(real.join(from), ws.path(&name)).unwrap();
        h.state_mut().open_build_report(&ws.path(&name));
        wait_until(&mut h, "the report", |app| !app.ide.reading_build_report());
    }
    settle(&mut h);
    (ws, h)
}

/// What set the end of a build of Cargo, and what took long.
fn build_report_cargo(theme: &str) {
    let (_ws, mut h) = build_reports_shop(theme, &["cargo-cold.html"]);
    shoot(&mut h, "guides/build-reports/report", theme);
}

/// Why MSBuild built targets again.
fn build_report_why(theme: &str) {
    let (_ws, mut h) = build_reports_shop(theme, &["warm.binlog"]);
    h.get_by_label("Tasks").click();
    settle(&mut h);
    h.get_by_label_contains("What Took Long").click();
    settle(&mut h);
    shoot(&mut h, "guides/build-reports/why", theme);
}

/// Two builds beside each other.
fn build_report_compare(theme: &str) {
    let (_ws, mut h) = build_reports_shop(theme, &["cargo-cold.html", "cargo-warm.html"]);
    let before = h.state().ide.build_reports()[1].id;
    h.state_mut().build_reports.with = Some(before);
    settle(&mut h);
    shoot(&mut h, "guides/build-reports/compare", theme);
}

/// A build that failed: where.
fn build_report_failed(theme: &str) {
    let (_ws, mut h) = build_reports_shop(theme, &["broken.binlog"]);
    h.get_by_label_contains("What Took Long").click();
    settle(&mut h);
    h.get_by_label_contains("Why It Was Built Again").click();
    settle(&mut h);
    shoot(&mut h, "guides/build-reports/failed", theme);
}

const HEALTH_PRICES: &str = r#""""What a tea costs."""


def price(tea, grams, guest, day):
    if tea is None or grams <= 0:
        return 0
    base = tea.price * grams / 100
    if guest.member and guest.years > 5:
        base = base * 0.8
    elif guest.member:
        base = base * 0.9
    if day.weekday == "monday" and not tea.rare:
        base = base - 1
    if tea.rare and grams > 250:
        base = base + 2 if guest.member else base + 4
    for voucher in guest.vouchers:
        if voucher.tea == tea.name or voucher.any_tea:
            if voucher.ends >= day.date:
                base = base - voucher.worth
    if base < 0:
        return 0
    return round(base, 2)
"#;

const HEALTH_COPY: &str = r#"
    lines = []
    total = 0
    for item in basket.items:
        cost = price(item.tea, item.grams, guest, day)
        total = total + cost
        lines.append(f"{item.tea.name:<20} {item.grams:>5} g {cost:>8.2f}")
    lines.append("-" * 36)
    lines.append(f"{'Together':<28}{total:>8.2f}")
    tax = total - total / 1.1
    lines.append(f"{'With tax of':<28}{tax:>8.2f}")
    return "\n".join(lines)
"#;

const HEALTH_TESTS: &str = r#"from types import SimpleNamespace as Some

from shop.prices import price

GUEST = Some(member=False, years=0, vouchers=[])
DAY = Some(weekday="friday", date=7)


def test_nothing_costs_nothing():
    assert price(None, 100, GUEST, DAY) == 0


def test_a_bag_of_assam():
    assam = Some(name="Assam", price=6, rare=False)
    assert price(assam, 100, GUEST, DAY) == 6
"#;

/// Code Health (P4E-004): a tea shop with a history, and coverage from a
/// real pytest run.
fn code_health(theme: &str) {
    use ide_core::code_health::{EXTENSION, SHOW};
    use ide_core::coverage::CoverageRunState;
    let module = |about: &str, name: &str| {
        format!(
            "\"\"\"{about}\"\"\"\n\nfrom shop.prices import price\n\n\ndef {name}(basket, guest, day):{HEALTH_COPY}"
        )
    };
    let ws = themed(theme)
        .file(
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\".\"]\n\n[tool.coverage.run]\nsource = [\"shop\"]\n",
        )
        .file(".gitignore", "__pycache__/\n.coverage\n.pytest_cache/\n")
        .file("shop/__init__.py", "")
        .file("shop/prices.py", HEALTH_PRICES)
        .file("shop/receipt.py", &module("The receipt of a guest.", "receipt"))
        .file("shop/offer.py", &module("An offer that is sent by mail.", "offer"))
        .file("shop/teas.py", "\"\"\"The teas.\"\"\"\n\nTEAS = [\"Assam\", \"Sencha\", \"Rooibos\"]\n")
        .file("tests/test_prices.py", HEALTH_TESTS);
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Open the shop"]);
    for n in 0..13 {
        let text = HEALTH_PRICES.replace("> 250", &format!("> {}", 120 + 10 * n));
        std::fs::write(ws.path("shop/prices.py"), text).unwrap();
        git(
            &ws.root,
            &["commit", "-q", "-am", "Another limit for rare teas"],
        );
    }
    let mut h = launch_trusted_sized(&ws, TALL);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    open_file(&mut h, &ws.path("shop/prices.py"));
    wait_long(&mut h, "the discovered tests", |app| {
        let mut projects = app.ide.test_projects().into_iter();
        projects.any(|p| p.scanned && p.tests == 2)
    });
    let project = h.state().ide.test_projects()[0].id.clone();
    let all = ide_core::languages::testing::TestSelection::All;
    let run = h.state_mut().ide.run_tests_with_coverage(&project, all);
    let run = run.unwrap();
    wait_long(&mut h, "the coverage", |app| {
        let run = app.ide.coverage_run(run);
        run.is_some_and(|r| r.state == CoverageRunState::Ready)
    });
    command(&mut h, SHOW);
    wait_long(&mut h, "the measures", |app| {
        app.ide.code_health().is_some()
    });
    settle(&mut h);
    h.get_by_label_contains("shop/prices.py, many decisions")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/code-health/files", theme);

    h.get_by_label_contains("Copied code: 1 piece").click();
    settle(&mut h);
    h.get_by_label_contains("2 places: ").click();
    settle(&mut h);
    h.get_by_label_contains("shop/offer.py, lines").click();
    settle(&mut h);
    shoot(&mut h, "guides/code-health/copies", theme);
}

const CHECKS_PRICES: &str = r#""""What a tea costs."""


def price(tea, grams):
    """The price of a bag in euros.

    Args:
        tea: the tea that is bought
        grams: how much of it
        currency: the currency of the guest
    """
    return round(tea.price * grams / 100, 2)


def rebate(guest):
    """What a guest gets off a basket, as a part of its price."""
    return 0.1 if guest.member else 0


class Basket:
    """What a guest takes home."""

    def __init__(self):
        self.items = []

    def add(self, tea, grams):
        self.items.append((tea, grams))

    def total(self, guest):
        """What the basket costs, with the rebate of the guest."""
        cost = sum(price(tea, grams) for tea, grams in self.items)
        return cost * (1 - rebate(guest))
"#;

const CHECKS_README: &str = "# Tea shop

Prices are made in [prices.py](shop/prices.py). See [how to order](docs/order.md) and
[the opening hours](#opening-hours).

![The shop](docs/shop.png)

## Open

From nine to six.
";

/// Sorite EF Core (P4E-015): a migration is added with the real tool, which
/// has to be restorable (nuget.org or its cache).
fn entity_framework(theme: &str) {
    use ide_core::migrations::{EXTENSION, SHOW};
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/languages/dotnet/tests/fixtures/migrations");
    let text = |name: &str| std::fs::read_to_string(fixtures.join(name)).unwrap();
    let shop = text("Shop.cs")
        .replace(" public decimal Price { get; set; }", "")
        .replace(
            "public int Grams { get; set; }",
            "public int Grams { get; set; } public string? Note { get; set; }",
        );
    let ws = themed(theme)
        .file(".config/dotnet-tools.json", r#"{"version":1,"isRoot":true,"tools":{"dotnet-ef":{"version":"10.0.0","commands":["dotnet-ef"]}}}"#)
        .file("Shop.slnx", "<Solution>\n  <Project Path=\"App/App.csproj\" />\n  <Project Path=\"Data/Data.csproj\" />\n</Solution>\n")
        .file("App/App.csproj", MIGRATIONS_APP)
        .file("App/Program.cs", "System.Console.WriteLine(\"Tea?\");\n")
        .file("Data/Data.csproj", MIGRATIONS_DATA)
        .file("Data/Shop.cs", &shop)
        .file("Data/Migrations/20270102123513_Initial.cs", &text("Initial.cs"))
        .file("Data/Migrations/20270102123513_Initial.Designer.cs", &text("Initial.Designer.cs"))
        .file("Data/Migrations/ShopContextModelSnapshot.cs", &text("ShopContextModelSnapshot.cs"));
    for args in [&["tool", "restore"][..], &["restore", "Shop.slnx"]] {
        let restored = std::process::Command::new("dotnet")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .expect("the .NET SDK");
        assert!(restored.status.success(), "{restored:?}");
    }
    let mut h = launch_trusted_sized(&ws, TALL);
    for id in [EXTENSION, ide_core::architecture_graphs::EXTENSION] {
        h.state_mut().ide.set_extension_enabled(id, true).unwrap();
    }
    let read = |h: &mut Harness<'static, SoriteApp>| {
        command(h, SHOW);
        wait_long(h, "the migrations", |app| {
            app.ide.migrations().is_some() && !app.ide.reading_migrations()
        });
        settle(h);
    };
    open_file(&mut h, &ws.path("Data/Shop.cs"));
    read(&mut h);
    h.get_by_label("Add…").click();
    settle(&mut h);
    h.get_by_label("Name").focus();
    settle(&mut h);
    h.get_by_label("Name").type_text("NotesInsteadOfPrices");
    settle(&mut h);
    shoot(&mut h, "guides/entity-framework/add", theme);
    h.get_by_label("Run the Tool").click_accesskit();
    frames(&mut h, 2);
    wait_long(&mut h, "the tool", |app| app.ide.migration_ran().is_some());
    settle(&mut h);
    shoot(&mut h, "guides/entity-framework/review", theme);
    h.get_by_label("Apply selected").click();
    settle(&mut h);
    assert!(h.state_mut().ide.save_all().is_empty());
    read(&mut h);
    h.get_by_label_contains("_NotesInsteadOfPrices, ").click();
    settle(&mut h);
    h.get_by_label_contains("Remove column Teas.Price").click();
    settle(&mut h);
    shoot(&mut h, "guides/entity-framework/migrations", theme);
    h.get_by_label("Model").click();
    settle(&mut h);
    h.get_by_label_contains("Shop.Tea, table Teas").click();
    settle(&mut h);
    h.get_by_label("Diagram").click();
    wait_long(&mut h, "the diagram", |app| {
        app.ide.drawn_architecture().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/entity-framework/model", theme);
}

const MIGRATIONS_APP: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><ProjectReference Include="../Data/Data.csproj" />
    <PackageReference Include="Microsoft.EntityFrameworkCore.Design" Version="10.0.0" PrivateAssets="all" /></ItemGroup>
</Project>
"#;

const MIGRATIONS_DATA: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable><ImplicitUsings>enable</ImplicitUsings></PropertyGroup>
  <ItemGroup><PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.0" /></ItemGroup>
</Project>
"#;

/// Sorite Documentation (P4E-008): a tea shop whose documentation is older
/// than its code.
fn documentation_checks(theme: &str) {
    use ide_core::documentation_checks::{CHECK, Doing, EXTENSION, NEW_RECORD};
    let record = |title: &str, state: &str| {
        format!(
            "# {title}\n\n- Status: {state}\n- Date: 2026-11-02\n\n## Context\n\n## Decision\n\n## Consequences\n"
        )
    };
    let ws = themed(theme)
        .file("README.md", CHECKS_README)
        .file("shop/prices.py", CHECKS_PRICES)
        .file("shop/teas.py", "\"\"\"The teas.\"\"\"\n\n\ndef rare(tea):\n    return tea.harvest < 100\n")
        .file("docs/adr/0001-prices-in-euros.md", &record("0001: Keep prices in euros", "Accepted"))
        .file("docs/adr/0002-rebates.md", &record("0002: Give members a rebate", "Accepted"))
        .file("docs/adr/0003-send-by-post.md", &record("0003: Send tea by post", "Proposed"))
        .file("docs/adr/README.md", "# Decisions\n\n| Record | Decision | State |\n|---|---|---|\n| [0001](0001-prices-in-euros.md) | Keep prices in euros | Accepted |\n| [0002](0002-rebates.md) | Give members a rebate | Accepted |\n| [0003](0003-send-by-post.md) | Send tea by post | Proposed |\n");
    let commit = |day: u32, message: &str| {
        let date = format!("2026-12-{day:02}T10:00:00Z");
        git_at(&ws.root, &date, &["add", "."]);
        git_at(&ws.root, &date, &["commit", "-q", "-m", message]);
    };
    git(&ws.root, &["init", "-q"]);
    commit(1, "feat: open the shop");
    git(&ws.root, &["tag", "v1.0"]);
    let text = CHECKS_PRICES
        .replace("def rebate(guest)", "def rebate(guest, day)")
        .replace("rebate(guest))", "rebate(guest, day))")
        .replace("def total(self, guest)", "def total(self, guest, day)");
    std::fs::write(ws.path("shop/prices.py"), &text).unwrap();
    commit(9, "feat(prices)!: rebates depend on the day");
    let text = text.replace("else 0\n", "else 0.0\n");
    std::fs::write(ws.path("shop/prices.py"), &text).unwrap();
    commit(12, "fix(prices): a rebate is always a fraction");
    let mut h = launch_trusted_sized(&ws, TALL);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    open_file(&mut h, &ws.path("shop/prices.py"));
    command(&mut h, CHECK);
    wait_long(&mut h, "the check", |app| {
        app.ide.documentation_check().is_some()
            && app.ide.checking_documentation() == Doing::Nothing
    });
    settle(&mut h);
    h.get_by_label_contains("Signature changed: 2 functions")
        .click();
    settle(&mut h);
    h.get_by_label_contains("rebate in shop/prices.py").click();
    settle(&mut h);
    shoot(&mut h, "guides/documentation-checks/signatures", theme);

    h.get_by_label_contains("Broken links: 3").click();
    settle(&mut h);
    shoot(&mut h, "guides/documentation-checks/links", theme);

    command(&mut h, NEW_RECORD);
    settle(&mut h);
    h.get_by_label("Title").focus();
    settle(&mut h);
    h.get_by_label("Title").type_text("Send tea by bicycle");
    settle(&mut h);
    shoot(&mut h, "guides/documentation-checks/record", theme);
}

const CRASH_MAIN: &str = r#"//! A tea shop whose stock is counted on another thread.

mod stock;

use std::thread;
use std::time::Duration;

fn main() {
    let guests = thread::Builder::new()
        .name("guests".into())
        .spawn(|| thread::sleep(Duration::from_secs(60)))
        .expect("a thread");
    let shelf = stock::Shelf::new(&["Assam", "Sencha", "Rooibos"]);
    for order in [0, 2, 3] {
        println!("{}", serve(&shelf, order));
    }
    guests.join().expect("the guests leave");
}

fn serve(shelf: &stock::Shelf, order: usize) -> String {
    let tea = shelf.take(order);
    format!("A cup of {tea}")
}
"#;

const CRASH_STOCK: &str = r#"//! The teas that are there.

pub struct Shelf {
    teas: Vec<String>,
}

impl Shelf {
    pub fn new(teas: &[&str]) -> Self {
        Self {
            teas: teas.iter().map(|t| t.to_string()).collect(),
        }
    }

    /// The tea with this number on the list.
    pub fn take(&self, number: usize) -> &str {
        &self.teas[number]
    }
}
"#;

/// A tea shop that is built and crashes for real (P4E-055). Its crash file is
/// in `target`.
fn crash_shop(theme: &str) -> Workspace {
    let manifest = "[package]\nname = \"teashop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                    [workspace]\n\n[profile.dev]\npanic = \"abort\"\n";
    let ws = themed(theme)
        .file("Cargo.toml", manifest)
        .file("src/main.rs", CRASH_MAIN)
        .file("src/stock.rs", CRASH_STOCK);
    layout_build(&ws, &[]);
    let run = |before: &str, after: &str| {
        let line = format!("{before} exec ./target/debug/teashop {after}");
        std::process::Command::new("sh")
            .args(["-c", &line])
            .current_dir(&ws.root)
            .env_clear()
            .env("RUST_BACKTRACE", "1")
            .status()
            .unwrap();
    };
    run("ulimit -c unlimited;", "> /dev/null 2>&1");
    run("ulimit -c 0;", "> teashop.log 2>&1");
    assert!(
        ws.path("core").exists(),
        "this needs the core_pattern `core`"
    );
    ws
}

fn crash_window(ws: &Workspace, name: &str) -> Harness<'static, SoriteApp> {
    use ide_core::crash_lab::EXTENSION;
    let mut h = launch(ws, ws.root.clone(), TALL);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("src/stock.rs"));
    h.state_mut().show_crash(&ws.path(name));
    wait_long(&mut h, "the crash", |app| app.ide.crash().is_some());
    settle(&mut h);
    h
}

fn crash_stack(theme: &str) {
    let ws = crash_shop(theme);
    let mut h = crash_window(&ws, "core");
    h.get_by_label_contains("take, stock.rs:16").click();
    settle(&mut h);
    shoot(&mut h, "guides/crash-lab/stack", theme);
}

fn crash_panic(theme: &str) {
    let ws = crash_shop(theme);
    let mut h = crash_window(&ws, "teashop.log");
    h.get_by_label_contains("take, stock.rs:16").click();
    settle(&mut h);
    shoot(&mut h, "guides/crash-lab/panic", theme);
}

/// The program was built again after it crashed.
fn crash_rebuilt(theme: &str) {
    let ws = crash_shop(theme);
    let text = CRASH_MAIN.replace("[0, 2, 3]", "[0, 2, 1]");
    std::fs::write(ws.path("src/main.rs"), text).unwrap();
    layout_build(&ws, &[]);
    let mut h = crash_window(&ws, "core");
    h.get_by_label_contains("programs and libraries").click();
    settle(&mut h);
    shoot(&mut h, "guides/crash-lab/rebuilt", theme);
}

const LAYOUT_MAIN: &str = r#"//! Orders of a tea shop.

/// What the label printer reads, byte for byte.
#[repr(C)]
struct Label {
    priority: bool,
    weight: u32,
    zone: u8,
    parcel: u64,
}

struct Order<'a> {
    paid: bool,
    total: u64,
    cups: u16,
    note: Option<&'a str>,
}

enum Payment {
    Cash,
    Card { number: [u8; 16], month: u8, year: u16 },
    Invoice { due: u64, label: Label },
}

fn main() {
    let order = Order { paid: true, total: 1250, cups: 3, note: Some("no sugar") };
    let label = Label { priority: true, weight: 420, zone: 2, parcel: 77 };
    let ways = [
        Payment::Cash,
        Payment::Card { number: *b"4111111111111111", month: 4, year: 2030 },
        Payment::Invoice { due: 30, label },
    ];
    println!("{} {} {} {:?}", order.paid, order.total, order.cups, order.note);
    for way in &ways {
        match way {
            Payment::Cash => println!("cash"),
            Payment::Card { number, month, year } => println!("{number:?} {month}/{year}"),
            Payment::Invoice { due, label } => {
                println!("{due} {} {}", label.weight, label.parcel);
                println!("{} {}", label.priority, label.zone);
            }
        }
    }
}
"#;

/// A tea shop that is built for real, with one of its types shown in Memory
/// Layout (P4E-056).
fn layout_shop(theme: &str, name: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    use ide_core::memory_layout::{AT_CARET, EXTENSION};
    let manifest = "[package]\nname = \"teashop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                    [workspace]\n\n[profile.release]\nstrip = true\n";
    let ws = themed(theme)
        .file("Cargo.toml", manifest)
        .file("src/main.rs", LAYOUT_MAIN);
    layout_build(&ws, &[]);
    let mut h = launch(&ws, ws.root.clone(), TALL);
    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    frames(&mut h, 2);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.state_mut().show_layouts(&ws.path("target/debug/teashop"));
    wait_long(&mut h, "the program", |app| app.ide.layouts().is_some());
    let doc = h.state().active().unwrap();
    let at = LAYOUT_MAIN
        .find(&format!("{name}<"))
        .or(LAYOUT_MAIN.find(&format!("{name} {{")));
    let caret = ide_core::text::Selection::caret(LAYOUT_MAIN[..at.unwrap()].chars().count() + 1);
    h.state_mut().ide.set_selection(doc, caret);
    command(&mut h, AT_CARET);
    wait_long(&mut h, "the type", |app| {
        (app.ide.picked_layout()).is_some_and(|p| p.new.is_some())
    });
    settle(&mut h);
    (ws, h)
}

fn layout_build(ws: &Workspace, more: &[&str]) {
    let built = std::process::Command::new("cargo")
        .args(["build", "--offline", "--quiet"])
        .args(more)
        .current_dir(&ws.root)
        .env("CARGO_TARGET_DIR", ws.path("target"))
        // The types are only there with all of the debug information.
        .env("CARGO_PROFILE_DEV_DEBUG", "true")
        .status();
    assert!(built.unwrap().success());
}

fn layout_type(theme: &str) {
    let (_ws, mut h) = layout_shop(theme, "Label");
    shoot(&mut h, "guides/memory-layout/type", theme);
}

fn layout_variants(theme: &str) {
    let (_ws, mut h) = layout_shop(theme, "Payment");
    h.get_by_label_contains("Invoice, ").click();
    settle(&mut h);
    shoot(&mut h, "guides/memory-layout/variants", theme);
}

/// The same type after its fields were put in another order.
fn layout_before(theme: &str) {
    let (ws, mut h) = layout_shop(theme, "Label");
    let fields = "    priority: bool,\n    weight: u32,\n    zone: u8,\n    parcel: u64,\n";
    let better = "    parcel: u64,\n    weight: u32,\n    zone: u8,\n    priority: bool,\n";
    let text = LAYOUT_MAIN.replace(fields, better);
    assert_ne!(text, LAYOUT_MAIN);
    std::fs::write(ws.path("src/main.rs"), text).unwrap();
    layout_build(&ws, &[]);
    h.state_mut().ide.show_layouts_again().unwrap();
    wait_long(&mut h, "both", |app| {
        (app.ide.picked_layout()).is_some_and(|p| p.new.is_some() && p.old.is_some())
    });
    settle(&mut h);
    shoot(&mut h, "guides/memory-layout/before", theme);
}

/// A release build, whose debug information was removed.
fn layout_nothing(theme: &str) {
    let (ws, mut h) = layout_shop(theme, "Order");
    h.state_mut().ide.close_layouts();
    layout_build(&ws, &["--release"]);
    h.state_mut()
        .show_layouts(&ws.path("target/release/teashop"));
    wait_long(&mut h, "the answer", |app| {
        app.ide.layout_failure().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/memory-layout/nothing", theme);
}

/// A tea shop with the output of four generators in its build folders, as
/// they wrote it.
fn generated_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let real = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/code-quality/generated-code/tests/real");
    let real = |name: &str| std::fs::read_to_string(real.join(name)).unwrap();
    let ws = Workspace::new().settings(&format!(
        "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.generated-code\"]\n"
    ));
    let razor = real("Index_cshtml.g.cs").replace(
        "/tmp/gen/net/Pages/Index.cshtml",
        &ws.path("web/Pages/Index.cshtml").display().to_string(),
    );
    let obj = "web/obj/Debug/net10.0/generated";
    let razor_at = format!(
        "{obj}/Microsoft.CodeAnalysis.Razor.Compiler/Microsoft.NET.Sdk.Razor.SourceGenerators.\
         RazorSourceGenerator/Pages/Index_cshtml.g.cs"
    );
    let log_at = format!(
        "{obj}/Microsoft.Extensions.Logging.Generators/Microsoft.Extensions.Logging.Generators.\
         LoggerMessageGenerator/LoggerMessage.g.cs"
    );
    let run = "target/debug/build/shop-be0ba3abcb2774bf";
    let ws = ws
        .file("Cargo.toml", "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
        .file("src/main.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/prices.rs\"));\n\nfn main() {\n    println!(\"{}\", PRICES.len());\n}\n")
        .file("prices.txt", "3\n5\n8\n")
        .file("build.rs", "fn main() {\n    println!(\"cargo::rerun-if-changed=prices.txt\");\n}\n")
        .file(&format!("{run}/output"), &real("build-script.txt"))
        .file(&format!("{run}/out/prices.rs"), "pub const PRICES: &[u32] = &[3, 5];\n")
        .file("web/Web.csproj", "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n")
        .file("web/Pages/Index.cshtml", &real("Index.cshtml"))
        .file(&razor_at, &razor)
        .file(&log_at, &real("LoggerMessage.g.cs"))
        .file("java/pom.xml", "<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version></project>\n")
        .file("java/src/main/java/shop/Item.java", "package shop;\n")
        .file("java/target/generated-sources/annotations/shop/ItemMapperImpl.java", &real("ItemMapperImpl.java"));
    for (name, minutes) in [
        ("build.rs", 20),
        // It changed after the script read it.
        ("prices.txt", 5),
        (&format!("{run}/output"), 10),
        (&format!("{run}/out/prices.rs"), 10),
    ] {
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(minutes * 60);
        let file = std::fs::File::options().write(true).open(ws.path(name));
        file.unwrap().set_modified(at).unwrap();
    }
    let mut h = launch_trusted_sized(&ws, TALL);
    settle(&mut h);
    wait_until(&mut h, "projects", |app| {
        matches!(app.ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    command(&mut h, ide_core::generated_code::SHOW);
    wait_until(&mut h, "the files", |app| {
        app.ide.generated_files().is_some() && !app.ide.looking_for_generated()
    });
    settle(&mut h);
    (ws, h)
}

/// What generators wrote, and that one file is out of date.
fn generated_files(theme: &str) {
    let (ws, mut h) = generated_shop(theme);
    open_file(&mut h, &ws.path("src/main.rs"));
    h.get_by_label_contains("prices.rs, ").click();
    settle(&mut h);
    shoot(&mut h, "guides/generated-code/files", theme);
}

/// A line of a generated file, and one that the generator wrote itself.
fn generated_origin(theme: &str) {
    let (_ws, mut h) = generated_shop(theme);
    h.get_by_label_contains("Index_cshtml.g.cs, ").click();
    settle(&mut h);
    h.get_by_label("Open Generated File").click();
    settle(&mut h);
    let doc = h.state().active().unwrap();
    let text = h.state().ide.document(doc).unwrap().text.text();
    let own = text
        .lines()
        .position(|l| l.contains("public async"))
        .unwrap();
    h.state_mut().ide.go_to_line(doc, own + 1, None);
    command(&mut h, ide_core::generated_code::ORIGIN);
    shoot(&mut h, "guides/generated-code/origin", theme);
}

/// A macro call expanded by rust-analyzer.
fn generated_expansion(theme: &str) {
    let main = "/// Makes a function for each drink that says its price.\n\
                macro_rules! prices {\n    ($($drink:ident: $cents:expr),* $(,)?) => {\n        $(\n            \
                pub fn $drink(cups: u32) -> u32 {\n                cups * $cents\n            }\n        )*\n    };\n}\n\n\
                prices! {\n    tea: 250,\n    coffee: 320,\n}\n\n\
                fn main() {\n    println!(\"{}\", tea(2) + coffee(1));\n}\n";
    let ws = Workspace::new()
        .settings(&format!(
            "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.generated-code\"]\n"
        ))
        .file(
            "Cargo.toml",
            "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .file("src/main.rs", main);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    wait_for_server(&mut h);
    let doc = h.state().active().unwrap();
    wait_until(&mut h, "the server to be ready", |app| {
        app.ide
            .document_readiness(doc)
            .is_some_and(|r| r.state.is_ready())
    });
    h.state_mut().ide.go_to_line(doc, 12, Some(2));
    command(&mut h, ide_core::generated_code::EXPAND);
    wait_until(&mut h, "the expansion", |app| {
        !app.ide.artifacts().is_empty()
    });
    settle(&mut h);
    shoot(&mut h, "guides/generated-code/expansion", theme);
}

/// A C file after the preprocessor.
fn generated_preprocessed(theme: &str) {
    let main = "#include <stdio.h>\n#include \"prices.h\"\n\nint main(void) {\n    \
                int cups = 2;\n    printf(\"%d\\n\", TOTAL(cups, TEA));\n    return 0;\n}\n";
    let ws = Workspace::new()
        .settings(&format!(
            "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.generated-code\"]\n"
        ))
        .file(
            "prices.h",
            "#define TEA 250\n#define TOTAL(cups, price) ((cups) * (price))\n",
        )
        .file("main.c", main);
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("main.c"));
    command(&mut h, ide_core::generated_code::PREPROCESS);
    wait_until(&mut h, "the text", |app| {
        let all = app.ide.artifacts();
        !all.is_empty() && all.iter().all(|a| !a.busy())
    });
    settle(&mut h);
    shoot(&mut h, "guides/generated-code/preprocessed", theme);
}

const INSTA_MACROS: &str = "#[macro_export]
macro_rules! assert_snapshot {
    ($made:expr $(, @$old:literal)?) => { let _ = &$made; };
}

#[macro_export]
macro_rules! assert_json_snapshot {
    ($made:expr) => { let _ = &$made; };
}
";

/// A shop whose tests keep their results with insta, and one picture.
fn snapshot_shop(theme: &str) -> (Workspace, Harness<'static, SoriteApp>) {
    let source = r##"//! What a customer gets on paper.

use crate::order::Order;

pub fn receipt(order: &Order) -> String {
    let mut out = format!("Little Tea Shop\nOrder {}\n\n", order.id);
    for line in &order.lines {
        out.push_str(&format!("{:<12}{:>3} x {:>6.2}\n", line.item, line.count, line.price));
    }
    out + &format!("\nTotal {:>18.2}\n", order.total())
}

pub fn greeting(name: &str) -> String {
    format!("Hello, {name}!")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_a_receipt() {
        insta::assert_snapshot!(receipt(&Order::example()));
    }

    #[test]
    fn order_as_json() {
        insta::assert_json_snapshot!(Order::example());
    }

    #[test]
    fn greets() {
        insta::assert_snapshot!(greeting("Ines"), @"Hello Ines");
    }
}
"##;
    let snap = |expression: &str, line: Option<u32>, text: &str| {
        let line = line.map_or_else(String::new, |n| format!("assertion_line: {n}\n"));
        format!("---\nsource: src/receipt.rs\n{line}expression: {expression}\n---\n{text}\n")
    };
    let old = "Little Tea Shop\nOrder LP-1041\n\ngreen tea     2 x   4.50\nteapot        1 x  18.00\n\nTotal              27.00";
    let new = "Little Tea Shop\nOrder LP-1041\n\ngreen tea     2 x   4.50\nteapot        1 x  18.00\n\nSubtotal           27.00\nTax                 6.21\nTotal              33.21";
    let json = "{\n  \"id\": \"LP-1041\",\n  \"total\": 27.0\n}";
    let more = "{\n  \"id\": \"LP-1041\",\n  \"tax\": 6.21,\n  \"total\": 33.21\n}";
    let (to_text, to_json) = ("receipt(&Order::example())", "Order::example()");
    let ws = Workspace::new()
        .settings(&format!(
            "theme = \"builtin.{theme}\"\nenabled_extensions = [\"sorite.snapshot-testing\"]\n"
        ))
        .file("Cargo.toml", "[package]\nname = \"shop\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dev-dependencies]\ninsta = { path = \"vendor/insta\" }\n")
        // No crates come from the web here: as much of insta as the editor
        // needs to know its macros.
        .file("vendor/insta/Cargo.toml", "[package]\nname = \"insta\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[workspace]\n")
        .file("vendor/insta/src/lib.rs", INSTA_MACROS)
        .file("src/lib.rs", "pub mod order;\npub mod receipt;\n")
        .file("src/order.rs", "pub struct Line {\n    pub item: &'static str,\n    pub count: u32,\n    pub price: f64,\n}\n\npub struct Order {\n    pub id: String,\n    pub lines: Vec<Line>,\n}\n\nimpl Order {\n    pub fn example() -> Self {\n        Self { id: \"LP-1041\".into(), lines: Vec::new() }\n    }\n\n    pub fn total(&self) -> f64 {\n        self.lines.iter().map(|l| f64::from(l.count) * l.price).sum()\n    }\n}\n")
        .file("src/receipt.rs", source)
        .file(
            "src/.receipt.rs.pending-snap",
            "{\"run_id\":\"1\",\"line\":33,\"new\":{\"module_name\":\"shop\",\"snapshot_name\":\"greets\",\"snapshot\":\"Hello, Ines!\"},\"old\":{\"module_name\":\"shop\",\"metadata\":{},\"snapshot\":\"Hello Ines\"}}\n",
        );
    let at = "src/snapshots/shop__receipt__tests__";
    let ws = ws
        .file(
            &format!("{at}prints_a_receipt.snap"),
            &snap(to_text, None, old),
        )
        .file(
            &format!("{at}prints_a_receipt.snap.new"),
            &snap(to_text, Some(23), new),
        )
        .file(
            &format!("{at}order_as_json.snap"),
            &snap(to_json, None, json),
        )
        .file(
            &format!("{at}order_as_json.snap.new"),
            &snap(to_json, Some(28), more),
        )
        .file(
            &format!("{at}prints_a_bill.snap"),
            &snap("bill()", None, "Bill"),
        );
    let pictures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/testing/snapshot-testing/tests/pictures");
    let folder = ws.path("web/__image_snapshots__");
    std::fs::create_dir_all(folder.join("__received_output__")).unwrap();
    for (from, to) in [
        ("chart-old.png", "sales-chart-1-snap.png"),
        (
            "chart-new.png",
            "__received_output__/sales-chart-1-received.png",
        ),
    ] {
        std::fs::copy(pictures.join(from), folder.join(to)).unwrap();
    }
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/receipt.rs"));
    wait_long(&mut h, "the discovered tests", |app| {
        let mut projects = app.ide.test_projects().into_iter();
        projects.any(|p| p.scanned && p.tests > 0)
    });
    command(&mut h, ide_core::snapshots::SHOW);
    settle(&mut h);
    wait_until(&mut h, "the snapshots", |app| {
        let known = |l: &std::sync::Arc<ide_core::snapshots::Listing>| {
            l.items.iter().any(|i| i.test.is_some())
        };
        app.ide.snapshots().is_some_and(known) && !app.ide.reading_snapshots()
    });
    settle(&mut h);
    (ws, h)
}

/// What a receipt says now, line by line.
fn snapshots_review(theme: &str) {
    let (_ws, mut h) = snapshot_shop(theme);
    h.get_by_label_contains("prints_a_receipt, ").click();
    settle(&mut h);
    h.get_by_label_contains("new: Tax");
    shoot(&mut h, "guides/snapshots/review", theme);
}

/// Where two pictures differ.
fn snapshots_picture(theme: &str) {
    let (_ws, mut h) = snapshot_shop(theme);
    h.get_by_label_contains("sales-chart-1, ").click();
    frames(&mut h, 2);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.query_by_label_contains("pixels differ").is_none() {
        assert!(std::time::Instant::now() < end, "the pictures are compared");
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames(&mut h, 1);
    }
    h.get_by_label("Differences").click();
    settle(&mut h);
    shoot(&mut h, "guides/snapshots/picture", theme);
}

/// The files that change, before they do.
fn snapshots_accept(theme: &str) {
    let (_ws, mut h) = snapshot_shop(theme);
    h.get_by_label("All").click();
    settle(&mut h);
    h.get_by_label("Accept 3 Ticked…").click();
    settle(&mut h);
    shoot(&mut h, "guides/snapshots/accept", theme);
}

/// A value in the source: shown, and left to the tool.
fn snapshots_inline(theme: &str) {
    let (_ws, mut h) = snapshot_shop(theme);
    h.get_by_label("greets, receipt.rs").click();
    settle(&mut h);
    shoot(&mut h, "guides/snapshots/inline", theme);
}

/// Test Lab over real pytest runs: a test that fails only when another ran
/// before it, one that got slower with a commit, and one with cases.
fn test_lab(theme: &str) {
    use ide_core::test_explorer::{RepeatState, TestRunState};
    use ide_core::test_lab::{EXTENSION, INVESTIGATE, VIEW};
    let ws = themed(theme)
        .file(
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\".\"]\n",
        )
        .file(".gitignore", "__pycache__/\n.pytest_cache/\n")
        .file("shop/__init__.py", "")
        .file("shop/basket.py", LAB_BASKET)
        .file("tests/test_basket.py", LAB_TESTS);
    let commit = |message: &str| {
        git(&ws.root, &["add", "."]);
        git(&ws.root, &["commit", "-q", "-m", message]);
    };
    git(&ws.root, &["init", "-q"]);
    commit("Baskets");
    let mut h = launch_trusted_sized(&ws, TALL);
    h.state_mut()
        .ide
        .set_extension_enabled(EXTENSION, true)
        .unwrap();
    h.state_mut().ide.vcs_activate();
    open_file(&mut h, &ws.path("tests/test_basket.py"));
    wait_long(&mut h, "the discovered tests", |app| {
        let mut projects = app.ide.test_projects().into_iter();
        projects.any(|p| p.scanned && p.tests > 0)
    });
    let project = h.state().ide.test_projects()[0].id.clone();
    let head = |app: &SoriteApp| {
        let all = app.ide.vcs_repositories();
        all.first().and_then(|r| r.head.clone())
    };
    wait_long(&mut h, "the revision", |app| head(app).is_some());
    let first = head(h.state());
    let run = |h: &mut Harness<'static, SoriteApp>, times: usize| {
        for _ in 0..times {
            let all = ide_core::languages::testing::TestSelection::All;
            h.state_mut().ide.run_tests(&project, all).unwrap();
            wait_long(h, "the test run", |app| {
                let runs = app.ide.test_runs();
                runs.iter().all(|r| r.state != TestRunState::Running)
            });
        }
    };
    run(&mut h, 4);
    std::fs::write(
        ws.path("shop/basket.py"),
        LAB_BASKET.replace("0.02", "0.09"),
    )
    .unwrap();
    commit("Write the report");
    wait_long(&mut h, "the next revision", |app| head(app) != first);
    let doc = h.state().active().unwrap();
    h.state_mut().ide.go_to_line(doc, 13, None);
    command(&mut h, INVESTIGATE);
    settle(&mut h);
    assert!(h.state().shell_view_shown(VIEW));
    for button in ["Run Alone", "Run with test_basket.py"] {
        h.get_by_label(button).click();
        frames(&mut h, 2);
        wait_long(&mut h, "the repeated runs", |app| {
            let r = app.ide.repeated_tests();
            r.is_some_and(|r| r.state != RepeatState::Running)
        });
    }
    wait_long(&mut h, "the code stamps", |app| {
        app.ide
            .tests_with_results()
            .all(|(_, n)| n.records.iter().all(|r| r.code.is_some()))
    });
    settle(&mut h);
    h.get_by_label_contains("It failed only when other tests ran too");
    shoot(&mut h, "guides/test-lab/flaky", theme);
    h.get_by_label_contains(" ms, before ").click();
    settle(&mut h);
    h.get_by_label_contains("Got slower ");
    shoot(&mut h, "guides/test-lab/slower", theme);
    h.get_by_label_contains("test_discount, 4 cases, 1 failing")
        .click();
    settle(&mut h);
    shoot(&mut h, "guides/test-lab/cases", theme);
}

/// The Services window over the test service: the workers with one chosen,
/// its details beside the tree; then the question before one is removed.
fn services(theme: &str) {
    use ide_core::contracts::{ServiceClass, ServiceConnectionId};
    use ide_workbench::model::services::{DetailTab, Pick, SERVICES_VIEW};
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    let ide = &mut h.state_mut().ide;
    ide.turn_off_bundled_services();
    let control = ide.register_synthetic_service();
    let id: ServiceConnectionId = ide.connect_synthetic_service("Build farm");
    ide.service_allow_for_test(id, ServiceClass::Operate);
    ide.service_allow_for_test(id, ServiceClass::Destroy);
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    let row = |app: &SoriteApp, label: &str| {
        app.services
            .view
            .built()
            .iter()
            .position(|r| r.label == label)
    };
    wait_until(&mut h, "the groups", |app| row(app, "Workers").is_some());
    let key = h.state().services.view.built()[row(h.state(), "Workers").unwrap()]
        .key
        .clone();
    h.state_mut().services.view.toggle(&key);
    wait_until(&mut h, "the workers", |app| row(app, "mailer").is_some());
    let at = row(h.state(), "mailer").unwrap();
    h.state_mut().services.view.pick(at, Pick::Only);
    settle(&mut h);
    shoot(&mut h, "architecture/services/services", theme);
    h.state_mut().services.view.tab = DetailTab::Stream("log".into());
    wait_until(&mut h, "the log", |app| {
        app.services.log.view.line(39).is_some()
    });
    settle(&mut h);
    shoot(&mut h, "architecture/services/log", theme);
    h.state_mut().services.view.tab = DetailTab::Measurements;
    wait_until(&mut h, "the sampler", |app| {
        app.ide.service_counts().samplers == 1
    });
    while control.samplers() == 0 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for _ in 0..ide_core::services::MAX_SAMPLES {
        control.measure();
        h.step();
    }
    settle(&mut h);
    shoot(&mut h, "architecture/services/measurements", theme);
    h.state_mut().services.view.tab = DetailTab::Details;
    h.state_mut().services.view.pick(at + 1, Pick::Range);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "remove");
    settle(&mut h);
    shoot(&mut h, "architecture/services/confirm", theme);
}

/// Adding a connection, being asked to allow it, its own page, and what is
/// said when it leads somewhere else. (The test service again.)
fn service_connections(theme: &str) {
    use ide_core::contracts::ServiceClass;
    use ide_core::services::ConnectionState;
    use ide_workbench::model::services::SERVICES_VIEW;
    let ws = example(theme, "rust").file(
        ".sorite/services.toml",
        "[[suggest]]\nname = \"Team farm\"\nservice = \"sorite.example/farm\"\n\
         kind = \"address\"\nsettings = { address = \"farm.example:7000\" }\n",
    );
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().ide.turn_off_bundled_services();
    let control = h.state_mut().ide.register_synthetic_service();
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    settle(&mut h);
    shoot(&mut h, "architecture/services/suggested", theme);
    h.get_by_label("Look and Add…").click();
    settle(&mut h);
    shoot(&mut h, "architecture/services/add", theme);
    h.get_by_label("Save").click();
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    settle(&mut h);
    let ui = &mut h.state_mut().services.connections;
    ui.ticked.as_mut().unwrap().1.insert(ServiceClass::Operate);
    settle(&mut h);
    shoot(&mut h, "architecture/services/allow", theme);
    h.get_by_label("Allow").click();
    wait_until(&mut h, "the connection", |app| {
        matches!(
            app.ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        )
    });
    settle(&mut h);
    shoot(&mut h, "architecture/services/connection", theme);
    *control.endpoint.lock().unwrap() = Some("other.example:7000".into());
    h.get_by_label("Test").click();
    wait_until(&mut h, "the withdrawal", |app| {
        matches!(
            app.ide.service_connections()[0].state,
            ConnectionState::NeedsAccess(_)
        )
    });
    settle(&mut h);
    shoot(&mut h, "architecture/services/moved", theme);
}

/// The service this build contains, over a real engine at its usual
/// address: adding it, the question, and what answered. Needs an engine.
fn bundled_service(theme: &str) {
    use ide_core::services::ConnectionState;
    use ide_workbench::model::services::{Pick, SERVICES_VIEW};
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    settle(&mut h);
    h.get_by_label("Add Service…").click();
    settle(&mut h);
    shoot(&mut h, "guides/services/add", theme);
    h.get_by_label("Save").click();
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/allow", theme);
    h.get_by_label("Allow").click();
    let resource = |app: &SoriteApp| {
        let rows = app.services.view.built();
        rows.iter()
            .position(|r| r.resource_kind.as_deref() == Some("engine"))
            .unwrap_or(0)
    };
    wait_until(&mut h, "the engine", |app| {
        matches!(
            app.ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        ) && resource(app) > 0
    });
    let at = resource(h.state());
    h.state_mut().services.view.pick(at, Pick::Only);
    wait_until(&mut h, "its detail", |app| {
        app.ide.service_counts().running == 0
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/engine", theme);

    // What the engine has: `tools/docs/services-demo.sh` made it there.
    let row = |app: &SoriteApp, label: &str| {
        let rows = app.services.view.built();
        rows.iter().position(|r| r.label == label)
    };
    let open = |h: &mut Harness<'static, SoriteApp>, label: &str, shows: &str| {
        wait_until(h, label, |app| row(app, label).is_some());
        let key = row(h.state(), label).map(|at| h.state().services.view.built()[at].key.clone());
        h.state_mut().services.view.toggle(&key.unwrap());
        wait_until(h, shows, |app| row(app, shows).is_some());
    };
    h.state_mut().shell.change_layout(|l| l.panel_height = 520);
    open(&mut h, "Compose projects", "shop");
    open(&mut h, "shop", "api");
    open(&mut h, "Containers", "shop-api-1");
    let at = row(h.state(), "shop-api-1").unwrap();
    h.state_mut().services.view.pick(at, Pick::Only);
    wait_until(&mut h, "its detail", |app| {
        app.ide.service_counts().running == 0
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/tree", theme);

    let app = h.state_mut();
    app.services
        .view
        .facets
        .insert("state".into(), "unhealthy".into());
    app.services.view.apply_filter(&mut app.ide);
    wait_until(&mut h, "the filtered list", |app| {
        row(app, "shop-web-1").is_none()
            && row(app, "shop-api-1").is_some()
            && app.ide.service_counts().running == 0
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/filter", theme);
    containers(&mut h, theme);
}

/// A project that a file of the workspace describes: what the file says,
/// what starting it would do, how the file is read, and scaling. Needs an
/// engine and the images of `tools/docs/services-demo.sh`.
fn compose_project(theme: &str) {
    let ws = example(theme, "rust")
        .file(
            "compose.yaml",
            "name: bookshop\n\
             services:\n\
             \x20 web:\n\
             \x20   image: shop-web:1.4\n\
             \x20   command: [\"/app\"]\n\
             \x20   depends_on: [api]\n\
             \x20 api:\n\
             \x20   image: shop-api:1.4\n\
             \x20   command: [\"/app\"]\n\
             \x20   environment:\n\
             \x20     LOG_LEVEL: ${LOG_LEVEL:-info}\n\
             \x20   volumes: [\"./prices:/prices:ro\", \"orders:/orders\"]\n\
             volumes:\n\
             \x20 orders:\n",
        )
        .file("prices/today.txt", "9.99\n");
    let mut h = engine_with_files(&ws, "compose.yaml");
    service_choose(&mut h, "Compose projects", true);
    service_choose(&mut h, "bookshop", true);
    shoot(&mut h, "guides/services/compose", theme);

    h.get_by_label("File Settings…").click();
    settle(&mut h);
    shoot(&mut h, "guides/services/compose-settings", theme);
    h.state_mut().services.view.form = None;
    settle(&mut h);

    let asked = service_question(&mut h, "compose-up");
    shoot(&mut h, "guides/services/compose-plan", theme);
    h.state_mut().ide.service_confirm(asked).unwrap();
    service_done(&mut h);
    service_choose(&mut h, "api", false);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "compose-scale");
    settle(&mut h);
    shoot(&mut h, "guides/services/compose-scale", theme);
    h.state_mut().services.view.form = None;
    settle(&mut h);

    service_choose(&mut h, "bookshop", false);
    let asked = service_question(&mut h, "compose-down");
    shoot(&mut h, "guides/services/compose-down", theme);
    h.state_mut().ide.service_confirm(asked).unwrap();
    service_done(&mut h);
}

/// The engine of this computer, added and allowed everything, once a file
/// of the workspace that describes something was found.
fn engine_with_files(ws: &Workspace, open: &str) -> Harness<'static, SoriteApp> {
    use ide_core::contracts::ServiceClass;
    use ide_core::services::ConnectionState;
    use ide_workbench::model::services::SERVICES_VIEW;
    let mut h = launch_trusted(ws);
    open_file(&mut h, &ws.path(open));
    let kind = h.state().ide.service_kinds()[0].descriptor.id.clone();
    h.state_mut().shell.change_layout(|l| l.panel_height = 520);
    h.state_mut().show_view(SERVICES_VIEW);
    settle(&mut h);
    h.get_by_label("Add Service…").click();
    settle(&mut h);
    h.get_by_label("Save").click();
    wait_until(&mut h, "the question", |app| {
        app.services.connections.ticked.is_some()
    });
    settle(&mut h);
    h.get_by_label("Allow").click();
    wait_until(&mut h, "the engine", |app| {
        matches!(
            app.ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        ) && !app.ide.service_files(kind.as_str()).is_empty()
    });
    let id = h.state().ide.service_connections()[0].id;
    for class in ServiceClass::ALL {
        h.state_mut().ide.service_allow_for_test(id, class);
    }
    h
}

/// Select the first row with this name.
fn service_choose(h: &mut Harness<'static, SoriteApp>, label: &str, open: bool) {
    use ide_workbench::model::services::Pick;
    let row = |app: &SoriteApp| {
        let rows = app.services.view.built();
        rows.iter().position(|r| r.label == label)
    };
    wait_until(h, label, |app| row(app).is_some());
    let at = row(h.state()).unwrap();
    let view = &mut h.state_mut().services.view;
    let key = view.built()[at].key.clone();
    view.pick(at, Pick::Only);
    if open {
        view.toggle(&key);
    }
    wait_until(h, "its detail", |app| app.ide.service_counts().running == 0);
    settle(h);
}

/// Ask for an action on what is selected, and wait for its question.
fn service_question(h: &mut Harness<'static, SoriteApp>, action: &str) -> u64 {
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, action);
    assert_eq!(app.services.view.message, None);
    wait_until(h, action, |app| app.ide.service_confirmation().is_some());
    settle(h);
    h.state().ide.service_confirmation().unwrap().id
}

fn service_done(h: &mut Harness<'static, SoriteApp>) {
    wait_until(h, "it to end", |app| {
        let id = app.ide.service_connections()[0].id;
        let all = app.ide.service_operations(id);
        all.last().is_some_and(|o| !o.state.is_live()) && app.ide.service_counts().running == 0
    });
    settle(h);
}

/// Building an image from a Dockerfile of the workspace, signing in to a
/// registry, and what is asked before an image is sent there. Nothing is
/// sent. Needs what [`compose_project`] needs.
fn images_and_registries(theme: &str) {
    use ide_workbench::model::services::{DetailTab, SERVICES_VIEW};
    let ws = example(theme, "rust")
        .file(
            "shop/Dockerfile",
            "FROM shop-web:1.4\n\
             COPY prices /prices\n\
             ENV PRICES=/prices\n\
             CMD [\"/app\"]\n",
        )
        .file("shop/prices/today.txt", "9.99\n")
        .file("shop/.dockerignore", "target\n");
    let mut h = engine_with_files(&ws, "shop/Dockerfile");
    let id = h.state().ide.service_connections()[0].id;
    service_choose(&mut h, "Dockerfiles", true);
    service_choose(&mut h, "shop/Dockerfile", false);
    let asked = service_question(&mut h, "build");
    shoot(&mut h, "guides/services/build", theme);
    h.state_mut().ide.service_confirm(asked).unwrap();
    service_done(&mut h);
    h.state_mut().services.view.tab = DetailTab::Stream("build".into());
    // The stream follows what comes; what was built before it was open too.
    wait_until(&mut h, "the output", |app| {
        app.services.view.stream(&app.ide).is_some_and(|s| {
            let page = app.ide.output_since(&s.channel, 0, 50);
            page.is_some_and(|p| p.lines.iter().any(|l| l.text.starts_with("Built ")))
        })
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/build-output", theme);
    h.state_mut().services.view.tab = DetailTab::Details;
    settle(&mut h);
    h.get_by_label("File Settings…").click();
    settle(&mut h);
    shoot(&mut h, "guides/services/build-settings", theme);
    h.state_mut().services.view.form = None;

    service_choose(&mut h, "Images", true);
    service_choose(&mut h, "shop:latest", false);
    shoot(&mut h, "guides/services/image", theme);

    let ide = &mut h.state_mut().ide;
    ide.service_sign_in(id, "ghcr.io", "ana", "not a real one")
        .unwrap();
    h.state_mut().services.view.choose_connection(id);
    h.state_mut().show_view(SERVICES_VIEW);
    settle(&mut h);
    shoot(&mut h, "guides/services/registries", theme);
    h.get_by_label("Sign In…").click();
    settle(&mut h);
    shoot(&mut h, "guides/services/sign-in", theme);
    h.state_mut().services.connections.signing_in = None;
    settle(&mut h);
    service_choose(&mut h, "ghcr.io/ana/shop-web:1.4", false);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "image-push");
    settle(&mut h);
    // The toolbar has one of that name too.
    h.get_all_by_label("Push").last().unwrap().click();
    wait_until(&mut h, "the question", |app| {
        app.ide.service_confirmation().is_some()
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/push", theme);
    h.state_mut().ide.service_decline();
}

/// Who uses a volume, and what is asked before a network is joined and
/// before what nobody uses goes. What it makes, it removes. Needs what
/// [`compose_project`] needs.
fn volumes_and_networks(theme: &str) {
    let ws = example(theme, "rust").file("shop/Dockerfile", "FROM shop-web:1.4\n");
    let mut h = engine_with_files(&ws, "src/main.rs");
    // Fill in the form of an action and agree to it, or leave its question.
    let fill = |h: &mut Harness<'static, SoriteApp>, action: &str, values: &[(&str, &str)]| {
        let app = h.state_mut();
        app.services.view.act(&mut app.ide, action);
        let form = app.services.view.form.as_mut().unwrap();
        for (field, value) in values {
            form.values.insert((*field).into(), (*value).into());
        }
        let button = form.button.clone();
        settle(h);
        h.get_all_by_label(&button).last().unwrap().click();
        wait_until(h, action, |app| app.ide.service_confirmation().is_some());
        settle(h);
        h.state().ide.service_confirmation().unwrap().id
    };
    let agree = |h: &mut Harness<'static, SoriteApp>, question: u64| {
        h.state_mut().ide.service_confirm(question).unwrap();
        service_done(h);
    };
    service_choose(&mut h, "Volumes", true);
    let q = fill(&mut h, "volume-create", &[("name", "old-prices")]);
    agree(&mut h, q);
    service_choose(&mut h, "shop_data", false);
    shoot(&mut h, "guides/services/volume", theme);
    service_choose(&mut h, "Volumes", false);
    fill(&mut h, "volumes-unused", &[("named", "true")]);
    shoot(&mut h, "guides/services/volumes-unused", theme);
    h.state_mut().ide.service_decline();
    service_choose(&mut h, "old-prices", false);
    let q = service_question(&mut h, "volume-remove");
    agree(&mut h, q);

    // Out of the way of the networks.
    service_choose(&mut h, "Volumes", true);
    service_choose(&mut h, "Networks", true);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "network-create");
    let form = app.services.view.form.as_mut().unwrap();
    form.values.insert("name".into(), "warehouse".into());
    settle(&mut h);
    shoot(&mut h, "guides/services/network-create", theme);
    h.state_mut().services.view.form = None;
    let q = fill(&mut h, "network-create", &[("name", "warehouse")]);
    agree(&mut h, q);
    service_choose(&mut h, "warehouse", false);
    let values = [("container", "shop-api-1"), ("alias", "prices")];
    let q = fill(&mut h, "network-connect", &values);
    shoot(&mut h, "guides/services/network-connect", theme);
    agree(&mut h, q);
    service_choose(&mut h, "warehouse", false);
    shoot(&mut h, "guides/services/network", theme);
    let q = fill(&mut h, "network-disconnect", &values[..1]);
    agree(&mut h, q);
    let q = service_question(&mut h, "network-remove");
    agree(&mut h, q);
}

/// A check that runs in a container, and a database that starts before a
/// program of this computer. Needs what [`compose_project`] needs.
fn engine_runs(theme: &str) {
    use ide_core::commands::ids;
    use ide_core::problem_format::ProblemFormat;
    use ide_core::run_sessions::RunMode;
    use ide_core::runconfig::{Component, Readiness, RunConfiguration, RunKind, Scope, ServiceRun};
    let ws = example(theme, "rust")
        .file(
            "compose.yaml",
            "name: orders\n\
             services:\n\
             \x20 db:\n\
             \x20   image: shop-db:16\n\
             \x20   command: [\"/app\"]\n\
             \x20   healthcheck: { test: [\"CMD\", \"/app\", \"0\"], interval: 1s }\n",
        )
        .file(
            "check.sh",
            "echo 'src/lib.rs:4:5: warning: this price is never rounded'\n",
        );
    let mut h = engine_with_files(&ws, "src/lib.rs");
    let kind = h.state().ide.service_kinds()[0].descriptor.id.clone();
    let in_engine = |id: &str, name: &str, run: &str, settings: &[(&str, &str)]| {
        let mut c = RunConfiguration::new(id, name, RunKind::Service);
        c.service = Some(ServiceRun {
            service: kind.as_str().to_owned(),
            run: Some(run.into()),
            settings: settings
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..ServiceRun::default()
        });
        c
    };
    let mut check = in_engine(
        "check",
        "Check the shop",
        "container",
        &[
            ("image", "shop-api:1.4"),
            ("command", "sh\ncheck.sh"),
            ("folder", "read"),
            ("network", "none"),
        ],
    );
    check.problems = Some(ProblemFormat::Colons);
    let db = in_engine("db", "Database", "compose", &[("file", "compose.yaml")]);
    let mut api = RunConfiguration::new("api", "Shop", RunKind::Custom);
    api.program = Some("sh".into());
    let script = "echo The shop is open; exec sleep 600";
    api.args = vec!["-c".into(), script.into()];
    let mut all = RunConfiguration::new("all", "Shop with its database", RunKind::Compound);
    let part = |id: &str, after: &[&str], ready| Component {
        configuration: id.into(),
        after: after.iter().map(|a| (*a).to_owned()).collect(),
        ready,
        timeout: None,
    };
    all.components = vec![
        part("db", &[], Readiness::Healthy),
        part("api", &["db"], Readiness::Started),
    ];
    for c in [check, db, api, all] {
        let ide = &mut h.state_mut().ide;
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    let ctx = h.ctx.clone();
    for (id, shot) in [
        ("check", "guides/services/run-container"),
        ("db", "guides/services/run-compose"),
    ] {
        h.state_mut().ide.select_run_configuration(id).unwrap();
        h.state_mut().run_command(ids::EDIT_CONFIGURATIONS, &ctx);
        let terms = |app: &SoriteApp| {
            let preview = app.ide.run_configuration_preview(id, RunMode::Run);
            preview.ok().and_then(|p| p.components[0].agree.clone())
        };
        wait_until(&mut h, "the preview", |app| terms(app).is_some());
        let terms = terms(h.state()).unwrap();
        settle(&mut h);
        if id == "check" {
            shoot(&mut h, shot, theme);
        }
        h.get_by_label_contains("Agree for").scroll_to_me();
        settle(&mut h);
        shoot(&mut h, &format!("{shot}-preview"), theme);
        let ide = &mut h.state_mut().ide;
        ide.agree_to_service_run(id, &terms).unwrap();
        h.state_mut().dialog = None;
        settle(&mut h);
    }
    let ide = &mut h.state_mut().ide;
    ide.select_run_configuration("all").unwrap();
    let session = ide.start_run_configuration("all", RunMode::Run).unwrap();
    let writes = |app: &SoriteApp, text: &str| {
        let stream = ide_core::languages::provider::OutputStream::Stdout;
        app.ide
            .task_runs()
            .iter()
            .filter_map(|r| app.ide.task_output(r.id, stream))
            .any(|t| t.contains(text))
    };
    h.state_mut().show_view("tasks");
    wait_until(&mut h, "both", |app| {
        writes(app, "listening on") && writes(app, "is open")
    });
    settle(&mut h);
    shoot(&mut h, "guides/services/run-compound", theme);
    // What the next start says when Sorite ends now.
    h.state_mut().ide.services_lose_runs_for_test();
    wait_until(&mut h, "the offer", |app| {
        !app.ide.services_left().is_empty()
    });
    let ide = &mut h.state_mut().ide;
    for run in ide.task_runs() {
        ide.cancel_task(run.id);
    }
    wait_until(&mut h, "the programs to end", |app| {
        app.ide.task_runs().iter().all(|r| r.state.is_finished())
    });
    settle(&mut h);
    let ide = &mut h.state_mut().ide;
    for n in ide.notifications_since(0).changed {
        if !n.title.starts_with("Left in a service") {
            ide.dismiss_notification(n.id);
        }
    }
    let ctx = h.ctx.clone();
    h.state_mut().run_command("view.toggleNotifications", &ctx);
    settle(&mut h);
    shoot(&mut h, "guides/services/run-left", theme);
    h.state_mut().ide.services_remove_left();
    wait_until(&mut h, "it to go", |app| {
        let all = app.ide.notifications_since(0).changed;
        !all.iter().any(|n| n.title.starts_with("Left in a service"))
    });
    let _ = h.state_mut().ide.stop_run_session(&session);
    wait_until(&mut h, "the end", |app| {
        app.ide.run_session(&session).unwrap().is_finished()
    });
    service_done(&mut h);
}

/// What can be done with a container, on the connection of
/// [`bundled_service`].
fn containers(h: &mut Harness<'static, SoriteApp>, theme: &str) {
    use ide_core::contracts::ServiceClass;
    use ide_core::services::StreamState;
    use ide_workbench::model::services::{DetailTab, Pick};
    let row = |app: &SoriteApp, label: &str| {
        let rows = app.services.view.built();
        rows.iter().position(|r| r.label == label)
    };
    let app = h.state_mut();
    app.services.view.facets.clear();
    app.services.view.apply_filter(&mut app.ide);
    let id = app.ide.service_connections()[0].id;
    for class in ServiceClass::ALL {
        app.ide.service_allow_for_test(id, class);
    }
    let choose = |h: &mut Harness<'static, SoriteApp>, label: &str| {
        wait_until(h, label, |app| row(app, label).is_some());
        let at = row(h.state(), label).unwrap();
        h.state_mut().services.view.pick(at, Pick::Only);
        wait_until(h, "its detail", |app| app.ide.service_counts().running == 0);
        settle(h);
    };
    choose(h, "shop-api-1");
    shoot(h, "guides/services/container", theme);

    h.state_mut().services.view.tab = DetailTab::Stream("logs".into());
    wait_until(h, "the lines", |app| {
        app.services.view.stream(&app.ide).is_some_and(|s| {
            s.state == StreamState::Following
                && app
                    .ide
                    .output_since(&s.channel, 0, 10)
                    .is_some_and(|p| p.lines.len() >= 5)
        })
    });
    settle(h);
    shoot(h, "guides/services/logs", theme);
    // A project with its services: a table of each and charts of the sum.
    h.state_mut().services.view.tab = DetailTab::Measurements;
    choose(h, "shop");
    let begun = std::time::Instant::now();
    while begun.elapsed() < std::time::Duration::from_secs(45) {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    shoot(h, "guides/services/measurements", theme);
    h.state_mut().services.view.tab = DetailTab::Details;

    choose(h, "shop-migrate-1");
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "remove");
    settle(h);
    shoot(h, "guides/services/remove", theme);
    h.state_mut().ide.service_decline();

    choose(h, "shop-web-1");
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "terminal");
    let question = app.ide.service_confirmation().unwrap().id;
    app.ide.service_confirm(question).unwrap();
    let says = |app: &SoriteApp, text: &str| {
        let ide = &app.ide;
        let first = ide.terminals().first().map(|(t, _)| *t);
        first
            .and_then(|t| ide.terminal(t))
            .is_some_and(|t| t.contents().contains(text))
    };
    wait_until(h, "the shell", |app| says(app, "#"));
    let ide = &h.state().ide;
    let t = ide.terminals()[0].0;
    ide.terminal(t).unwrap().write(b"ls /\r").unwrap();
    wait_until(h, "its answer", |app| says(app, "lib64"));
    settle(h);
    shoot(h, "guides/services/container-terminal", theme);
}

/// A terminal inside a service, and a run configuration that starts
/// something there. (The test service again; its program is a stand-in.)
fn service_runs(theme: &str) {
    use ide_core::commands::ids;
    use ide_core::contracts::{ProgramCall, ServiceClass};
    use ide_workbench::model::services::{Pick, SERVICES_VIEW};
    let program = format!("farm{}", std::env::consts::EXE_SUFFIX);
    let ws = example(theme, "rust").file(
        ".sorite/run.toml",
        r#"version = 1

[[configuration]]
id = "worker"
name = "Mail worker"
type = "service"
env = [{ name = "MAIL_PASSWORD", secret = "mail" }]

[configuration.service]
service = "sorite.example/farm"
connection = "Build farm"
run = "worker"
settings = { queue = "queue-1", size = "large", retry = "true", labels = "team=mail" }

[[configuration]]
id = "api"
name = "API"
type = "custom"
program = "cargo"
args = ["run"]

[[configuration]]
id = "shop"
name = "Shop"
type = "compound"
components = [
  { configuration = "worker", ready = "healthy" },
  { configuration = "api", after = ["worker"] },
]
"#,
    );
    let tools = tempfile::tempdir().unwrap();
    let program = tools.path().join(program);
    std::fs::copy(super::fake_proc(), &program).unwrap();
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    let ide = &mut h.state_mut().ide;
    let control = ide.register_synthetic_service();
    ide.service_program_for_test(ide_core::services::synthetic::KIND, program);
    let id = ide.connect_synthetic_service("Build farm");
    for class in [ServiceClass::Operate, ServiceClass::Execute] {
        ide.service_allow_for_test(id, class);
    }
    *control.command.lock().unwrap() = Some(ProgramCall::new(
        "console",
        [
            "out:mailer:/work$ ls",
            "out:config.toml  mail  queue-1",
            "out:mailer:/work$ tail -n 2 mail/today.log",
            "out:09:41:07 sent 7 messages",
            "out:09:41:12 waiting for queue-1",
            "sleep:600000",
        ],
    ));
    h.state_mut().shell.change_layout(|l| l.panel_height = 420);
    h.state_mut().show_view(SERVICES_VIEW);
    let row = |app: &SoriteApp, label: &str| {
        app.services
            .view
            .built()
            .iter()
            .position(|r| r.label == label)
    };
    wait_until(&mut h, "the groups", |app| row(app, "Workers").is_some());
    let key = h.state().services.view.built()[row(h.state(), "Workers").unwrap()]
        .key
        .clone();
    h.state_mut().services.view.toggle(&key);
    wait_until(&mut h, "the workers", |app| row(app, "mailer").is_some());
    let at = row(h.state(), "mailer").unwrap();
    h.state_mut().services.view.pick(at, Pick::Only);
    let app = h.state_mut();
    app.services.view.act(&mut app.ide, "terminal");
    settle(&mut h);
    shoot(&mut h, "architecture/services/terminal-question", theme);
    let question = h.state().ide.service_confirmation().unwrap().id;
    h.state_mut().ide.service_confirm(question).unwrap();
    wait_until(&mut h, "the terminal", |app| {
        app.ide
            .terminals()
            .first()
            .and_then(|(t, _)| app.ide.terminal(*t))
            .is_some_and(|t| t.contents().contains("waiting for"))
    });
    settle(&mut h);
    shoot(&mut h, "architecture/services/terminal", theme);

    *control.command.lock().unwrap() = None;
    *control.elevated.lock().unwrap() =
        Some("It mounts a folder of this computer, and can change its files".into());
    let app = h.state_mut();
    app.ide
        .set_run_secret("mail", Some("example-only".into()))
        .unwrap();
    app.ide.select_run_configuration("worker").unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().run_command(ids::EDIT_CONFIGURATIONS, &ctx);
    wait_until(&mut h, "the preview", |app| {
        app.ide
            .run_configuration_preview("worker", ide_core::run_sessions::RunMode::Run)
            .is_ok_and(|p| p.components[0].agree.is_some())
    });
    settle(&mut h);
    shoot(&mut h, "guides/tasks/service-configuration", theme);
}

const FASTAPI_MAIN: &str = r#""""Orders of the shop."""

from fastapi import APIRouter, Depends, FastAPI

app = FastAPI()
router = APIRouter(prefix="/orders")


def get_db():
    """One database session per request."""
    yield None


@router.get("/{order_id}")
def read_order(order_id: int, db=Depends(get_db)):
    return {"id": order_id}


@router.post("/")
def create_order(db=Depends(get_db)):
    return {"created": True}


@router.delete("/{order_id}")
def cancel_order(order_id: int, db=Depends(get_db)):
    return {"cancelled": order_id}


@app.get("/health")
def health():
    return {"ok": True}


app.include_router(router)
"#;

const FASTAPI_MODELS: &str = r#"from sqlalchemy import ForeignKey
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column, relationship


class Base(DeclarativeBase):
    pass


class Order(Base):
    __tablename__ = "orders"
    id: Mapped[int] = mapped_column(primary_key=True)
    items: Mapped[list["OrderItem"]] = relationship(back_populates="order")


class OrderItem(Base):
    __tablename__ = "order_items"
    id: Mapped[int] = mapped_column(primary_key=True)
    order_id: Mapped[int] = mapped_column(ForeignKey("orders.id"))
    order: Mapped["Order"] = relationship(back_populates="items")
"#;

/// A rename by rust-analyzer in the Refactoring Preview.
fn refactoring_preview(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    // rust-analyzer answers a rename from what it has loaded so far: wait
    // until it knows the callers in the other files.
    caret_on(&mut h, 4, "with_vat");
    command_until(&mut h, ids::INCOMING_CALLS, "the callers", |app| {
        app.ide
            .hierarchy()
            .is_some_and(|t| t.children(0).len() == 2)
    });
    h.state_mut().ide.close_hierarchy();
    let lib = ws.path("src/lib.rs");
    open_file(&mut h, &lib);
    caret_on(&mut h, 9, "basket_total");
    command_until(&mut h, ids::RENAME_SYMBOL, "the rename dialog", |app| {
        matches!(app.dialog, Some(Dialog::RenameSymbol { .. }))
    });
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(egui::Event::Text("total_with_vat".into()));
    frames(&mut h, 1);
    h.key_press(Key::Enter);
    wait_long(&mut h, "the preview", |app| app.ide.refactoring().is_some());
    // The room the closed hierarchy left.
    h.state_mut()
        .shell
        .change_layout(|l| l.right_visible = false);
    settle(&mut h);
    shoot(&mut h, "guides/editor/refactoring-preview", theme);
}

/// The callers of `with_vat`, one level opened.
fn call_hierarchy(theme: &str) {
    use ide_core::semantics::Children;
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    wait_for_server(&mut h);
    caret_on(&mut h, 4, "with_vat");
    command_until(&mut h, ids::INCOMING_CALLS, "the callers", |app| {
        app.ide
            .hierarchy()
            .is_some_and(|t| t.children(0).len() == 2)
    });
    let row = h.get_by_label_contains("basket_total, function");
    row.click();
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    wait_long(&mut h, "the next level", |app| {
        let t = app.ide.hierarchy().unwrap();
        let next = t
            .children(0)
            .iter()
            .find(|n| t.nodes[**n].name == "basket_total")
            .unwrap();
        matches!(t.nodes[*next].children, Children::Ready(_))
    });
    settle(&mut h);
    shoot(&mut h, "guides/editor/call-hierarchy", theme);
}

/// The minimap beside a longer file (one of Sorite's own), with find
/// matches marked on it.
fn minimap(theme: &str) {
    let ws = themed(theme)
        .settings(&format!(
            "theme = \"builtin.{theme}\"\n\n[editor]\nminimap = true\n"
        ))
        .file("src/minimap.rs", include_str!("minimap.rs"));
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/minimap.rs"));
    command(&mut h, ids::FIND);
    h.event(egui::Event::Text("rect".into()));
    settle(&mut h);
    shoot(&mut h, "guides/editor/minimap", theme);
}

/// Customize Toolbar, with two commands of the person's own.
fn customize_toolbar(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/lib.rs"));
    h.state_mut().shell.change_layout(|l| {
        l.toolbar = vec![ids::ANALYZE_WORKSPACE.into(), ids::TEST_RUN_AFFECTED.into()];
    });
    command(&mut h, "view.customizeToolbar");
    frames(&mut h, 2);
    h.get_by_label("Find a command to add").click();
    frames(&mut h, 1);
    h.get_by_label("Find a command to add").type_text("rename");
    settle(&mut h);
    shoot(&mut h, "guides/toolbar/customize", theme);
}

/// The Tests window: the tests an uncommitted change affects, each with
/// why it was found.
fn affected_tests(theme: &str) {
    use ide_core::test_explorer::AffectedState;
    let ws = example(theme, "python");
    git(&ws.root, &["init", "-q"]);
    git(&ws.root, &["add", "."]);
    git(&ws.root, &["commit", "-q", "-m", "Prices with VAT"]);
    let lib = ws.path("shop/prices.py");
    let mut text = std::fs::read_to_string(&lib).unwrap();
    text.push_str("\n\ndef free_delivery(total: int) -> bool:\n    \"\"\"Whether a total ships for free.\"\"\"\n    return total >= 5000\n");
    std::fs::write(&lib, text).unwrap();
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &lib);
    h.state_mut().show_view("tests");
    wait_long(&mut h, "the discovered tests", |app| {
        app.ide
            .test_projects()
            .iter()
            .any(|p| p.scanned && p.tests > 0)
    });
    h.get_by_label("Run All Tests").click();
    wait_long(&mut h, "the test run", |app| {
        let runs = app.ide.test_runs();
        !runs.is_empty()
            && runs
                .iter()
                .all(|r| r.state != ide_core::test_explorer::TestRunState::Running)
    });
    h.state_mut()
        .ide
        .request_affected_tests_for_changes()
        .unwrap();
    wait_long(&mut h, "the affected tests", |app| {
        matches!(app.tests.affected, Some(AffectedState::Ready(_)))
    });
    frames(&mut h, 2);
    h.get_by_label_contains("likely affected by").click();
    settle(&mut h);
    shoot(&mut h, "guides/testing/affected-tests", theme);
}

/// An allocation profile of a small Node.js program, by `node --heap-prof`.
fn allocation_profile(theme: &str) {
    profile_scene(
        theme,
        ide_core::runconfig::ProfileMeasure::Allocations,
        ide_workbench::model::profiler::Tab::Hotspots,
        "guides/profiling-and-resources/allocations",
    );
}

/// A CPU profile of the same program as a flame graph.
fn flame_graph(theme: &str) {
    profile_scene(
        theme,
        ide_core::runconfig::ProfileMeasure::default(),
        ide_workbench::model::profiler::Tab::Flame,
        "guides/profiling-and-resources/flame-graph",
    );
}

const REPORT_JS: &str = "// Builds the shop's sales report.

function price(order) {
  let cents = 0;
  for (let i = 0; i < 400; i++) cents = (cents * 31 + order * i) % 99991;
  return cents;
}

function loadOrders(count) {
  const orders = [];
  for (let id = 0; id < count; id++) {
    orders.push({ id, item: `item-${id % 97}`, cents: price(id) });
  }
  return orders;
}

function groupByItem(orders) {
  const groups = new Map();
  for (const order of orders) {
    const group = groups.get(order.item) ?? [];
    group.push({ ...order });
    groups.set(order.item, group);
  }
  return groups;
}

function render(groups) {
  const lines = [];
  for (const [item, orders] of groups) {
    const total = orders.reduce((sum, order) => sum + order.cents, 0);
    lines.push(`${item}: ${orders.length} orders, ${total} cents`);
  }
  return lines.join('\\n');
}

// Kept for the whole run, as a cache would be.
globalThis.orders = loadOrders(300000);
globalThis.groups = groupByItem(orders);
console.log(render(groups).length, orders.length);
";

fn profile_scene(
    theme: &str,
    measure: ide_core::runconfig::ProfileMeasure,
    tab: ide_workbench::model::profiler::Tab,
    page: &str,
) {
    use ide_core::profiling::ProfileState;
    use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
    let ws = themed(theme)
        .file(
            "package.json",
            "{ \"name\": \"shop-report\", \"version\": \"1.0.0\", \"private\": true }\n",
        )
        .file("report.js", REPORT_JS);
    let mut h = launch_trusted_sized(&ws, TALL);
    open_file(&mut h, &ws.path("report.js"));
    let _ = h.state_mut().ide.request_projects();
    wait_long(
        &mut h,
        "the project",
        |app| matches!(app.ide.projects(), ide_core::ProjectsState::Ready(r) if !r.projects.is_empty()),
    );
    let ide_core::ProjectsState::Ready(report) = h.state().ide.projects() else {
        unreachable!()
    };
    let project = report.projects[0].id.clone();
    let mut config = RunConfiguration::new("report", "Sales report", RunKind::Profile);
    config.project = Some(project);
    config.target = Some("report.js".into());
    config.profile_kind = measure;
    let ide = &mut h.state_mut().ide;
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    ide.select_run_configuration("report").unwrap();
    ide.profile_run_configuration("report").unwrap();
    h.state_mut().show_view("profiler");
    wait_long(&mut h, "the profile", |app| {
        app.ide
            .performance_profiles()
            .iter()
            .any(|p| p.state.is_finished())
    });
    let entry = h.state().ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.state, ProfileState::Ready, "{entry:?}");
    wait_long(&mut h, "the profile selected", |app| {
        app.profiler.selected.is_some()
    });
    tall_dock(&mut h);
    settle(&mut h);
    h.state_mut().profiler.tab = tab;
    settle(&mut h);
    shoot(&mut h, page, theme);
}

/// A logpoint's messages in the debug console, with the program stopped
/// at a breakpoint later on.
fn logpoints(theme: &str) {
    use ide_core::debug::BreakpointOptions;
    let ws = example(theme, "rust").file(
        "src/main.rs",
        "fn main() {\n    let basket = [1999, 450, 1200];\n    for price in basket {\n        println!(\"{}\", shop::with_vat(price));\n    }\n    let total = shop::basket_total(&basket);\n    println!(\"Total: {total}\");\n}\n",
    );
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1080.0));
    let lib = ws.path("src/lib.rs");
    open_file(&mut h, &ws.path("src/main.rs"));
    run_to_end(&mut h, ids::BUILD_TASK);
    let build = h.state().ide.task_runs().last().unwrap().id;
    let log = BreakpointOptions {
        log_message: Some("net is {net}".into()),
        ..BreakpointOptions::default()
    };
    let ide = &mut h.state_mut().ide;
    ide.set_breakpoint(&lib, 5, log, true).unwrap();
    ide.toggle_breakpoint(&lib, 11).unwrap();
    let target = h
        .state()
        .debug_targets()
        .into_iter()
        .find(|t| matches!(t, ide_workbench::model::debug::DebugTarget::Artifact { run, target } if *run == build && target == "shop"))
        .expect("the shop binary as a debug target");
    h.state_mut().debug.model.target = Some(target);
    h.key_press(Key::F5);
    wait_long(&mut h, "the breakpoint", |app| {
        app.ide.debug_position() == Some((lib.as_path(), 11))
    });
    h.state_mut().debug.model.tab = ide_workbench::model::debug::Tab::Console;
    tall_dock(&mut h);
    settle(&mut h);
    shoot(&mut h, "guides/debugging/logpoints", theme);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F5);
    frames(&mut h, 10);
}

/// The reference pages' data: every command and setting of the running
/// application, as `docs/docs/reference/data/{commands,settings}.json`.
/// Sorted and pretty-printed so a change shows as a small diff.
fn reference(_theme: &str) {
    use ide_core::extensions::{SettingScope, SettingValue};
    use ide_core::settings_catalogue::{Editable, ScopeKind, SettingKind};
    use ide_workbench::keys::Platform;
    use ide_workbench::model::keymap::shortcut_label;
    use serde_json::{Value, json};

    let ws = example("dark", "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    frames(&mut h, 4);
    let ide = &h.state().ide;

    let keymap = ide.keymap();
    let mut commands: Vec<Value> = ide
        .commands()
        .iter()
        .map(|c| {
            let other = shortcut_label(keymap, &c.id, Platform::Other);
            let mac = shortcut_label(keymap, &c.id, Platform::Mac);
            let when: Vec<&str> = c.meta.when.iter().map(|w| context_name(*w)).collect();
            json!({
                "id": c.id,
                "title": c.title,
                "category": c.meta.category,
                "source": c.source.label(),
                "shortcut": { "windowsLinux": other, "macos": mac },
                "when": when,
            })
        })
        .collect();
    commands.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));

    let mut settings: Vec<Value> = ide
        .settings_catalogue()
        .iter()
        .filter(|d| !d.secret)
        .map(|d| {
            let (kind, values, min, max) = match &d.kind {
                SettingKind::Bool => ("boolean", None, None, None),
                SettingKind::Integer { min, max } => {
                    ("integer", None, min.map(Value::from), max.map(Value::from))
                }
                SettingKind::Number { min, max } => {
                    ("number", None, min.map(Value::from), max.map(Value::from))
                }
                SettingKind::Text { .. } => ("string", None, None, None),
                SettingKind::Choice { values } => (
                    "enum",
                    Some(values.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>()),
                    None,
                    None,
                ),
                SettingKind::List { values } => ("list", values.clone(), None, None),
                SettingKind::Colour => ("colour", None, None, None),
            };
            let scopes: Vec<&str> = d
                .scopes
                .iter()
                .map(|s| match s {
                    ScopeKind::Application => "application",
                    ScopeKind::Language => "language",
                })
                .collect();
            json!({
                "key": d.key,
                "title": d.title,
                "description": d.description,
                "group": ide_workbench::model::settings::category_of(d.category).title(),
                "type": kind,
                "values": values,
                "min": min,
                "max": max,
                "default": d.default,
                "scopes": scopes,
                "restartNeeded": d.restart_needed,
                "readOnly": !matches!(d.editable, Editable::Yes),
            })
        })
        .collect();
    // Every bundled extension's settings, also of those off by default
    // (the rainbow extensions): this is a fresh profile, so the state is
    // the default one.
    let mut seen = std::collections::BTreeSet::new();
    let declared = ide
        .extensions()
        .records()
        .iter()
        .filter(|r| seen.insert(r.id.clone()))
        .filter_map(|r| Some((r.id.as_str(), r.is_enabled(), r.manifest.as_ref()?)))
        .flat_map(|(id, on, m)| {
            m.contributes
                .settings
                .iter()
                .map(move |s| (id, on, &m.contributes.setting_groups, s))
        });
    for (extension_id, enabled, groups, s) in declared {
        let group = s
            .group
            .as_ref()
            .and_then(|g| groups.iter().find(|x| &x.id == g))
            .map(|g| g.title.clone());
        let (kind, default, values) = match &s.value {
            SettingValue::Bool { default } => ("boolean", json!(default), None),
            SettingValue::Integer { default, .. } => ("integer", json!(default), None),
            SettingValue::String { default, .. } => ("string", json!(default), None),
            SettingValue::Enum {
                default, values, ..
            } => ("enum", json!(default), Some(values.clone())),
            SettingValue::List { default, .. } => ("list", json!(default), None),
            SettingValue::Colour { default, .. } => ("colour", json!(default), None),
            SettingValue::ColourSequence { default, .. } => {
                ("colourSequence", json!(default), None)
            }
        };
        let mut scopes = vec!["user"];
        for scope in [SettingScope::Workspace, SettingScope::Language] {
            if s.allows(scope) {
                scopes.push(if scope == SettingScope::Workspace {
                    "workspace"
                } else {
                    "language"
                });
            }
        }
        settings.push(json!({
            "key": format!("extensions.\"{extension_id}\".{}", s.id),
            "extension": extension_id,
            "extensionEnabledByDefault": enabled,
            "title": s.title,
            "description": s.description,
            "group": group,
            "type": kind,
            "values": values,
            "default": default,
            "scopes": scopes,
        }));
    }
    settings.sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/docs/reference/data");
    std::fs::create_dir_all(&dir).unwrap();
    for (file, list) in [("commands.json", commands), ("settings.json", settings)] {
        let text = serde_json::to_string_pretty(&strip_nulls(Value::Array(list))).unwrap();
        std::fs::write(dir.join(file), text + "\n").unwrap();
    }
}

fn context_name(c: ide_core::commands::CommandContext) -> &'static str {
    use ide_core::commands::CommandContext as C;
    match c {
        C::Workspace => "workspace",
        C::Trusted => "trusted",
        C::Editor => "editor",
        C::Selection => "selection",
        C::ExplorerFile => "explorerFile",
        C::ExplorerFolder => "explorerFolder",
    }
}

/// Leaves out absent fields, so entries list only what applies.
fn strip_nulls(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Array(items) => Value::Array(items.into_iter().map(strip_nulls).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, strip_nulls(v)))
                .collect(),
        ),
        other => other,
    }
}

type Scene = fn(&str);

/// Light and dark, or dark only (the default theme).
const BOTH: &[&str] = &["dark", "light"];
const DARK: &[&str] = &["dark"];

const SCENES: &[(&str, Scene, &[&str])] = &[
    (
        "guides/extensions/optional-program",
        extension_program,
        BOTH,
    ),
    ("guides/editor/image-recipe", image_recipe, BOTH),
    ("guides/editor/compose-names", compose_names, BOTH),
    ("guides/inspections/inspections", inspections, BOTH),
    (
        "guides/search-and-problems/structural-search",
        structural_search,
        BOTH,
    ),
    ("guides/frameworks/frameworks", frameworks, BOTH),
    ("guides/dependency-injection/window", injection, BOTH),
    ("guides/react/tree", react, BOTH),
    ("guides/accessibility-lens/folder", accessibility, BOTH),
    ("guides/gherkin/missing", gherkin, BOTH),
    ("guides/localization/table", localization, BOTH),
    ("guides/css-explorer/variables", css_explorer, BOTH),
    ("guides/coverage-lens/line", coverage_lens, BOTH),
    ("guides/binary-explorer/sizes", binary_explorer, BOTH),
    ("guides/hex-editor/bytes", hex_editor, BOTH),
    ("guides/test-lab/flaky", test_lab, BOTH),
    (
        "guides/editor/refactoring-preview",
        refactoring_preview,
        BOTH,
    ),
    ("guides/editor/call-hierarchy", call_hierarchy, BOTH),
    ("guides/editor/configuration-keys", config_keys, BOTH),
    ("guides/editor/minimap", minimap, BOTH),
    ("guides/toolbar/customize", customize_toolbar, BOTH),
    ("guides/testing/affected-tests", affected_tests, BOTH),
    (
        "guides/profiling-and-resources/allocations",
        allocation_profile,
        BOTH,
    ),
    (
        "guides/profiling-and-resources/flame-graph",
        flame_graph,
        BOTH,
    ),
    ("guides/debugging/logpoints", logpoints, BOTH),
    ("reference/data", reference, DARK),
    ("guides/debugging/predictions", rust_prediction, DARK),
    (
        "guides/debugging/prediction-hazards",
        python_prediction_hazard,
        DARK,
    ),
    ("guides/debugging/value-table", python_value_table, DARK),
    ("guides/debugging/threads", rust_threads, DARK),
    ("guides/debugging/tasks", python_tasks, DARK),
    ("guides/version-control/merge", vcs_merge, DARK),
    ("guides/editor/multi-caret", multi_caret, DARK),
    ("guides/editor-appearance/rainbow", rainbow, BOTH),
    ("guides/editor-appearance/indents", indents, BOTH),
    ("guides/clipboard-history/list", clipboard_history, BOTH),
    (
        "guides/file-templates/new",
        |t| file_templates(t, "new"),
        BOTH,
    ),
    (
        "guides/file-templates/from-file",
        |t| file_templates(t, "from-file"),
        BOTH,
    ),
    (
        "guides/file-templates/yours",
        |t| file_templates(t, "yours"),
        BOTH,
    ),
    (
        "guides/file-templates/project",
        |t| file_templates(t, "project"),
        BOTH,
    ),
    (
        "guides/gitignore/generate",
        |t| ignore_files(t, false),
        BOTH,
    ),
    ("guides/gitignore/test", |t| ignore_files(t, true), BOTH),
    (
        "guides/image-inspector/picture",
        |t| image_inspector(t, false),
        BOTH,
    ),
    (
        "guides/image-inspector/compared",
        |t| image_inspector(t, true),
        BOTH,
    ),
    (
        "guides/font-inspector/text",
        |t| font_inspector(t, "text"),
        BOTH,
    ),
    (
        "guides/font-inspector/characters",
        |t| font_inspector(t, "characters"),
        BOTH,
    ),
    (
        "guides/font-inspector/compared",
        |t| font_inspector(t, "compared"),
        BOTH,
    ),
    ("guides/scratchpads/window", |t| scratchpads(t, false), BOTH),
    ("guides/scratchpads/new", |t| scratchpads(t, true), BOTH),
    ("guides/smart-paste/data", |t| paste_special(t, false), BOTH),
    (
        "guides/smart-paste/string",
        |t| paste_special(t, true),
        BOTH,
    ),
    ("guides/cron-studio/window", |t| cron_studio(t, false), BOTH),
    ("guides/cron-studio/problem", |t| cron_studio(t, true), BOTH),
    (
        "guides/regex-playground/text",
        |t| regex_play(t, ide_workbench::model::regex_play::Page::Text),
        BOTH,
    ),
    (
        "guides/regex-playground/cases",
        |t| regex_play(t, ide_workbench::model::regex_play::Page::Cases),
        BOTH,
    ),
    (
        "guides/regex-playground/explanation",
        |t| regex_play(t, ide_workbench::model::regex_play::Page::Explain),
        BOTH,
    ),
    ("guides/json-schema/structure", schema_structure, BOTH),
    ("guides/json-schema/check", schema_check, BOTH),
    ("guides/json-schema/samples", schema_samples, BOTH),
    ("guides/json-schema/changes", schema_changes, BOTH),
    ("guides/build-reports/report", build_report_cargo, BOTH),
    ("guides/build-reports/why", build_report_why, BOTH),
    ("guides/build-reports/compare", build_report_compare, BOTH),
    ("guides/build-reports/failed", build_report_failed, BOTH),
    ("guides/code-health/files", code_health, BOTH),
    (
        "guides/documentation-checks/signatures",
        documentation_checks,
        BOTH,
    ),
    ("guides/entity-framework/add", entity_framework, BOTH),
    ("guides/crash-lab/stack", crash_stack, BOTH),
    ("guides/crash-lab/panic", crash_panic, BOTH),
    ("guides/crash-lab/rebuilt", crash_rebuilt, BOTH),
    ("guides/memory-layout/type", layout_type, BOTH),
    ("guides/memory-layout/variants", layout_variants, BOTH),
    ("guides/memory-layout/before", layout_before, BOTH),
    ("guides/memory-layout/nothing", layout_nothing, BOTH),
    ("guides/generated-code/files", generated_files, BOTH),
    ("guides/generated-code/origin", generated_origin, BOTH),
    ("guides/generated-code/expansion", generated_expansion, BOTH),
    (
        "guides/generated-code/preprocessed",
        generated_preprocessed,
        BOTH,
    ),
    ("guides/snapshots/review", snapshots_review, BOTH),
    ("guides/snapshots/picture", snapshots_picture, BOTH),
    ("guides/snapshots/accept", snapshots_accept, BOTH),
    ("guides/snapshots/inline", snapshots_inline, BOTH),
    ("guides/openapi/explorer", api_explorer, BOTH),
    ("guides/openapi/request", api_request, BOTH),
    ("guides/openapi/changes", api_changes, BOTH),
    ("guides/openapi/code", api_code, BOTH),
    ("guides/data-tools/query", data_query, BOTH),
    ("guides/data-tools/convert", data_convert, BOTH),
    ("guides/data-tools/compare", data_compare, BOTH),
    ("guides/csv/columns", csv_columns, BOTH),
    ("guides/csv/table", csv_table, BOTH),
    ("guides/bookmarks/window", bookmarks_window, BOTH),
    ("guides/todo-explorer/window", todo_explorer, BOTH),
    ("guides/todo-explorer/menu", todo_menu, BOTH),
    ("guides/editor-appearance/error-lens", error_lens, BOTH),
    (
        "guides/editor-appearance/error-lens-fix",
        error_lens_fix,
        BOTH,
    ),
    ("guides/editor-appearance/colours", colours, BOTH),
    (
        "guides/editor-appearance/colours-change",
        colours_change,
        BOTH,
    ),
    ("guides/editor-appearance/icons", icons, BOTH),
    ("guides/editor-appearance/icons-larger", icons_larger, BOTH),
    ("guides/editor-appearance/numbers", numbers, BOTH),
    (
        "guides/editor-appearance/numbers-explain",
        numbers_explain,
        BOTH,
    ),
    ("guides/editor-appearance/characters", characters, BOTH),
    (
        "guides/editor-appearance/characters-inspect",
        characters_inspect,
        BOTH,
    ),
    ("languages/sql/plan", sql_plan, DARK),
    ("guides/http-client/response", http_client, DARK),
    ("guides/version-control/history", vcs_history, DARK),
    ("guides/version-control/blame", vcs_blame, DARK),
    ("guides/version-control/line-change", vcs_lens, BOTH),
    ("guides/version-control/diff", vcs_diff, BOTH),
    (
        "guides/debugging/run-configurations",
        run_configurations,
        DARK,
    ),
    ("guides/debugging/web-page", web_page, DARK),
    ("guides/tasks/run-settings", run_settings, DARK),
    ("guides/local-history/local-history", local_history, DARK),
    ("guides/editor-appearance/appearance", appearance, BOTH),
    ("guides/keyboard/keymap", keyboard, DARK),
    ("getting-started/running/trust", trust_prompt, DARK),
    ("guides/editor/completion", rust_completion, BOTH),
    ("guides/tasks/tasks", tasks_view, DARK),
    ("guides/tasks/choose-build-task", choose_build_task, DARK),
    ("guides/setup/folder-needs", folder_needs, DARK),
    ("guides/setup/dev-container", dev_container, DARK),
    ("guides/setup/managed-tools", managed_tools, DARK),
    ("guides/setup/missing-components", missing_components, DARK),
    ("guides/setup/project-variables", project_variables, DARK),
    ("guides/notifications/plan", run_plan, BOTH),
    (
        "guides/search-and-problems/problems-badge",
        problems_badge,
        BOTH,
    ),
    (
        "getting-started/troubleshooting/invalidate-caches",
        invalidate_caches,
        BOTH,
    ),
    (
        "getting-started/troubleshooting/problem-report",
        problem_report,
        BOTH,
    ),
    ("guides/indexing/power-save", power_save, BOTH),
    ("guides/search-and-problems/text-index", text_index, BOTH),
    ("guides/toolbar/symbol-index", symbol_index, BOTH),
    ("guides/ai/no-provider", ai_no_provider, DARK),
    ("guides/ai/keys", ai_keys, DARK),
    ("guides/ai/agents", ai_agents, BOTH),
    ("architecture/services/services", services, BOTH),
    ("architecture/services/suggested", service_connections, BOTH),
    ("guides/services/add", bundled_service, BOTH),
    ("guides/services/compose", compose_project, BOTH),
    ("guides/services/build", images_and_registries, BOTH),
    ("guides/services/volume", volumes_and_networks, BOTH),
    ("guides/services/run-container", engine_runs, BOTH),
    (
        "architecture/services/terminal-question",
        service_runs,
        BOTH,
    ),
    ("guides/ai/agent-definition", ai_management, BOTH),
    ("guides/ai/agent-freshness", ai_agent_freshness, BOTH),
    ("guides/ai/external-agent", ai_external_agent, BOTH),
    ("guides/ai/agent-tests", ai_agent_tests, BOTH),
    ("guides/ai/agent-profile", ai_agent_profile, BOTH),
    ("guides/ai/agent-commit", ai_agent_commit, BOTH),
    ("guides/ai/agent-http", ai_agent_http, BOTH),
    ("guides/ai/agent-build", ai_agent_build, BOTH),
    ("guides/ai/run-files", ai_run_files, BOTH),
    ("guides/ai/run-review", ai_run_review, BOTH),
    ("guides/ai/references", ai_references, BOTH),
    ("guides/ai/chat", ai_chat, BOTH),
    ("guides/ai/context", ai_context, BOTH),
    ("guides/ai/citations", ai_citations, BOTH),
    ("guides/ai/sessions", ai_sessions, BOTH),
    ("guides/ai/unsaved", ai_unsaved, DARK),
    ("guides/ai/conversation", ai_conversation, BOTH),
    (
        "guides/notifications/notifications",
        notifications_view,
        DARK,
    ),
    (
        "guides/profiling-and-resources/program",
        program_over_time,
        DARK,
    ),
    (
        "guides/profiling-and-resources/record",
        record_running,
        DARK,
    ),
    (
        "guides/profiling-and-resources/resources",
        resources_view,
        DARK,
    ),
    ("guides/dependencies/dependencies", dependencies_view, DARK),
    ("guides/dependencies/version-lens", dependency_lens, BOTH),
    ("languages/rust/editor", rust_editor, BOTH),
    (
        "languages/rust/choose-toolchain",
        choose_rust_toolchain,
        DARK,
    ),
    ("languages/csharp/editor", csharp_editor, DARK),
    ("languages/python/editor", python_editor, DARK),
    (
        "languages/python/choose-interpreter",
        choose_interpreter,
        DARK,
    ),
    ("languages/java/editor", java_editor, DARK),
    ("languages/javascript/editor", typescript_editor, DARK),
    ("languages/cpp/editor", cpp_editor, DARK),
    ("getting-started/running/welcome", welcome, BOTH),
    ("languages/sql/problems", sql_problems, DARK),
    ("languages/sql/completion", sql_completion, DARK),
    ("languages/sql/highlighting", sql_highlighting, BOTH),
    ("languages/sql/in-strings", sql_in_strings, BOTH),
    (
        "guides/search-and-problems/command-palette",
        command_palette,
        DARK,
    ),
    ("guides/editor/hover", rust_hover, BOTH),
    (
        "guides/editor/rename-while-indexing",
        rust_rename_while_indexing,
        BOTH,
    ),
    (
        "guides/version-control/change-impact",
        vcs_change_impact,
        BOTH,
    ),
    ("guides/architecture/architecture", architecture, BOTH),
    ("guides/architecture/packages", architecture_packages, BOTH),
    (
        "guides/version-control/history-context",
        vcs_history_context,
        BOTH,
    ),
    (
        "guides/version-control/change-requests",
        vcs_change_requests,
        BOTH,
    ),
    ("guides/testing/test-results", rust_tests, DARK),
    ("guides/debugging/stopped-debugger", rust_debug, DARK),
    ("guides/version-control/changes", vcs_changes, DARK),
    (
        "guides/search-and-problems/find-in-files",
        find_in_files,
        DARK,
    ),
    ("guides/terminal/terminal", terminal, DARK),
    ("guides/settings/settings-dialog", settings, DARK),
    ("guides/settings/index-space", index_space, DARK),
    ("guides/settings/language-features", language_features, BOTH),
    (
        "guides/settings/language-server-mode",
        language_server_mode,
        DARK,
    ),
    ("guides/extensions/extensions-view", extensions, DARK),
    ("guides/extensions/disable-prompt", extension_disable, DARK),
    ("guides/extensions/install-package", extension_install, DARK),
    ("guides/extensions/git-extension", extension_git, DARK),
    (
        "guides/extensions/theme-pack-disabled",
        extension_theme_pack,
        DARK,
    ),
    ("guides/extensions/ai-extensions", extension_ai, DARK),
    (
        "guides/extensions/workspace-enablement",
        extension_workspace_enablement,
        DARK,
    ),
    ("guides/extensions/profiles", extension_profiles, DARK),
    ("guides/extensions/icon-pack", extension_icon_pack, DARK),
    ("guides/extensions/color-theme", extension_color_theme, BOTH),
    ("guides/extensions/views-and-tabs", extension_surfaces, BOTH),
    ("guides/extensions/schema", extension_schema, BOTH),
    (
        "guides/extensions/run-template",
        extension_run_template,
        BOTH,
    ),
    ("guides/settings/high-contrast", high_contrast, BOTH),
    ("guides/settings/fonts", appearance_fonts, DARK),
    ("guides/extensions/diagnostics", extension_diagnostics, DARK),
];

#[test]
#[ignore = "writes the documentation's screenshots; run on demand"]
fn docs_screenshots() {
    for (name, scene, themes) in SCENES {
        if !wanted(name) {
            continue;
        }
        for theme in *themes {
            scene(theme);
        }
    }
}
