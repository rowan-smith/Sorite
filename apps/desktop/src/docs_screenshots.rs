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
//! cargo test -p axiom-desktop --bin axiom docs_screenshots -- --ignored --test-threads=1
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
fn launch(ws: &Workspace, open: PathBuf, size: egui::Vec2) -> Harness<'static, AxiomApp> {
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
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()))
}

/// The application on the workspace's root folder, trusted (the pictures
/// show the workbench as a user who trusts their own project sees it).
fn launch_trusted(ws: &Workspace) -> Harness<'static, AxiomApp> {
    launch_trusted_sized(ws, SIZE)
}

fn launch_trusted_sized(ws: &Workspace, size: egui::Vec2) -> Harness<'static, AxiomApp> {
    let mut h = launch(ws, ws.root.clone(), size);
    frames(&mut h, 2);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    frames(&mut h, 2);
    h
}

fn shoot(h: &mut Harness<'static, AxiomApp>, scene: &str, theme: &str) {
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

fn open_file(h: &mut Harness<'static, AxiomApp>, path: &Path) {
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
fn wait_for_server(h: &mut Harness<'static, AxiomApp>) {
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
fn wait_long(h: &mut Harness<'static, AxiomApp>, what: &str, done: impl Fn(&AxiomApp) -> bool) {
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    while !done(h.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frames(h, 2);
}

/// Put the caret on the first `needle` of 1-based `line`, with keys.
fn caret_on(h: &mut Harness<'static, AxiomApp>, line: usize, needle: &str) {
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
fn run_to_end(h: &mut Harness<'static, AxiomApp>, id: &str) {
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
    shoot(&mut h, "guides/sql/problems", theme);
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
    shoot(&mut h, "guides/sql/completion", theme);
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
    shoot(
        &mut h,
        "guides/navigation-and-search/command-palette",
        theme,
    );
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
    let ws = example(theme, "rust");
    let mut h = launch_trusted_sized(&ws, egui::vec2(1280.0, 1080.0));
    let lib = ws.path("src/lib.rs");
    let main = ws.path("src/main.rs");
    open_file(&mut h, &main);
    run_to_end(&mut h, ids::BUILD_TASK);
    let build = h.state().ide.task_runs().last().unwrap().id;
    h.state_mut().ide.toggle_breakpoint(&lib, 11).unwrap();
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
        app.ide.debug_position() == Some((lib.as_path(), 11))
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
    shoot(&mut h, "guides/run-and-debug/stopped-debugger", theme);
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
    shoot(&mut h, "customisation/settings/settings-dialog", theme);
}

/// The Extensions view: the bundled extensions.
fn extensions(theme: &str) {
    let ws = example(theme, "rust");
    let mut h = launch_trusted(&ws);
    open_file(&mut h, &ws.path("src/main.rs"));
    command(&mut h, ids::MANAGE_EXTENSIONS);
    frames(&mut h, 4);
    shoot(&mut h, "customisation/extensions/extensions-view", theme);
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
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()));
    frames(&mut h, 6);
    shoot(&mut h, "getting-started/first-steps/welcome", theme);
}

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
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
        .env("HOME", root)
        .output()
        .expect("git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

type Scene = fn(&str);

/// Light and dark, or dark only (the default theme).
const BOTH: &[&str] = &["dark", "light"];
const DARK: &[&str] = &["dark"];

const SCENES: &[(&str, Scene, &[&str])] = &[
    ("getting-started/first-steps/welcome", welcome, BOTH),
    ("guides/sql/problems", sql_problems, DARK),
    ("guides/sql/completion", sql_completion, DARK),
    (
        "guides/navigation-and-search/command-palette",
        command_palette,
        DARK,
    ),
    ("guides/editor/hover", rust_hover, BOTH),
    ("guides/testing/test-results", rust_tests, DARK),
    ("guides/run-and-debug/stopped-debugger", rust_debug, DARK),
    ("guides/version-control/changes", vcs_changes, DARK),
    (
        "guides/search-and-problems/find-in-files",
        find_in_files,
        DARK,
    ),
    ("guides/terminal/terminal", terminal, DARK),
    ("customisation/settings/settings-dialog", settings, DARK),
    ("customisation/extensions/extensions-view", extensions, DARK),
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
