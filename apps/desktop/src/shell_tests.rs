//! NF-011: the shell through the real application: rails, docks and
//! their layout, editor groups and tabs, the pickers, the status bar and
//! the run toolbar, driven by keys, the pointer and the accessibility
//! tree; plus a slow and a disconnecting workspace target.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::commands::ids;
use ide_workbench::model::layouts::Layouts;
use ide_workbench::model::views::{Dock, dock_of};

use super::super::AxiomApp;
use super::kit::{Workspace, assert_every_control_named, frames, press, type_text, wait_until};

fn workspace() -> Workspace {
    Workspace::new()
        .file("src/main.rs", "fn main() {\n    helper();\n}\n")
        .file("src/helper.rs", "pub fn helper() {}\n")
        .file("notes.md", "# Notes\n")
}

fn opened(ws: &Workspace) -> Harness<'static, AxiomApp> {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 3);
    h
}

fn open(h: &mut Harness<'static, AxiomApp>, ws: &Workspace, rel: &str) {
    let path = ws.path(rel);
    let ctx = h.ctx.clone();
    h.state_mut().open_file(&path);
    let _ = ctx;
    wait_until(h, "the file to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path == path)
    });
}

fn command(h: &mut Harness<'static, AxiomApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 2);
}

fn focused_label(h: &Harness<'static, AxiomApp>) -> Option<String> {
    h.query_by(|n| n.is_focused())
        .and_then(|n| n.accesskit_node().label())
}

/// Every control of the frame has a role and a name, and the rails, the
/// status bar and the run toolbar are in the tree.
#[test]
fn the_shell_is_named_for_assistive_technology() {
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    frames(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    for title in ["Explorer", "Search", "Run and Debug", "AI"] {
        h.get_by_role_and_label(Role::Tab, title);
    }
    // The status bar, in the core's order.
    h.get_by_label("Restricted");
    assert!(h.query_by_label("Sharing off").is_some() || h.query_by_label("Sharing on").is_some());
    h.get_by_label("Ln 1, Col 1");
    h.get_by_label("Saved");
    // The run toolbar, bound to the commands.
    h.get_by_label_contains("Run Build Task");
    h.get_by_label_contains("Run Test Task");
    h.get_by_label_contains("Start or Continue Debugging");
    // The editor group's tab and its close button.
    let tab = h.get_by_role_and_label(Role::Tab, "main.rs");
    assert_eq!(tab.accesskit_node().is_selected(), Some(true));
    h.get_by_label("Close main.rs");
}

/// Tab reaches the rails; Enter on a rail button shows its view, again
/// collapses the side bar.
#[test]
fn the_rails_are_reachable_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    let mut seen = Vec::new();
    for _ in 0..80 {
        press(&mut h, Modifiers::NONE, Key::Tab);
        let label = focused_label(&h);
        if label.as_deref() == Some("Search") {
            break;
        }
        seen.push(label);
    }
    assert_eq!(
        focused_label(&h).as_deref(),
        Some("Search"),
        "Tab never reached the Search rail button: {seen:?}"
    );
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 2);
    assert_eq!(h.state().shell.layout().activity, "search");
    assert!(h.state().shell.layout().sidebar_visible);
    assert_eq!(
        h.get_by_role_and_label(Role::Tab, "Search")
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 2);
    assert!(!h.state().shell.layout().sidebar_visible, "collapsed");
}

/// Views move between docks and the layout is kept for the workspace;
/// distraction-free hides every dock; reset restores the defaults.
#[test]
fn docks_follow_the_model_and_the_layout_is_kept_per_workspace() {
    let ws = workspace();
    let mut h = opened(&ws);
    command(&mut h, "view.togglePanel");
    for title in ["Problems", "References", "Tasks", "Terminal", "Output"] {
        h.get_by_role_and_label(Role::Tab, title);
    }
    h.get_by_role_and_label(Role::Tab, "Output").click();
    frames(&mut h, 2);
    assert_eq!(h.state().shell.layout().panel_activity, "output");

    // The rail's menu moves Search to the right side bar.
    h.get_by_role_and_label(Role::Tab, "Search")
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Move to Right Side").click();
    frames(&mut h, 3);
    assert_eq!(dock_of(h.state().shell.layout(), "search"), Dock::Right);
    assert!(h.state().shell.layout().right_visible);
    assert_eq!(h.state().shell.layout().right_activity, "search");

    command(&mut h, "view.distractionFree");
    assert!(h.query_by_role_and_label(Role::Tab, "Explorer").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Problems").is_none());
    command(&mut h, "view.distractionFree");

    // Written when no pointer is down; read back for this workspace.
    frames(&mut h, 2);
    let stored = Layouts::load(
        &ide_core::config::ConfigPaths::at(&ws.config).workbench_state(),
        Some(&ws.root),
    );
    assert_eq!(dock_of(&stored.layout, "search"), Dock::Right);
    assert!(stored.layout.panel_visible);

    command(&mut h, "view.resetLayout");
    assert_eq!(dock_of(h.state().shell.layout(), "search"), Dock::Left);
    assert!(!h.state().shell.layout().panel_visible);
}

/// A side bar's width is the layout's: dragging the splitter changes it,
/// and a reset of the stored layout is drawn at once.
#[test]
fn the_side_bar_width_is_the_layouts() {
    let ws = workspace();
    let mut h = opened(&ws);
    let width = h.state().shell.layout().sidebar_width;
    assert_eq!(width, 240, "default");
    // Drag the side bar's edge, just right of its close button, 100
    // points to the right.
    let close = h.get_by_label("Close side bar").rect();
    let edge = egui::pos2(close.right() + 6.0, 400.0);
    super::kit::drag(
        &mut h,
        edge,
        edge + egui::vec2(100.0, 0.0),
        8,
        Modifiers::NONE,
    );
    frames(&mut h, 3);
    let dragged = h.state().shell.layout().sidebar_width;
    assert!(
        (320..=360).contains(&dragged),
        "the drag reached the layout: {dragged}"
    );
    h.state_mut().shell.change_layout(|l| l.sidebar_width = 200);
    frames(&mut h, 3);
    assert_eq!(
        h.state().shell.layout().sidebar_width,
        200,
        "the model wins"
    );
}

/// The command palette and quick open from the keyboard only.
#[test]
fn the_palette_and_quick_open_work_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::ComboBox, "Command palette");
    type_text(&mut h, "toggle bottom panel");
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::ListBoxOption, "Toggle Bottom Panel");
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 2);
    assert!(h.state().shell.palette.is_none());
    assert!(h.state().shell.layout().panel_visible);

    // Quick open: a file by name.
    press(&mut h, Modifiers::COMMAND, Key::P);
    frames(&mut h, 2);
    type_text(&mut h, "helper");
    wait_until(&mut h, "the file list", |app| app.ide.file_list_ready());
    frames(&mut h, 2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_until(&mut h, "helper.rs to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with("helper.rs"))
    });

    // `#`: workspace symbols; no server runs, so none answer.
    command(&mut h, "go.workspaceSymbol");
    h.get_by_label("Type a symbol name");
    type_text(&mut h, "helper");
    wait_until(&mut h, "the symbol query", |app| {
        app.ide
            .workspace_symbols()
            .is_some_and(|s| s.query == "helper")
    });
    frames(&mut h, 2);
    let status =
        ide_workbench::model::palette::symbol_status(h.state().ide.workspace_symbols(), "helper")
            .expect("no symbols without a server");
    h.get_by_label(&status);
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().shell.palette.is_none());
    assert!(
        h.state().ide.workspace_symbols().is_none(),
        "closing stops the servers' work"
    );
}

/// Tabs: pin, split, close, reopen and drag to reorder.
#[test]
fn tabs_pin_split_close_reopen_and_drag() {
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    open(&mut h, &ws, "notes.md");
    command(&mut h, "view.togglePinEditor");
    h.get_by_role_and_label(Role::Tab, "notes.md, pinned");
    let tabs = |h: &Harness<'static, AxiomApp>| -> Vec<String> {
        h.state().shell.groups.groups[0]
            .tabs
            .iter()
            .filter_map(|d| h.state().ide.document(*d).map(|d| d.file_name()))
            .collect()
    };
    assert_eq!(tabs(&h), ["notes.md", "main.rs"], "pinned first");

    // Drag main.rs onto notes.md: pinned tabs stay first.
    open(&mut h, &ws, "src/helper.rs");
    assert_eq!(tabs(&h), ["notes.md", "main.rs", "helper.rs"]);
    let centre = |h: &Harness<'static, AxiomApp>, label: &str| {
        let b = h
            .get_by_role_and_label(Role::Tab, label)
            .accesskit_node()
            .bounding_box()
            .unwrap();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    };
    let from = centre(&h, "helper.rs");
    let to = centre(&h, "main.rs");
    super::kit::drag(&mut h, from, to, 6, Modifiers::NONE);
    frames(&mut h, 2);
    assert_eq!(tabs(&h), ["notes.md", "helper.rs", "main.rs"]);

    command(&mut h, "view.splitEditor");
    assert_eq!(h.state().shell.groups.groups.len(), 2);
    assert_eq!(h.get_all_by_role(Role::MultilineTextInput).count(), 2);
    // Ctrl+W in the new group closes only its tab.
    press(&mut h, Modifiers::COMMAND, Key::W);
    frames(&mut h, 2);
    assert_eq!(h.state().shell.groups.groups.len(), 1);
    assert_eq!(tabs(&h).len(), 3, "still open in the first group");

    // Closing it for good, then reopening it.
    h.get_by_label("Close helper.rs").click();
    frames(&mut h, 2);
    assert_eq!(tabs(&h), ["notes.md", "main.rs"]);
    command(&mut h, "view.reopenClosedEditor");
    wait_until(&mut h, "helper.rs to reopen", |app| {
        app.shell.groups.groups[0].tabs.len() == 3
    });
}

/// A status item runs its command: the trust item asks for confirmation.
#[test]
fn status_items_run_their_commands() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.get_by_label("Restricted").click();
    frames(&mut h, 2);
    assert!(
        matches!(h.state().dialog, Some(super::super::Dialog::ConfirmTrust)),
        "trusting a folder is confirmed first"
    );
}

/// The Output view reads the core's notices channel and this window's
/// own channel.
#[test]
fn the_output_view_shows_core_and_window_messages() {
    let ws = workspace().settings("this is = = not toml");
    let mut h = opened(&ws);
    command(&mut h, "view.showOutput");
    frames(&mut h, 3);
    assert!(h.state().shell_view_shown("output"));
    assert!(
        h.query_all_by_label_contains("settings").count() >= 2,
        "the core's settings notice is listed besides its toast"
    );
    // A refusal of this window lands in the Workbench channel.
    command(&mut h, ids::RENAME_FILE);
    h.state_mut().output.select("workbench");
    frames(&mut h, 2);
    assert!(
        h.query_all_by_label_contains("Open a saved file first")
            .count()
            >= 2,
        "the refusal is listed in the Workbench channel besides its toast"
    );
}

/// NF-008's synthetic target: a slow folder never blocks the frame, and a
/// disconnected one is shown in the status bar while editing continues.
#[test]
fn a_slow_or_disconnected_folder_never_blocks_the_shell() {
    use ide_core::testing::TestTarget;
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "notes.md");
    let root = h.state().ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut h.state_mut().ide, root, "box");
    frames(&mut h, 2);
    h.get_by_label("Connected: box");

    // Opening a file takes 2 s; frames keep coming meanwhile.
    remote.set_latency(Duration::from_secs(2));
    let path = ws.path("src/main.rs");
    h.state_mut().open_file(&path);
    let started = Instant::now();
    let mut slow = Duration::ZERO;
    for _ in 0..20 {
        let t = Instant::now();
        h.step();
        slow = slow.max(t.elapsed());
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the frames did not wait"
    );
    assert!(
        slow < Duration::from_millis(500),
        "no frame waited: {slow:?}"
    );
    // Typing continues in the open editor while the open is pending.
    h.get_by_label("Editor: notes.md").click();
    frames(&mut h, 2);
    type_text(&mut h, "x");
    frames(&mut h, 2);
    assert!(
        h.state()
            .ide
            .documents()
            .any(|d| d.path.ends_with("notes.md") && d.is_dirty())
    );
    wait_until(&mut h, "the slow open", |app| {
        app.ide.documents().any(|d| d.path == path)
    });

    remote.disconnect(&mut h.state_mut().ide);
    frames(&mut h, 2);
    h.get_by_label("Disconnected: box");
    type_text(&mut h, "y");
    frames(&mut h, 2);
    remote.reconnect(&mut h.state_mut().ide);
    frames(&mut h, 3);
    assert!(h.query_by_label("Disconnected: box").is_none());
}

/// Tab titles that need font fallback, emoji or right-to-left shaping are
/// laid out by the editor view's layout, named in full for assistive
/// technology, and a long one is cut with an ellipsis instead of widening
/// the strip.
#[test]
fn tab_titles_are_laid_out_by_the_editor_layout() {
    let long = format!("{}.txt", "very_long_name_".repeat(12));
    let ws = workspace()
        .file("names/שלום 🎉.md", "x\n")
        .file(&format!("names/{long}"), "y\n");
    let mut h = opened(&ws);
    let before = h.state().labels.laid;
    // The Explorer draws names with the toolkit until NF-012 (tofu for
    // emoji, which the harness refuses): the files are in a folder it
    // keeps closed.
    open(&mut h, &ws, "names/שלום 🎉.md");
    open(&mut h, &ws, &format!("names/{long}"));
    frames(&mut h, 2);
    assert!(h.state().labels.laid > before);
    h.get_by_role_and_label(Role::Tab, "שלום 🎉.md");
    let tab = h.get_by_role_and_label(Role::Tab, &long);
    assert!(
        tab.rect().width() <= ide_workbench::model::tokens::sorite_dark().sizes.max_tab + 24.0,
        "a long title is cut: {:?}",
        tab.rect()
    );
}

/// The shell in a dark and a light theme as a scene summary: the tree a
/// screen reader walks (font-independent) and the large filled areas
/// (panels, bars, the editor) with their colours, in 4-point steps. Text
/// widths of user labels depend on the system's fonts and are left out.
/// Snapshots live in `apps/desktop/snapshots/`; after an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p axiom-desktop shell::the_shell_scene`.
#[test]
fn the_shell_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        let ws = workspace().settings(&format!("theme = \"builtin.{theme}\"\n"));
        let mut h = opened(&ws);
        open(&mut h, &ws, "src/main.rs");
        command(&mut h, "view.togglePanel");
        frames(&mut h, 3);
        let root_name = ws.root.file_name().unwrap().to_string_lossy().into_owned();
        let mut scene = String::from("# tree\n");
        for line in super::kit::outline(h.root().accesskit_node()) {
            // Shortcut labels differ per platform (Ctrl+ or Cmd symbols).
            let line = match line.rfind(" (") {
                Some(i) if line.ends_with(")\"") => format!("{}\"", &line[..i]),
                _ => line,
            };
            let line = line
                .replace(&root_name, "<root>")
                .replace("Sharing on", "Sharing <state>")
                .replace("Sharing off", "Sharing <state>");
            scene.push_str(&line);
            scene.push('\n');
        }
        scene.push_str("# fills\n");
        let snap = |v: f32| (v / 4.0).round() as i32 * 4;
        let mut fills = Vec::new();
        fn rects(shape: &egui::Shape, out: &mut Vec<(egui::Rect, egui::Color32)>) {
            match shape {
                egui::Shape::Rect(r) if r.fill.a() > 0 => out.push((r.rect, r.fill)),
                egui::Shape::Vec(v) => v.iter().for_each(|s| rects(s, out)),
                _ => {}
            }
        }
        for clipped in &h.output().shapes {
            rects(&clipped.shape, &mut fills);
        }
        for (r, c) in fills {
            let r = r.intersect(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                h.ctx.content_rect().size(),
            ));
            if r.width() * r.height() < 4000.0 {
                continue;
            }
            scene.push_str(&format!(
                "{} {} {} {} #{:02x}{:02x}{:02x}{:02x}\n",
                snap(r.min.x),
                snap(r.min.y),
                snap(r.width()),
                snap(r.height()),
                c.r(),
                c.g(),
                c.b(),
                c.a()
            ));
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("shell-{theme}.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!("the {theme} shell differs from {}:\n{diff}", path.display());
        }
    }
}

/// UI-002: switching theme at run time restyles the chrome from the
/// tokens on the next frame, without a restart, and the editor follows.
#[test]
fn a_theme_switch_restyles_the_chrome_at_once() {
    use ide_workbench::model::tokens;
    let ws = workspace().settings("theme = \"builtin.dark\"\n");
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    frames(&mut h, 2);
    let dark = tokens::sorite_dark().palette;
    assert_eq!(
        h.ctx.global_style().visuals.panel_fill,
        crate::style::color(dark.panel)
    );
    command(&mut h, "view.toggleTheme");
    frames(&mut h, 2);
    let light = tokens::sorite_light().palette;
    assert_eq!(crate::style::tokens(&h.ctx).palette, light);
    assert_eq!(
        h.ctx.global_style().visuals.panel_fill,
        crate::style::color(light.panel)
    );
    assert_eq!(
        tokens::theme_label(h.state().ide.theme()),
        "Sorite Light",
        "the built-in light theme is shown as Sorite Light"
    );
    let background = tokens::editor_theme(h.state().ide.theme()).background;
    assert_eq!(
        background, light.editor,
        "the editor takes the token surface"
    );
}

/// UI-003 (closes the NF-011 gap): a dock's resize handle is named after
/// its tool and moves with the keyboard; the layout keeps the size.
#[test]
fn a_dock_resizes_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    frames(&mut h, 2);
    let before = h.state().shell.layout().sidebar_width;
    let handle = h.get_by_label("Resize Explorer");
    assert_eq!(handle.accesskit_node().role(), Role::Splitter);
    handle.focus();
    // egui keeps arrow keys on a control from its second focused frame.
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 3);
    assert_eq!(h.state().shell.layout().sidebar_width, before + 16);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    frames(&mut h, 3);
    assert_eq!(h.state().shell.layout().sidebar_width, before + 16 - 64);
    h.key_press(Key::Home);
    frames(&mut h, 3);
    // Home reaches the narrowest the panel goes (the range is the
    // panel's content; the layout records its outer width).
    let narrowest = h.state().shell.layout().sidebar_width;
    let min = ide_workbench::model::tokens::sorite_dark().sizes.side_min as u32;
    assert!((min..min + 16).contains(&narrowest), "{narrowest}");
    h.key_press(Key::ArrowLeft);
    frames(&mut h, 3);
    assert_eq!(h.state().shell.layout().sidebar_width, narrowest);
    assert!(h.get_by_label("Resize Explorer").is_focused(), "focus stays on the handle");
}

/// UI-003 (closes the NF-011 gap): Shift+F10 opens a focused tab's
/// context menu, below the tab.
#[test]
fn a_focused_tab_opens_its_menu_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    frames(&mut h, 2);
    assert!(h.query_by_label("Split Right").is_none());
    h.get_by_label("main.rs").focus();
    frames(&mut h, 2);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    frames(&mut h, 2);
    assert!(h.query_by_label("Split Right").is_some(), "the tab's menu is open");
}
