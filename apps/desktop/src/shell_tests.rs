//! NF-011: the shell through the real application: rails, docks and
//! their layout, editor groups and tabs, the pickers, the status bar and
//! the run toolbar, driven by keys, the pointer and the accessibility
//! tree; plus a slow and a disconnecting workspace target.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use ide_core::commands::ids;
use ide_workbench::model::layouts::Layouts;
use ide_workbench::model::shell::TabKey;
use ide_workbench::model::views::{Dock, dock_of};

use super::super::SoriteApp;
use super::kit::{Workspace, assert_every_control_named, frames, press, type_text, wait_until};

fn workspace() -> Workspace {
    Workspace::new()
        .file("src/main.rs", "fn main() {\n    helper();\n}\n")
        .file("src/helper.rs", "pub fn helper() {}\n")
        .file("notes.md", "# Notes\n")
}

fn opened(ws: &Workspace) -> Harness<'static, SoriteApp> {
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 3);
    h
}

fn open(h: &mut Harness<'static, SoriteApp>, ws: &Workspace, rel: &str) {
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

fn command(h: &mut Harness<'static, SoriteApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 2);
}

fn focused_label(h: &Harness<'static, SoriteApp>) -> Option<String> {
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
    // The activity bars (U6, U7), the bottom group opening dock tabs.
    for title in ["Project", "Search", "Problems", "Debug", "Run", "Terminal"] {
        h.get_by_role_and_label(Role::Tab, title);
    }
    // The status bar, in the core's order; nothing constant (U17).
    h.get_by_label("Restricted");
    assert!(h.query_by_label("Sharing off").is_some() || h.query_by_label("Sharing on").is_some());
    h.get_by_label("Ln 1, Col 1");
    for gone in ["Saved", "r0", "Profile: Generic"] {
        assert!(h.query_by_label(gone).is_none(), "{gone} is not shown");
    }
    // The toolbar (U5): every item a named command with its key.
    let menu = h.query_all_by_label("Application Menu").count();
    assert_eq!(menu, 2, "the mark and the menu button");
    h.get_by_role_and_label(Role::ComboBox, "Switch Project…");
    h.get_by_label_contains("Search Everywhere (");
    h.get_by_role_and_label(Role::ComboBox, "Select Run Configuration…");
    h.get_by_label_contains("Run (");
    h.get_by_label_contains("Start or Continue Debugging (");
    h.get_by_label("Settings…");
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
    // Opening Search puts the keyboard in its field (NF-015).
    assert_eq!(focused_label(&h).as_deref(), Some("Search in files"));
    // Enter on the rail button again collapses the side bar.
    h.get_by_role_and_label(Role::Tab, "Search").focus();
    frames(&mut h, 2);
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
    for title in ["Problems", "Debug", "Run", "Terminal"] {
        // On the bar and in the dock's tab strip.
        assert_eq!(
            h.query_all_by_role_and_label(Role::Tab, title).count(),
            2,
            "{title}"
        );
    }
    for title in ["References", "Output"] {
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
    assert!(h.query_by_role_and_label(Role::Tab, "Project").is_none());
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
    assert_eq!(width, 260, "the unified default (U4)");
    // Drag the side bar's edge, just right of its menu button, 100
    // points to the right.
    let close = h.get_by_label("Project view actions").rect();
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

/// Search Everywhere, and the command palette and quick open shortcuts
/// that open it on their category, from the keyboard only.
#[test]
fn the_palette_and_quick_open_work_from_the_keyboard() {
    let ws = workspace();
    let mut h = opened(&ws);
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::ComboBox, "Search Everywhere");
    let actions = h.get_by_role_and_label(Role::Tab, "Actions");
    assert_eq!(actions.accesskit_node().is_selected(), Some(true));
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

    // Search Everywhere: All lists files and actions together, Tab moves
    // to the next category, and the last row hands over to Find in Files.
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
    frames(&mut h, 2);
    let all = h.get_by_role_and_label(Role::Tab, "All");
    assert_eq!(all.accesskit_node().is_selected(), Some(true));
    type_text(&mut h, "helper");
    frames(&mut h, 2);
    // Paths are shown the platform's way (`src\helper.rs` on Windows).
    let helper = Path::new("src").join("helper.rs").display().to_string();
    h.get_by_role_and_label(Role::ListBoxOption, &helper);
    h.get_by_role_and_label(Role::ListBoxOption, "Find in Files: helper");
    press(&mut h, Modifiers::NONE, Key::Tab);
    frames(&mut h, 2);
    let files = h.get_by_role_and_label(Role::Tab, "Files");
    assert_eq!(files.accesskit_node().is_selected(), Some(true));
    // Down stops at the last row: the hand-over.
    for _ in 0..5 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    frames(&mut h, 3);
    assert!(h.state().shell.palette.is_none());
    assert_eq!(h.state().search.fields.pattern, "helper", "handed over");
    assert!(h.state().shell.layout().panel_visible || h.state().shell.layout().sidebar_visible);

    // `#`: workspace symbols; no server runs, so the symbol index answers
    // from syntax, labelled approximate.
    wait_until(&mut h, "the symbol index", |app| {
        app.ide.indexing_status().is_some() && app.ide.indexing_idle()
    });
    command(&mut h, "go.workspaceSymbol");
    h.get_by_label("Type a symbol name");
    type_text(&mut h, "helper");
    wait_until(&mut h, "the symbol query", |app| {
        app.ide
            .workspace_symbols()
            .is_some_and(|s| s.query == "helper" && !s.index_pending && s.pending == 0)
    });
    frames(&mut h, 2);
    let search = h.state().ide.workspace_symbols().unwrap();
    assert_eq!(
        ide_workbench::model::palette::symbol_status(Some(search), "helper"),
        None,
        "the index found it"
    );
    let item = &search.items[0];
    assert_eq!(item.name, "helper");
    assert!(item.path.ends_with("helper.rs"));
    assert_eq!(
        ide_workbench::model::palette::symbol_class(item),
        Some("approximate (from syntax)")
    );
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
    let tabs = |h: &Harness<'static, SoriteApp>| -> Vec<String> {
        h.state().shell.groups.groups[0]
            .tabs
            .iter()
            .filter_map(|d| {
                d.document()
                    .and_then(|d| h.state().ide.document(d))
                    .map(|d| d.file_name())
            })
            .collect()
    };
    assert_eq!(tabs(&h), ["notes.md", "main.rs"], "pinned first");

    // Drag main.rs onto notes.md: pinned tabs stay first.
    open(&mut h, &ws, "src/helper.rs");
    assert_eq!(tabs(&h), ["notes.md", "main.rs", "helper.rs"]);
    let centre = |h: &Harness<'static, SoriteApp>, label: &str| {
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

/// Power Save Mode (P4-004): the command turns it on, the status bar says
/// so while it is on, and clicking the item turns it off.
#[test]
fn power_save_mode_shows_in_the_status_bar_and_its_item_ends_it() {
    let ws = workspace();
    let mut h = opened(&ws);
    assert!(
        h.query_by_label("Power Save").is_none(),
        "nothing while off"
    );
    command(&mut h, ids::TOGGLE_POWER_SAVE);
    frames(&mut h, 2);
    assert!(h.state().ide.power_save());
    h.get_by_label("Power Save").click();
    frames(&mut h, 2);
    assert!(!h.state().ide.power_save());
    assert!(h.query_by_label("Power Save").is_none());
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
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop shell::the_shell_scene`.
#[test]
fn the_shell_scene_in_both_themes() {
    // (name, window, set-up): the default layout with the dock open
    // (NF-011's scene), everything collapsed, and a small window with
    // every tool window open (UI-004).
    type Setup = fn(&mut Harness<'static, SoriteApp>);
    let cases: [(&str, egui::Vec2, Setup); 3] = [
        ("", egui::vec2(1280.0, 800.0), |h| {
            command(h, "view.togglePanel")
        }),
        ("-collapsed", egui::vec2(1280.0, 800.0), |h| {
            command(h, "view.toggleLeftSideBar")
        }),
        ("-small", egui::vec2(640.0, 480.0), |h| {
            h.state_mut().shell.change_layout(|l| {
                l.right_visible = true;
                l.panel_visible = true;
            })
        }),
    ];
    for theme in ["dark", "light"] {
        for (case, size, setup) in cases {
            let ws = workspace().settings(&format!("theme = \"builtin.{theme}\"\n"));
            let mut h = ws.open_sized(size);
            wait_until(&mut h, "the folder to open", |app| {
                app.ide.workspace().is_some()
            });
            frames(&mut h, 3);
            open(&mut h, &ws, "src/main.rs");
            setup(&mut h);
            frames(&mut h, 3);
            let scene = scene_summary(&h, &ws);
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("snapshots")
                .join(format!("shell-{theme}{case}.scene"));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
                panic!(
                    "the {theme}{case} shell differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

/// The Extensions tool window (EM-005) in both themes as a scene summary:
/// the list filtered to the rainbow extensions, and Rainbow Brackets'
/// settings shown in its frame. After an intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop shell::the_extensions_scene`.
#[test]
fn the_extensions_scene_in_both_themes() {
    for theme in ["dark", "light"] {
        for page in ["list", "settings"] {
            let ws = workspace().settings(&format!("theme = \"builtin.{theme}\"\n"));
            let mut h = opened(&ws);
            command(&mut h, "extensions.manage");
            h.state_mut().extensions.set_query("rainbow");
            frames(&mut h, 3);
            if page == "settings" {
                let app = h.state_mut();
                app.extensions
                    .open_settings(&app.ide, "sorite.rainbow-brackets");
                frames(&mut h, 4);
            }
            // How labels wrap and truncate is left out (their text is in
            // the label itself): only the tree, roles, names and fills.
            let scene: String = scene_summary(&h, &ws)
                .lines()
                .filter(|l| !l.trim_start().starts_with("TextRun "))
                .map(|l| format!("{l}\n"))
                .collect();
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("snapshots")
                .join(format!("extensions-{theme}-{page}.scene"));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
                panic!(
                    "the {theme} extensions {page} differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

/// NF-008's slow and disconnecting target for version control: a
/// synthetic provider whose status takes as long as the test says, or
/// fails as a lost connection would.
#[derive(Debug, Default)]
struct SlowLink {
    delay: Duration,
    lost: bool,
    files: Vec<&'static str>,
}

#[derive(Debug)]
struct SlowProvider(std::sync::Arc<std::sync::Mutex<SlowLink>>);

impl ide_vcs::VcsProvider for SlowProvider {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn offer(&self) -> ide_vcs::Offer {
        ide_vcs::Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: ide_vcs::model::capabilities(&[ide_vcs::Capability::Status]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".synthetic"]
    }
    fn probe(&self, dir: &Path) -> Vec<ide_vcs::Repository> {
        let storage = dir.join(".synthetic");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![ide_vcs::Repository {
            provider: "synthetic".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: Some("change 7".into()),
        }]
    }
    fn status(
        &self,
        repo: &ide_vcs::Repository,
        _: &ide_vcs::StatusContext,
    ) -> Result<ide_vcs::StatusReport, ide_vcs::VcsError> {
        let (delay, lost, files) = {
            let link = self.0.lock().unwrap();
            (link.delay, link.lost, link.files.clone())
        };
        std::thread::sleep(delay);
        if lost {
            return Err(ide_vcs::VcsError::Failed(
                "the connection to box was lost".into(),
            ));
        }
        Ok(ide_vcs::StatusReport {
            files: files
                .iter()
                .map(|f| ide_vcs::FileStatus {
                    path: repo.root.join(f),
                    is_dir: false,
                    change: ide_vcs::Change::Modified,
                    states: Vec::new(),
                })
                .collect(),
            revision: repo.revision.clone(),
            ..ide_vcs::StatusReport::default()
        })
    }
}

/// Opens a change row's menu and returns once `item` is on it. A status
/// read the file watcher starts (the Windows runner's Git touches the
/// index on each read) redraws the list and can drop the menu, so the
/// menu is opened again after the read settles, a few times at most. The
/// menu's items are asserted by the caller as before.
fn open_change_menu(h: &mut Harness<'static, SoriteApp>, row: &str, item: &str) {
    for _ in 0..5 {
        wait_until(h, "the status read to settle", |app| {
            app.ide.vcs_repositories().iter().all(|r| !r.refreshing)
        });
        frames(h, 3);
        h.get(by().label_contains(row).role(Role::TreeItem))
            .click_secondary();
        frames(h, 4);
        if h.query_by_label(item).is_some() {
            return;
        }
    }
    for line in super::kit::outline(h.root().accesskit_node()) {
        eprintln!("{line}");
    }
    panic!("the menu of {row} never showed {item}");
}

/// Frames for `wanted`, each well under the provider's delay: the view
/// never waits on it. Returns once `done` holds.
fn frames_until(
    h: &mut Harness<'static, SoriteApp>,
    what: &str,
    done: impl Fn(&Harness<'static, SoriteApp>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !done(h) {
        if Instant::now() >= deadline {
            for line in super::kit::outline(h.root().accesskit_node()) {
                eprintln!("{line}");
            }
            eprintln!("{:?}", h.state().ide.vcs_repositories());
            panic!("timed out waiting for {what}");
        }
        let t = Instant::now();
        h.step();
        // Under the provider's 1.5 s delay with room for a loaded runner
        // (a macOS frame took 630 ms there): a frame that waited on the
        // provider would take the whole delay.
        assert!(
            t.elapsed() < Duration::from_millis(1000),
            "a frame waited {:?} for {what}",
            t.elapsed()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// NF-019 against NF-008's synthetic target: a slow status shows as
/// pending, a re-read keeps the list with a stale note, a lost
/// connection says so and offers to try again, and typing in the editor
/// goes on throughout.
#[test]
fn version_control_on_a_slow_or_lost_connection_never_blocks_input() {
    let link = std::sync::Arc::new(std::sync::Mutex::new(SlowLink {
        delay: Duration::from_millis(1500),
        lost: false,
        files: vec!["notes.md"],
    }));
    let ws = workspace().file(".synthetic/marker", "");
    let mut h = ws.open_with_vcs(vec![std::sync::Arc::new(SlowProvider(link.clone()))]);
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    open(&mut h, &ws, "notes.md");
    h.state_mut().show_view("vcs");
    // Pending: the first read is slow; frames keep coming and typing
    // goes on.
    frames_until(&mut h, "the pending status", |h| {
        h.query_by_label("Reading the status…").is_some()
    });
    h.get_by_label("Editor: notes.md").click();
    frames(&mut h, 2);
    type_text(&mut h, "a");
    frames_until(&mut h, "the first status", |h| {
        h.query(by().label("notes.md, Modified").role(Role::TreeItem))
            .is_some()
    });
    // Stale: a slow re-read keeps the list and says it may be out of date.
    {
        let mut l = link.lock().unwrap();
        l.files = vec!["notes.md", "src/main.rs"];
    }
    h.state_mut().ide.vcs_refresh();
    frames_until(&mut h, "the stale note", |h| {
        h.query_by_label("Refreshing the status… the list may be out of date.")
            .is_some()
    });
    assert!(
        h.query(by().label("notes.md, Modified").role(Role::TreeItem))
            .is_some(),
        "the list stays while it is read again"
    );
    h.get_by_label("Editor: notes.md").click();
    frames(&mut h, 2);
    type_text(&mut h, "b");
    frames_until(&mut h, "the newer status", |h| {
        h.query(by().label("src/main.rs, Modified").role(Role::TreeItem))
            .is_some()
            && h.query_by_label("Refreshing the status… the list may be out of date.")
                .is_none()
    });
    // Disconnected: the read fails; the view says so and offers Try Again.
    link.lock().unwrap().lost = true;
    h.state_mut().ide.vcs_refresh();
    frames_until(&mut h, "the lost connection", |h| {
        h.query_by_label("The status could not be read: the connection to box was lost")
            .is_some()
    });
    h.get_by_label("Editor: notes.md").click();
    frames(&mut h, 2);
    type_text(&mut h, "c");
    frames(&mut h, 2);
    let text = h
        .state()
        .ide
        .documents()
        .find(|d| d.path.ends_with("notes.md"))
        .map(|d| d.text.text())
        .unwrap();
    assert!(
        ["a", "b", "c"].iter().all(|c| text.contains(c)),
        "typing went on: {text:?}"
    );
    // Reconnected: Try Again reads it.
    {
        let mut l = link.lock().unwrap();
        l.lost = false;
        l.delay = Duration::ZERO;
    }
    h.get_by_label("Try Again").click();
    frames_until(&mut h, "the status again", |h| {
        h.query(by().label("src/main.rs, Modified").role(Role::TreeItem))
            .is_some()
    });
}

/// Git in `root` with fixed names and dates, so revision ids repeat.
fn git_fixed(root: &Path, args: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The version control views (NF-019) in both themes as scene summaries:
/// a comparison tab, the history tab and the merge pane. After an
/// intended change:
/// `UPDATE_SNAPSHOTS=1 xvfb-run -a cargo test -p sorite-desktop shell::the_version_control_scenes`.
#[test]
fn the_version_control_scenes_in_both_themes() {
    for theme in ["dark", "light"] {
        for page in ["diff", "history", "merge"] {
            // A text file: no language server's state in the scene.
            let ws = Workspace::new()
                .file("notes.txt", "x\n")
                .settings(&format!("theme = \"builtin.{theme}\"\n"));
            let root = ws.root.clone();
            let git = |args: &[&str]| git_fixed(&root, args);
            if git(&["init", "-q", "-b", "main"]).is_none() {
                eprintln!("git is not available: skipped");
                return;
            }
            let write = |text: &str| std::fs::write(ws.root.join("notes.txt"), text).unwrap();
            let base = "one\n10\nthree\nfour\nfive\nsix\nname\nend\n";
            write(base);
            git(&["add", "notes.txt"]).unwrap();
            git(&["commit", "-q", "-m", "Start the shop"]).unwrap();
            match page {
                "diff" => write(&base.replace("10", "12").replace("name", "corner")),
                "history" => {
                    write(&base.replace("10", "12"));
                    git(&["commit", "-q", "-am", "Count to twelve"]).unwrap();
                }
                _ => {
                    git(&["checkout", "-q", "-b", "topic"]).unwrap();
                    write(&base.replace("10", "12").replace("name", "corner"));
                    git(&["commit", "-q", "-am", "topic"]).unwrap();
                    git(&["checkout", "-q", "main"]).unwrap();
                    write(&base.replace("10", "9").replace("name", "the shop"));
                    git(&["commit", "-q", "-am", "main"]).unwrap();
                    git(&["merge", "topic"]);
                }
            }
            let mut h = opened(&ws);
            h.state_mut().ide.set_workspace_trust(true).unwrap();
            h.state_mut().show_view("vcs");
            wait_until(&mut h, "the repository", |app| {
                app.ide.vcs_repositories().iter().any(|r| r.initialised)
            });
            frames(&mut h, 3);
            match page {
                "diff" => {
                    wait_until(&mut h, "the change", |app| {
                        app.ide.vcs_repositories().iter().any(|r| r.changes == 1)
                    });
                    open_change_menu(&mut h, "notes.txt, Modified", "Show Changes");
                    h.get_by_label("Show Changes").click();
                    wait_until(&mut h, "the comparison", |app| {
                        app.shell
                            .active_tab()
                            .and_then(|t| t.comparison())
                            .is_some_and(|id| {
                                matches!(
                                    app.ide.vcs_comparison(id),
                                    Some(ide_core::vcs::diff::ComparisonState::Ready(_))
                                )
                            })
                    });
                }
                "history" => {
                    h.get_by_label("History").click();
                    wait_until(&mut h, "the history", |app| {
                        app.shell.active_tab().is_some_and(|t| match t {
                            TabKey::History(id) => app
                                .ide
                                .vcs_history(id)
                                .is_some_and(|v| !v.loading && v.revisions.len() == 2),
                            _ => false,
                        })
                    });
                }
                _ => {
                    wait_until(&mut h, "the conflict", |app| {
                        app.ide.vcs_repositories().iter().any(|r| r.changes == 1)
                    });
                    open_change_menu(&mut h, "notes.txt", "Open in Merge Editor");
                    h.get_by_label("Open in Merge Editor").click();
                    wait_until(&mut h, "the merge to load", |app| {
                        app.merge_ready_blocks() == Some(2)
                    });
                }
            }
            // The selected revision's details arrive after the list.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while h.query_by_label("Reading the revision…").is_some() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the revision's details"
                );
                h.step();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // A status read the file watcher started (slower on Windows)
            // must finish, or the scene catches its "Refreshing" note.
            wait_until(&mut h, "the status to settle", |app| {
                app.ide.vcs_repositories().iter().all(|r| !r.refreshing)
            });
            frames(&mut h, 6);
            // How labels wrap and truncate is left out (their text is in
            // the label itself): only the tree, roles, names and fills.
            let scene: String = scene_summary(&h, &ws)
                .lines()
                .filter(|l| !l.trim_start().starts_with("TextRun "))
                .map(|l| format!("{l}\n"))
                .collect();
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("snapshots")
                .join(format!("vcs-{theme}-{page}.scene"));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
                panic!(
                    "the {theme} version control {page} differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

pub(super) fn scene_summary(h: &Harness<'static, SoriteApp>, ws: &Workspace) -> String {
    let root_name = ws.root.file_name().unwrap().to_string_lossy().into_owned();
    // The AI view names the settings file, in a temporary folder.
    let temp = ws
        .config
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().trim_start_matches('.').to_owned())
        .unwrap_or_default();
    let settings = ws.config.join("settings.toml").display().to_string();
    let settings_escaped = format!("{settings:?}").trim_matches('"').to_owned();
    let mut scene = String::from("# tree\n");
    // Text runs of a label naming the temporary folder wrap by its random
    // name: left out.
    let mut skip_below: Option<usize> = None;
    let indent = |l: &str| l.len() - l.trim_start().len();
    for line in super::kit::outline(h.root().accesskit_node()) {
        if let Some(n) = skip_below {
            if indent(&line) > n {
                continue;
            }
            skip_below = None;
        }
        if line.contains(&temp) {
            skip_below = Some(indent(&line));
        }
        // Shortcut labels differ per platform (Ctrl+ or Cmd symbols).
        let line = match line.rfind(" (") {
            Some(i) if line.ends_with(")\"") => format!("{}\"", &line[..i]),
            _ => line,
        };
        // The AI view names the settings file: its path differs per system
        // (and is escaped in the outline).
        let line = line
            .replace(&settings_escaped, "<settings>")
            .replace(&settings, "<settings>")
            .replace(&root_name, "<root>")
            .replace(&temp, "<temp>")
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
    // A tab is as wide as its name in the system's interface font (Segoe
    // UI, SF, Ubuntu): a fill that is exactly a tab says so instead of
    // giving its width.
    fn tabs(node: egui_kittest::kittest::AccessKitNode<'_>, out: &mut Vec<egui::Rect>) {
        if node.role() == egui::accesskit::Role::Tab
            && let Some(b) = node.bounding_box()
        {
            out.push(egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            ));
        }
        for child in node.children() {
            tabs(child, out);
        }
    }
    let mut tab_rects = Vec::new();
    tabs(h.root().accesskit_node(), &mut tab_rects);
    let ppp = h.ctx.pixels_per_point();
    let is_tab = |r: egui::Rect| {
        tab_rects.iter().any(|t| {
            let t = egui::Rect::from_min_max(
                (t.min.to_vec2() / ppp).to_pos2(),
                (t.max.to_vec2() / ppp).to_pos2(),
            );
            (t.min - r.min).length() < 1.0 && (t.max - r.max).length() < 1.0
        })
    };
    for (r, c) in fills {
        let r = r.intersect(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            h.ctx.content_rect().size(),
        ));
        // Before the size filter: a tab with a short name on another
        // system's font can be smaller than the limit.
        if is_tab(r) {
            scene.push_str(&format!(
                "{} {} tab {} #{:02x}{:02x}{:02x}{:02x}\n",
                snap(r.min.x),
                snap(r.min.y),
                snap(r.height()),
                c.r(),
                c.g(),
                c.b(),
                c.a()
            ));
            continue;
        }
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
    scene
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
    let handle = h.get_by_label("Resize Project");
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
    assert!(
        h.get_by_label("Resize Project").is_focused(),
        "focus stays on the handle"
    );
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
    // The tab (the Project tool window follows the file and lists it too).
    h.get_by_role_and_label(Role::Tab, "main.rs").focus();
    frames(&mut h, 2);
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    frames(&mut h, 2);
    assert!(
        h.query_by_label("Split Right").is_some(),
        "the tab's menu is open"
    );
}

/// P4H-007: more tabs than fit. A tab that is chosen scrolls into view;
/// the others stay there for the keyboard and screen readers, undrawn.
#[test]
fn a_tab_out_of_sight_is_there_and_scrolls_into_view_when_chosen() {
    let mut ws = workspace();
    let name = |i: usize| format!("a_file_with_a_name_{i:02}.txt");
    for i in 0..24 {
        ws = ws.file(&format!("many/{}", name(i)), "x\n");
    }
    let mut h = opened(&ws);
    let strip = |h: &Harness<'static, SoriteApp>, i: usize| {
        let menu = h.get_by_label("Open editors").rect();
        let tab = h.get_by_role_and_label(Role::Tab, &name(i)).rect();
        (tab, menu)
    };
    for i in 0..24 {
        open(&mut h, &ws, &format!("many/{}", name(i)));
    }
    frames(&mut h, 30);
    let (first, _) = strip(&h, 0);
    let (last, menu) = strip(&h, 23);
    assert!(last.right() <= menu.left() + 1.0, "{last:?} {menu:?}");
    assert!(first.right() < 0.0 || first.right() < last.left() - 1_000.0);
    // Chosen elsewhere (here: opened again), not in the strip.
    open(&mut h, &ws, &format!("many/{}", name(0)));
    frames(&mut h, 30);
    let (again, _) = strip(&h, 0);
    assert!(again.left() >= 0.0 && again.width() > 1.0, "{again:?}");
    assert!(
        strip(&h, 23).0.left() > menu.right(),
        "the last one is out of sight now"
    );
    // Scrolling by hand is left alone while the same tab stays chosen.
    frames(&mut h, 3);
    assert_eq!(strip(&h, 0).0, again);
}

/// UI-004: the left bar's foot opens the bottom dock's tools; choosing
/// the shown tool collapses its tool window; the bar's menus take tools
/// off and put them back, and the choice is kept for the workspace.
#[test]
fn the_activity_bars_open_collapse_and_configure_their_tools() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.get_by_role_and_label(Role::Tab, "Run").click();
    frames(&mut h, 3);
    let layout = h.state().shell.layout().clone();
    assert!(layout.panel_visible && layout.panel_activity == "tasks");
    assert!(layout.sidebar_visible, "the left tool window stays");
    // Both the bar entry and the dock tab are selected.
    assert!(
        h.query_all_by_role_and_label(Role::Tab, "Run")
            .all(|n| n.accesskit_node().is_selected() == Some(true))
    );
    h.query_all_by_role_and_label(Role::Tab, "Run")
        .next()
        .unwrap()
        .click();
    frames(&mut h, 3);
    assert!(!h.state().shell.layout().panel_visible, "collapsed");
    assert!(h.state().shell.layout().sidebar_visible);

    // Take Search off the bar from its menu.
    h.get_by_role_and_label(Role::Tab, "Search")
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Remove from Activity Bar").click();
    frames(&mut h, 3);
    assert!(h.query_by_role_and_label(Role::Tab, "Search").is_none());
    assert_eq!(h.state().shell.layout().bar.get("search"), Some(&false));
    // The command still shows it, on the bar while shown.
    command(&mut h, "view.toggleSearch");
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Tab, "Search");
    // Kept for the workspace.
    frames(&mut h, 2);
    let stored = Layouts::load(
        &ide_core::config::ConfigPaths::at(&ws.config).workbench_state(),
        Some(&ws.root),
    );
    assert_eq!(stored.layout.bar.get("search"), Some(&false));
    // Reset puts it back.
    command(&mut h, "view.resetLayout");
    assert!(h.state().shell.layout().bar.is_empty());
}

/// UI-004: every tool window has a command (so the UI-005 key map can
/// bind it), and showing, hiding, collapsing, moving or resizing tool
/// windows never builds the editor's view again: its serial, caret,
/// selection, scroll and undo are kept, and nothing is closed.
#[test]
fn shell_operations_keep_the_editor_view_and_running_work() {
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    frames(&mut h, 2);
    let doc = h.state().active().unwrap();
    type_text(&mut h, "// kept\n");
    frames(&mut h, 2);
    let before = |h: &Harness<'static, SoriteApp>| {
        let app = h.state();
        let d = app.ide.document(doc).unwrap();
        (
            app.views[&doc].serial,
            d.text.text(),
            d.selection,
            d.text.can_undo(),
            app.ide.documents().count(),
            app.editor.paints > 0,
        )
    };
    let start = before(&h);
    for id in [
        "view.toggleProject",
        "view.toggleSearch",
        "view.toggleTerminal",
        "view.toggleHistory",
        "view.toggleReferences",
        "view.toggleOutput",
        ids::TOGGLE_PROBLEMS,
        ids::TOGGLE_TASKS,
        ids::TOGGLE_DEBUG,
        ids::AI_CHAT,
        "view.toggleLeftSideBar",
        "view.toggleRightSideBar",
        "view.togglePanel",
        "view.distractionFree",
        "view.distractionFree",
        "view.resetLayout",
    ] {
        command(&mut h, id);
        assert_eq!(before(&h), start, "after {id}");
    }
    h.state_mut().shell.move_view("terminal", Dock::Right);
    frames(&mut h, 2);
    h.state_mut().shell.change_layout(|l| l.right_width = 400);
    frames(&mut h, 2);
    assert_eq!(before(&h), start, "after moving and resizing");
    let views = &h.state().shell.views;
    assert!(views.is_built("terminal") && views.counters("terminal").builds == 1);
}

/// NF-029: a tool window is built only once shown, and a hidden one
/// builds and refreshes nothing while the core changes underneath it:
/// those changes are only counted, and become one refresh when shown.
#[test]
fn hidden_tool_windows_build_and_refresh_nothing() {
    let ws = workspace();
    let mut h = opened(&ws);
    open(&mut h, &ws, "src/main.rs");
    frames(&mut h, 3);
    let ids: Vec<&'static str> = {
        let mut ids: Vec<_> = h.state().available_views().into_iter().collect();
        ids.sort_unstable();
        ids
    };
    assert!(ids.len() > 10, "{ids:?}");
    for id in &ids {
        let views = &h.state().shell.views;
        if !views.is_built(id) {
            assert_eq!(views.counters(id).builds, 0, "{id} was never shown");
        }
    }
    // Show each once (each is built once), then hide them all.
    for id in &ids {
        h.state_mut().show_view(id);
        frames(&mut h, 2);
        assert!(h.state().shell.views.is_built(id), "{id} shown");
        assert_eq!(h.state().shell.views.counters(id).builds, 1, "{id}");
    }
    for id in &ids {
        h.state_mut().hide_view(id);
    }
    frames(&mut h, 2);
    let hidden: Vec<_> = ids
        .iter()
        .copied()
        .filter(|id| !h.state().shell_view_shown(id))
        .collect();
    assert!(hidden.len() > 10, "{hidden:?}");
    let before: Vec<_> = hidden
        .iter()
        .map(|id| h.state().shell.views.counters(id))
        .collect();

    // The core changes: an edit, a save, a file on disk and a resync.
    open(&mut h, &ws, "src/main.rs");
    let doc = h.state().active().unwrap();
    h.state_mut().views.entry(doc).or_default().request_focus = true;
    frames(&mut h, 2);
    type_text(&mut h, "// changed\n");
    assert!(
        h.state()
            .ide
            .document(doc)
            .unwrap()
            .text
            .text()
            .contains("// changed")
    );
    press(&mut h, Modifiers::COMMAND, Key::S);
    std::fs::write(ws.path("src/added.rs"), "pub fn added() {}\n").unwrap();
    wait_until(&mut h, "the save", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| !d.is_dirty())
    });
    h.state_mut().shell.views.invalidate_all();
    frames(&mut h, 20);

    for (id, was) in hidden.iter().zip(&before) {
        let now = h.state().shell.views.counters(id);
        assert_eq!(
            (now.builds, now.refreshes),
            (was.builds, was.refreshes),
            "hidden {id} built or refreshed"
        );
        assert!(now.deferred >= was.deferred, "{id}");
    }
    assert!(
        hidden
            .iter()
            .zip(&before)
            .any(|(id, was)| h.state().shell.views.counters(id).deferred > was.deferred),
        "the changes reached hidden views as counts"
    );
    // Shown again: no second build, at most one refresh.
    let id = hidden[0];
    let was = h.state().shell.views.counters(id);
    h.state_mut().show_view(id);
    frames(&mut h, 3);
    let now = h.state().shell.views.counters(id);
    assert_eq!(now.builds, was.builds, "{id} not built again");
    assert!(now.refreshes <= was.refreshes + 1, "{id}: {now:?}");
}

/// UI-004: in a small window the tool windows give way before the
/// editor, which keeps its room; the bars stay.
#[test]
fn a_small_window_keeps_the_editor_and_the_bars() {
    let ws = workspace();
    let mut h = ws.open_sized(egui::vec2(640.0, 480.0));
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    open(&mut h, &ws, "src/main.rs");
    h.state_mut().shell.change_layout(|l| {
        l.right_visible = true;
        l.panel_visible = true;
    });
    frames(&mut h, 4);
    let sizes = ide_workbench::model::tokens::sorite_dark().sizes;
    let editor = h.get_by_role_and_label(Role::Tab, "main.rs").rect();
    let project = h.query_by_label("Resize Project").map(|n| n.rect());
    let assistant = h.query_by_label("Resize AI Assistant").map(|n| n.rect());
    if let (Some(l), Some(r)) = (project, assistant) {
        assert!(
            r.left() - l.right() >= sizes.editor_min_width - 2.0 * sizes.side_min,
            "the editor keeps its room: {l:?} {r:?}"
        );
    }
    assert!(editor.width() > 0.0);
    h.get_by_role_and_label(Role::Tab, "Project");
    assert!(h.query_all_by_role_and_label(Role::Tab, "Terminal").count() >= 1);
    // The stored sizes are kept for a larger window.
    let l = h.state().shell.layout();
    assert_eq!((l.sidebar_width, l.right_width), (260, 305));
}

/// A task that runs until it is stopped (a custom command).
fn waiting_task() -> ide_core::tasks::TaskConfig {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    let mut task = TaskConfig::custom("Wait", TaskAction::Run, "sleep");
    task.command = if cfg!(windows) {
        TaskCommand::Custom {
            program: "ping".into(),
            args: vec!["-n".into(), "60".into(), "127.0.0.1".into()],
        }
    } else {
        TaskCommand::Custom {
            program: "sleep".into(),
            args: vec!["60".into()],
        }
    };
    task
}

fn active_runs(app: &SoriteApp) -> Vec<ide_core::tasks::RunId> {
    app.ide
        .task_runs()
        .iter()
        .filter(|r| r.state.is_active())
        .map(|r| r.id)
        .collect()
}

/// The run target selector lists a workspace's tasks without the Run tool
/// window being opened first. Regression: discovery started only from the
/// Run tool window or the Run Task command, so a freshly opened folder
/// showed "No run targets" and Run did nothing.
#[test]
fn the_run_target_selector_lists_tasks_of_a_fresh_workspace() {
    let ws = Workspace::new()
        .file(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .file("src/main.rs", "fn main() {}\n");
    let mut h = opened(&ws);
    assert!(!h.state().shell_view_shown("tasks"));
    wait_until(&mut h, "tasks to be discovered", |app| {
        !app.ide.task_configs().is_empty()
    });
    frames(&mut h, 2);
    let target = h.get_by_role_and_label(Role::ComboBox, "Select Run Configuration…");
    assert_ne!(
        target.accesskit_node().value().as_deref(),
        Some("No run targets")
    );
}

/// UI-005: Run starts the selected target from its key, Restart starts it
/// again, Stop ends it; Stop and Restart are shown only while it runs.
#[test]
fn the_toolbar_runs_restarts_and_stops_the_selected_target() {
    let ws = workspace();
    let mut h = opened(&ws);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    let task = h.state_mut().ide.add_custom_task(waiting_task()).unwrap();
    frames(&mut h, 3);
    let target = h.get_by_role_and_label(Role::ComboBox, "Select Run Configuration…");
    assert_eq!(target.accesskit_node().value().as_deref(), Some("Wait"));
    assert!(
        h.query_by_label_contains("Stop (").is_none(),
        "nothing runs"
    );

    press(&mut h, Modifiers::COMMAND, Key::F5);
    wait_until(&mut h, "the task to run", |app| {
        !active_runs(app).is_empty()
    });
    frames(&mut h, 2);
    let first = h.state().run.last.expect("Run started it");
    assert_eq!(
        h.state()
            .ide
            .task_runs()
            .iter()
            .find(|r| r.id == first)
            .map(|r| r.task.clone()),
        Some(task)
    );
    h.get_by_label_contains("Stop (");
    h.get_by_label_contains("Rerun");

    command(&mut h, "run.rerun");
    wait_until(&mut h, "the restart", |app| {
        app.run.last.is_some_and(|r| r != first) && !active_runs(app).contains(&first)
    });

    press(&mut h, Modifiers::COMMAND, Key::F2);
    wait_until(&mut h, "the run to stop", |app| active_runs(app).is_empty());
    frames(&mut h, 2);
    assert!(h.query_by_label_contains("Stop (").is_none());
}

/// UI-005: every toolbar popup opens from its command (a key or Search
/// Everywhere) and closes with Escape.
#[test]
fn the_toolbar_popups_open_from_their_commands() {
    let ws = workspace();
    let mut h = opened(&ws);
    for (command_id, inside) in [
        ("app.menu", "Keyboard Shortcuts"),
        ("workspace.selectProject", "Add Folder to Workspace…"),
        (
            "run.selectTarget",
            "No run targets: the language modules found none",
        ),
        ("app.settings", "Search settings"),
    ] {
        command(&mut h, command_id);
        frames(&mut h, 2);
        assert!(
            h.query_by_label_contains(inside).is_some(),
            "{command_id} shows {inside:?}"
        );
        press(&mut h, Modifiers::NONE, Key::Escape);
        frames(&mut h, 2);
        assert!(
            h.query_by_label_contains(inside).is_none(),
            "{command_id} closes on Escape"
        );
    }
}

/// UI-005: in a narrow window the toolbar folds its lowest items into a
/// menu and keeps the menu and the run controls.
/// A long folder name in a squeezed Project tool window is cut: the
/// header's buttons stay inside the tool window, and the window keeps the
/// width its splitter gives it (the fill painted wider than the panel made
/// the small-window scene depend on the temporary folder's random name).
#[test]
fn a_long_folder_name_does_not_widen_the_project_window() {
    let name = "a-folder-with-a-name-much-longer-than-the-project-window";
    let ws = workspace().file(&format!("{name}/src/main.rs"), "fn main() {}\n");
    let mut h = ws.open_folder_sized(name, egui::vec2(640.0, 480.0));
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut()
        .shell
        .change_layout(|l| l.right_visible = true);
    frames(&mut h, 3);
    // The focused view (the project row names the folder), then All
    // Files (the folder's name above the tree).
    use ide_workbench::model::explorer::View;
    for view in [View::Project, View::Files] {
        h.state_mut().explorer.set_view(view);
        frames(&mut h, 3);
        let splitter = h.get_by_label("Resize Project").rect();
        // The toolbar buttons that fit, and the menu that has them all.
        let names = ["Project view actions", "Project View", "Follow Active File"];
        for button in names.iter().filter(|n| h.query_by_label(n).is_some()) {
            let rect = h.get_by_label(button).rect();
            assert!(
                rect.max.x <= splitter.center().x,
                "{view:?}: {button} at {rect:?} is past the splitter at {splitter:?}"
            );
        }
    }
}

#[test]
fn a_narrow_toolbar_keeps_the_menu_and_run_controls() {
    let ws = workspace();
    let mut h = ws.open_sized(egui::vec2(420.0, 400.0));
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    frames(&mut h, 3);
    h.get_by_label("More toolbar items");
    assert!(h.query_all_by_label("Application Menu").count() >= 1);
    h.get_by_label_contains("Run (");
    h.get_by_label_contains("Start or Continue Debugging (");
    assert!(
        h.query_by_label("Switch Project…").is_none(),
        "the project selector gave way"
    );
    // What is folded is still there, in the overflow menu.
    h.get_by_label("More toolbar items").click();
    frames(&mut h, 2);
    h.get_by_label_contains("Switch Project…");
}

/// UI-005: the branch selector shows the repository's current branch,
/// follows a change made outside Sorite like the status bar does (one
/// model), and lists the provider's operations.
#[test]
fn the_branch_selector_follows_the_repository() {
    let ws = workspace();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    if !git(&["init", "-q", "-b", "main"]) {
        eprintln!("git is not available: skipped");
        return;
    }
    assert!(git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "start"
    ]));
    let mut h = opened(&ws);
    wait_until(&mut h, "the repository", |app| {
        app.ide
            .vcs_repositories()
            .iter()
            .any(|r| r.revision.as_deref() == Some("main"))
    });
    frames(&mut h, 2);
    let branch = h.get_by_role_and_label(Role::ComboBox, "Branches…");
    assert_eq!(branch.accesskit_node().value().as_deref(), Some("main"));

    // Git's own words: this command failed once on Windows, without them.
    let made = std::process::Command::new("git")
        .args(["checkout", "-q", "-b", "feature"])
        .current_dir(&ws.root)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{}: {said}", made.status);
    // The watcher sees the change; a refresh (as on window focus) makes it
    // prompt.
    h.state_mut().ide.vcs_refresh();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frames(&mut h, 2);
        let shown = h
            .get_by_role_and_label(Role::ComboBox, "Branches…")
            .accesskit_node()
            .value()
            .map(|v| v.to_string());
        if shown.as_deref() == Some("feature") {
            break;
        }
        assert!(Instant::now() < deadline, "the selector shows {shown:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The status bar's Git item is off by default (the toolbar shows the
    // branch); shown from the bar's menu, it reads the same repository view.
    assert!(h.query_by_label_contains("Git feature").is_none());
    h.state_mut().shell.change_layout(|l| {
        ide_workbench::model::status::set_visible("sorite.status.vcs", true, &mut l.options)
    });
    frames(&mut h, 2);
    h.get_by_label_contains("Git feature");

    command(&mut h, "vcs.branches");
    frames(&mut h, 2);
    h.get_by_label("Create Branch…").click();
    frames(&mut h, 3);
    assert!(
        matches!(
            h.state().dialog,
            Some(super::super::Dialog::VcsOperation(_))
        ),
        "the operation's form is open"
    );
    h.get_by_label_contains("Name (required)");
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 2);
    assert!(h.query_by_label_contains("Name (required)").is_none());
}

/// NF-019: the Version Control tool window lists the repository's changes
/// grouped by the provider's states, runs the provider's change actions
/// on a file, and commits with the typed message through the operation
/// form (plan, review, run); the message is cleared once it succeeded.
#[test]
fn the_version_control_tool_window_stages_and_commits() {
    let ws = Workspace::new().file("a.txt", "one\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    std::fs::write(ws.root.join("a.txt"), "one\n").unwrap();
    git(&["add", "a.txt"]).unwrap();
    git(&["commit", "-q", "-m", "start"]).unwrap();
    std::fs::write(ws.root.join("a.txt"), "two\n").unwrap();
    std::fs::write(ws.root.join("b.txt"), "new\n").unwrap();
    let mut h = opened(&ws);
    // Committing may run repository code (hooks): it needs trust.
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().show_view("vcs");
    // Wait for the status to settle: while a read is running, the
    // "Refreshing the status" note sits above the list, so its arrival or
    // departure moves the rows between finding a row and clicking it
    // (a secondary click then lands beside the row and opens no menu).
    wait_until(&mut h, "the changes, read and settled", |app| {
        app.ide
            .vcs_repositories()
            .iter()
            .any(|r| r.changes == 2 && !r.refreshing)
    });
    frames(&mut h, 3);
    h.get_by_label_contains("Changed in working tree (1)");
    h.get_by_label_contains("Untracked (1)");
    h.get(by().label("b.txt, Untracked").role(Role::TreeItem));
    // A change action from the file's menu.
    h.get(by().label("a.txt, Modified").role(Role::TreeItem))
        .click_secondary();
    frames_until(&mut h, "the file's menu", |h| {
        h.query_by_label("Stage").is_some()
    });
    h.get_by_label("Stage").click();
    wait_until(&mut h, "the staged file", |app| {
        app.ide
            .vcs_changes("git", &app.ide.vcs_repositories()[0].root)
            .iter()
            .any(|(p, s)| p.ends_with("a.txt") && s.states.iter().any(|l| l.label == "Staged"))
    });
    assert_eq!(
        git(&["status", "--porcelain"]).unwrap(),
        "M  a.txt\n?? b.txt\n"
    );
    frames(&mut h, 3);
    h.get_by_label_contains("Staged (1)");
    // Commit with the message.
    h.get_by_label("Message").click();
    frames(&mut h, 1);
    h.event(egui::Event::Text("Change a".into()));
    frames(&mut h, 2);
    h.get_by_label("Commit…").click();
    frames(&mut h, 4);
    assert!(matches!(
        h.state().dialog,
        Some(super::super::Dialog::VcsOperation(_))
    ));
    h.get_by_label("Review").click();
    wait_until(&mut h, "the plan", |app| {
        matches!(
            &app.dialog,
            Some(super::super::Dialog::VcsOperation(f))
                if matches!(f.stage, ide_workbench::model::vcs_form::Stage::Review(_))
        )
    });
    frames(&mut h, 3);
    // The form's Run (the left bar has a Run view too): the modal's,
    // drawn last.
    h.query_all(by().label("Run").role(Role::Button))
        .last()
        .unwrap()
        .click();
    let root = ws.root.clone();
    wait_until(&mut h, "the commit", move |app| {
        // A refused Run stays in the form with its reason.
        if let Some(super::super::Dialog::VcsOperation(f)) = &app.dialog {
            assert_eq!(f.error, None, "Run was refused");
        }
        std::process::Command::new("git")
            .args(["log", "-1", "--format=%s"])
            .current_dir(&root)
            .output()
            .is_ok_and(|o| o.stdout == b"Change a\n")
    });
    wait_until(&mut h, "the message to clear", |app| {
        app.vcs.message.is_empty()
    });
    assert_eq!(git(&["log", "-1", "--format=%s"]).unwrap(), "Change a\n");
    assert_eq!(git(&["status", "--porcelain"]).unwrap(), "?? b.txt\n");
}

/// NF-019 (`vcsOps.test.ts` and the plan fieldset): an operation with a
/// plan lists its items once the arguments it depends on are given;
/// moving one changes the plan, the review says it rewrites commits, and
/// the run does it.
#[test]
fn an_interactive_plan_is_edited_reviewed_and_run() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let root = ws.root.clone();
    let git = |args: &[&str]| git_fixed(&root, args);
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    // The application's own Git reads the repository's identity.
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    for (file, subject) in [("a.txt", "First"), ("b.txt", "Second"), ("c.txt", "Third")] {
        std::fs::write(ws.root.join(file), subject).unwrap();
        git(&["add", file]).unwrap();
        git(&["commit", "-q", "-m", subject]).unwrap();
    }
    let base = git(&["rev-parse", "HEAD~2"]).unwrap().trim().to_owned();
    let mut h = opened(&ws);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the repository", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.initialised)
    });
    let repo = h.state().ide.vcs_repositories()[0].root.clone();
    let offer = h
        .state_mut()
        .ide
        .vcs_operations(&repo)
        .into_iter()
        .find(|o| o.target.repository)
        .unwrap();
    let at = offer
        .operations
        .iter()
        .position(|o| {
            o.params
                .iter()
                .any(|p| matches!(p.kind, ide_vcs::ParamKind::Plan { .. }))
        })
        .expect("an operation with a plan");
    let mut form = ide_workbench::model::vcs_form::OperationForm::new(offer, at);
    h.state_mut().dialog = Some(super::super::Dialog::VcsOperation(Box::new(form.clone())));
    frames(&mut h, 4);
    h.get_by_label_contains("fill in the fields above");
    form.set("base", base);
    h.state_mut().dialog = Some(super::super::Dialog::VcsOperation(Box::new(form)));
    let deadline = Instant::now() + Duration::from_secs(15);
    let has = |h: &Harness<'static, SoriteApp>, a: &str, b: &str| {
        h.query_all(by().label_contains(a))
            .any(|n| n.accesskit_node().label().is_some_and(|l| l.contains(b)))
    };
    while !has(&h, "Move Up", "Third") {
        assert!(Instant::now() < deadline, "the plan's items");
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(&mut h, 2);
    assert!(has(&h, "Action for", "Second"));
    assert!(has(&h, "New message for", "Third"));
    // Third before Second.
    h.query_all(by().label_contains("Move Up"))
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains("Third"))
        })
        .unwrap()
        .click();
    frames(&mut h, 3);
    let plan = match &h.state().dialog {
        Some(super::super::Dialog::VcsOperation(f)) => f.values["plan"].clone(),
        _ => panic!("the form closed"),
    };
    let lines: Vec<&str> = plan.lines().collect();
    assert_eq!(lines.len(), 2, "{plan}");
    assert!(lines.iter().all(|l| l.split(' ').count() == 2), "{plan}");
    h.get_by_label("Review").click();
    wait_until(&mut h, "the plan", |app| {
        matches!(
            &app.dialog,
            Some(super::super::Dialog::VcsOperation(f))
                if matches!(f.stage, ide_workbench::model::vcs_form::Stage::Review(_))
        )
    });
    frames(&mut h, 3);
    h.get_by_label("Rewrites commits.");
    h.get_by_label("You will be asked to confirm before it runs.");
    h.get_by_label("Confirm and Run").click();
    wait_until(&mut h, "the rebase", |_| {
        git_fixed(&ws.root, &["log", "--format=%s"]).as_deref() == Some("Second\nThird\nFirst\n")
    });
}

/// NF-019: the version control commands of the editor: next and previous
/// change, Open Changes, Compare with Revision and the operations picker.
#[test]
fn the_editors_version_control_commands() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let root = ws.root.clone();
    let git = |args: &[&str]| git_fixed(&root, args);
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    let lines: Vec<String> = (1..=20).map(|i| format!("line {i}\n")).collect();
    std::fs::write(ws.root.join("a.txt"), lines.concat()).unwrap();
    git(&["add", "a.txt"]).unwrap();
    git(&["commit", "-q", "-m", "start"]).unwrap();
    let mut changed = lines.clone();
    changed[4] = "five\n".into();
    changed[14] = "fifteen\n".into();
    std::fs::write(ws.root.join("a.txt"), changed.concat()).unwrap();
    let mut h = opened(&ws);
    open(&mut h, &ws, "a.txt");
    let id = h.state().active().unwrap();
    wait_until(&mut h, "the change marks", move |app| {
        app.views
            .get(&id)
            .is_some_and(|v| v.change_marks().len() == 2)
    });
    let line = |h: &Harness<'static, SoriteApp>| {
        let d = h.state().ide.document(id).unwrap();
        d.text.char_to_line(d.selection.head)
    };
    assert_eq!(line(&h), 0);
    command(&mut h, "vcs.nextChange");
    assert_eq!(line(&h), 4);
    command(&mut h, "vcs.nextChange");
    assert_eq!(line(&h), 14);
    command(&mut h, "vcs.nextChange");
    assert_eq!(line(&h), 4, "wraps");
    command(&mut h, "vcs.previousChange");
    assert_eq!(line(&h), 14, "wraps back");
    // Alt+F5 is Go to Next Change (the WebView editor's key).
    h.get_by_label("Editor: a.txt").click();
    frames(&mut h, 2);
    press(&mut h, Modifiers::ALT, Key::F5);
    frames(&mut h, 2);
    assert_eq!(line(&h), 4, "Alt+F5 wraps to the first change");
    // A change mark's preview: what it replaced, and Revert.
    h.state_mut().change_preview = Some(super::super::ChangePopup {
        doc: id,
        line: 4,
        at: egui::pos2(320.0, 200.0),
    });
    frames(&mut h, 3);
    h.get_by_label("Index (staged): 1 line");
    h.get_by_label("line 5");
    h.get_by_label("Revert").click();
    frames(&mut h, 2);
    let text = h.state().ide.document(id).unwrap().text.text();
    assert!(text.contains("line 4\nline 5\nline 6"), "{text}");
    assert!(h.state().change_preview.is_none());
    // Revert Change at the caret (line 15).
    command(&mut h, "vcs.nextChange");
    let text = h.state().ide.document(id).unwrap().text.text();
    let at = text.lines().position(|l| l == "fifteen").unwrap();
    assert_eq!(line(&h), at);
    command(&mut h, "vcs.revertChange");
    let text = h.state().ide.document(id).unwrap().text.text();
    assert_eq!(text, lines.concat(), "back to the base");
    // Open Changes: the first comparison with a change.
    command(&mut h, "vcs.openChanges");
    wait_until(&mut h, "the comparison", |app| {
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some()
    });
    // Compare with Revision: the revision typed.
    open(&mut h, &ws, "a.txt");
    command(&mut h, "vcs.compareWithRevision");
    frames(&mut h, 2);
    h.get_by_label("Revision").type_text("HEAD");
    frames(&mut h, 1);
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    wait_until(&mut h, "the revision's comparison", |app| {
        app.shell
            .groups
            .groups
            .iter()
            .any(|g| g.tabs.iter().filter(|t| t.comparison().is_some()).count() >= 2)
    });
    // The operations of the repository, to pick one.
    command(&mut h, "vcs.operations");
    frames(&mut h, 2);
    h.get_by_label("Filter operations").type_text("fetch");
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    frames(&mut h, 3);
    assert!(matches!(
        &h.state().dialog,
        Some(super::super::Dialog::VcsOperation(f)) if f.spec().label.contains("Fetch")
    ));
    command(&mut h, "vcs.refresh");
}

/// UI-005: Keyboard Shortcuts lists the key map and edits it through the
/// core; the toolbar shows the new key at once, and Reset restores it.
#[test]
fn keyboard_shortcuts_edit_the_key_map() {
    let ws = workspace();
    let mut h = opened(&ws);
    command(&mut h, "app.keyboardShortcuts");
    frames(&mut h, 2);
    // The default chord as this platform's key map has it (Ctrl+F5; ⌘F5
    // on macOS).
    let chord = h
        .state()
        .keymap
        .current()
        .chord_for("run.run")
        .map(|k| k.to_string())
        .unwrap();
    type_text(&mut h, &chord.to_lowercase());
    frames(&mut h, 2);
    // The control names the chord as the key map stores it.
    h.get_by_label(&format!("Run (Run): {chord}")).click();
    frames(&mut h, 2);
    press(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::F6);
    frames(&mut h, 3);
    assert_eq!(
        h.state()
            .ide
            .settings()
            .keybindings
            .get("run.run")
            .map(String::as_str),
        // Saved as the key map writes the primary modifier here.
        Some(if cfg!(target_os = "macos") {
            "Cmd+Alt+F6"
        } else {
            "Ctrl+Alt+F6"
        }),
        "saved as an override"
    );
    assert!(h.state().ide.task_runs().is_empty(), "the key ran nothing");
    // The toolbar shows the new key, written as the application names
    // keys (the kit fixes the names so scenes match on every OS).
    let run_title = |h: &Harness<'static, SoriteApp>| {
        let key = h
            .state()
            .keymap
            .label("run.run", h.state().key_labels)
            .unwrap();
        format!("Run ({key})")
    };
    let title = run_title(&h);
    assert!(title.contains("F6"), "{title}");
    h.get_by_label(&title);
    // Find it again by its new key, and reset it.
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 2);
    command(&mut h, "app.keyboardShortcuts");
    frames(&mut h, 2);
    type_text(&mut h, "alt+f6");
    frames(&mut h, 2);
    h.get_by_label("Reset").click();
    frames(&mut h, 3);
    assert!(!h.state().ide.settings().keybindings.contains_key("run.run"));
    press(&mut h, Modifiers::NONE, Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().dialog.is_none());
    let title = run_title(&h);
    assert!(title.contains("F5"), "{title}");
    h.get_by_label(&title);
}

/// The Keymap picker in Keyboard Shortcuts chooses a base keymap from
/// extensions (sorite.keymap-intellij): its keys apply at once, the
/// choice is saved, and Sorite (default) goes back.
#[test]
fn keyboard_shortcuts_choose_the_intellij_keymap() {
    let ws = workspace();
    let mut h = opened(&ws);
    command(&mut h, "app.keyboardShortcuts");
    frames(&mut h, 2);
    let id = h
        .state()
        .ide
        .keymaps()
        .iter()
        .find(|k| k.label.contains("IntelliJ"))
        .map(|k| (k.id.clone(), k.label.clone()))
        .expect("the bundled IntelliJ keymap");
    h.get_by_role_and_label(Role::ComboBox, "Keymap")
        .click_accesskit();
    frames(&mut h, 2);
    h.get_by_label(&id.1).click_accesskit();
    frames(&mut h, 3);
    assert_eq!(h.state().ide.selected_keymap(), Some(id.0.as_str()));
    let chord = |h: &Harness<'static, SoriteApp>| {
        h.state()
            .keymap
            .current()
            .chord_for("editor.duplicateLine")
            .map(|k| k.to_string())
    };
    assert_eq!(
        chord(&h).as_deref(),
        Some(if cfg!(target_os = "macos") {
            "Cmd+D"
        } else {
            "Ctrl+D"
        })
    );
    // An accessibility click leaves the list open (a pointer click
    // closes it); open it only if it closed.
    if h.query_by_role_and_label(Role::Button, "Sorite (default)")
        .is_none()
    {
        h.get_by_role_and_label(Role::ComboBox, "Keymap")
            .click_accesskit();
        frames(&mut h, 2);
    }
    h.get_by_role_and_label(Role::Button, "Sorite (default)")
        .click_accesskit();
    frames(&mut h, 3);
    assert_eq!(h.state().ide.selected_keymap(), None);
    assert_ne!(chord(&h).as_deref(), Some("Ctrl+D"));
}

#[test]
fn a_comparison_tab_stages_one_change_of_a_file() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    let lines: Vec<String> = (1..=10).map(|i| format!("line {i}\n")).collect();
    std::fs::write(ws.root.join("a.txt"), lines.concat()).unwrap();
    git(&["add", "a.txt"]).unwrap();
    git(&["commit", "-q", "-m", "start"]).unwrap();
    let mut changed = lines.clone();
    changed[1] = "line two\n".into();
    changed[7] = "line eight\n".into();
    std::fs::write(ws.root.join("a.txt"), changed.concat()).unwrap();
    let mut h = opened(&ws);
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the change", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.changes == 1)
    });
    open_change_menu(&mut h, "a.txt, Modified", "Show Changes");
    h.get_by_label("Show Changes").click();
    wait_until(&mut h, "the comparison", |app| {
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some_and(|id| {
                matches!(
                    app.ide.vcs_comparison(id),
                    Some(ide_core::vcs::diff::ComparisonState::Ready(_))
                )
            })
    });
    frames(&mut h, 3);
    // Side by side: two columns, each an editor-view text view.
    h.get_by_label_contains("Comparison left: a.txt");
    h.get_by_label_contains("Comparison right: a.txt");
    // To the second change, and stage only it.
    h.get_by_label("Next Change").click();
    frames(&mut h, 2);
    h.get_by_label("Next Change").click();
    frames(&mut h, 2);
    h.get_by_label("Stage Selection").click();
    let root = ws.root.clone();
    wait_until(&mut h, "the staged change", move |_| {
        std::process::Command::new("git")
            .args(["diff", "--cached", "--numstat"])
            .current_dir(&root)
            .output()
            .is_ok_and(|o| o.stdout == b"1\t1\ta.txt\n")
    });
    let staged = git(&["diff", "--cached"]).unwrap();
    assert!(staged.contains("+line eight"), "{staged}");
    assert!(!staged.contains("line two"), "{staged}");
    let unstaged = git(&["diff"]).unwrap();
    assert!(unstaged.contains("+line two"), "{unstaged}");
    assert!(!unstaged.contains("line eight"), "{unstaged}");
    // The comparison reads both sides again after the change.
    wait_until(&mut h, "the comparison again", |app| {
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some_and(|id| {
                matches!(
                    app.ide.vcs_comparison(id),
                    Some(ide_core::vcs::diff::ComparisonState::Ready(v))
                        if v.diff.as_ref().is_some_and(|d| d.hunks.len() == 1)
                )
            })
    });
    frames(&mut h, 3);
    // One column.
    h.get_by_label("Unified").click();
    frames(&mut h, 3);
    h.get_by_label_contains("Comparison: a.txt");
    assert!(h.query_by_label_contains("Comparison left").is_none());
    // Closing the tab closes the comparison in the core.
    let id = h
        .state()
        .shell
        .active_tab()
        .and_then(|t| t.comparison())
        .unwrap();
    let group = h.state().shell.groups.active;
    h.state_mut().close_comparison_tab(group, id);
    assert!(h.state().ide.vcs_comparison(id).is_none());
}

#[test]
fn the_working_side_of_a_comparison_is_edited_in_place() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    std::fs::write(ws.root.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    git(&["add", "a.txt"]).unwrap();
    git(&["commit", "-q", "-m", "start"]).unwrap();
    std::fs::write(ws.root.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    let mut h = opened(&ws);
    let path = ws.root.join("a.txt");
    // The repository is found and read in the background (slow on the
    // Windows runner): compare once its status has the change.
    wait_until(&mut h, "the change, settled", |app| {
        app.ide
            .vcs_repositories()
            .iter()
            .any(|r| r.changes == 1 && !r.refreshing)
    });
    h.state_mut().open_comparison(&path, None);
    let ready = |hunks: usize| {
        move |app: &SoriteApp| {
            app.shell
                .active_tab()
                .and_then(|t| t.comparison())
                .is_some_and(|id| {
                    matches!(
                        app.ide.vcs_comparison(id),
                        Some(ide_core::vcs::diff::ComparisonState::Ready(v))
                            if v.diff.as_ref().is_some_and(|d| d.hunks.len() == hunks)
                    )
                })
        }
    };
    wait_until(&mut h, "the comparison", ready(1));
    frames(&mut h, 3);
    h.get_by_label("Edit").click();
    wait_until(&mut h, "the editor", |app| {
        app.comparison_document().is_some()
    });
    frames(&mut h, 4);
    // No tab opened for the file: the comparison shows it.
    assert_eq!(h.state().shell.groups.groups[0].tabs.len(), 1);
    h.get_by_label_contains("Comparison left: a.txt");
    // Type at the start of the file: a second change.
    h.get_by_label("Editor: a.txt").click();
    frames(&mut h, 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Home);
    frames(&mut h, 1);
    h.get_by_label("Editor: a.txt").type_text("zero\n");
    frames(&mut h, 2);
    let doc = h.state().comparison_document().unwrap();
    assert!(h.state().ide.document(doc).unwrap().is_dirty());
    // The comparison reads the editor's text again after a pause.
    wait_until(&mut h, "the new change", ready(2));
    // Save applies to the edited file (the active tab is the comparison).
    let ctx = h.ctx.clone();
    h.state_mut().run_command("file.save", &ctx);
    wait_until(&mut h, "the save", move |app| {
        app.ide.document(doc).is_some_and(|d| !d.is_dirty())
    });
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "zero\none\nTWO\nthree\n"
    );
    // Stop editing: the saved file closes; no tab is left behind.
    frames(&mut h, 2);
    h.get_by_label("Stop Editing").click();
    frames(&mut h, 4);
    assert!(h.state().ide.document(doc).is_none());
    assert_eq!(h.state().shell.groups.groups[0].tabs.len(), 1);
    wait_until(&mut h, "the disk comparison", ready(2));
    h.get_by_label("Stage Selection");
}

#[test]
fn the_history_tab_lists_revisions_and_opens_their_changes() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    for (text, subject) in [
        ("one\n", "First"),
        ("one\ntwo\n", "Second"),
        ("one\ntwo\nthree\n", "Third"),
    ] {
        std::fs::write(ws.root.join("a.txt"), text).unwrap();
        git(&["add", "a.txt"]).unwrap();
        git(&["commit", "-q", "-m", subject]).unwrap();
    }
    let mut h = opened(&ws);
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the repository", |app| {
        app.ide
            .vcs_repositories()
            .iter()
            .any(|r| r.changes == 0 && r.initialised)
    });
    frames(&mut h, 3);
    h.get_by_label("History").click();
    let loaded = |app: &SoriteApp| {
        app.shell.active_tab().and_then(|t| match t {
            TabKey::History(id) => app
                .ide
                .vcs_history(id)
                .filter(|v| !v.loading)
                .map(|v| v.revisions.len()),
            _ => None,
        })
    };
    wait_until(&mut h, "the history", move |app| loaded(app) == Some(3));
    frames(&mut h, 3);
    h.get_by_label_contains("3 revisions");
    // The newest first; choose the second.
    h.get(by().label_contains("Second, Test").role(Role::TreeItem))
        .click();
    frames(&mut h, 2);
    wait_until(&mut h, "the details", |app| {
        let Some(TabKey::History(id)) = app.shell.active_tab() else {
            return false;
        };
        let v = app.ide.vcs_history(id).unwrap();
        let rev = &v.revisions[1].id;
        matches!(
            app.ide.vcs_revision_detail(&v.repo_root, rev),
            Some(ide_core::vcs::history::DetailState::Ready(_))
        )
    });
    frames(&mut h, 3);
    h.get_by_label_contains("1 changed file");
    // Annotated at that revision: two lines, one per revision.
    h.get_by_label("Annotate").click();
    wait_until(&mut h, "the annotation", |app| app.history_tabs_annotated());
    frames(&mut h, 3);
    h.get_by_label_contains("Annotation: a.txt at");
    h.get_by_label("Back to Details").click();
    frames(&mut h, 3);
    // The change opens in a comparison tab.
    h.get_by_label("Show Change").click();
    wait_until(&mut h, "the comparison", |app| {
        app.shell
            .active_tab()
            .and_then(|t| t.comparison())
            .is_some_and(|id| {
                matches!(
                    app.ide.vcs_comparison(id),
                    Some(ide_core::vcs::diff::ComparisonState::Ready(v))
                        if v.diff.as_ref().is_some_and(|d| d.hunks.len() == 1)
                )
            })
    });
    // A filter narrows the list in the core.
    let history = h.state().shell.groups.groups[0]
        .tabs
        .iter()
        .find_map(|t| match t {
            TabKey::History(id) => Some(*id),
            _ => None,
        })
        .unwrap();
    h.state_mut().shell.open(TabKey::History(history));
    frames(&mut h, 3);
    h.get_by_label("Filter by message").click();
    frames(&mut h, 1);
    h.event(egui::Event::Text("Third".into()));
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the filtered history", move |app| {
        app.ide.vcs_history(history).is_some_and(|v| {
            !v.loading && v.revisions.len() == 1 && v.revisions[0].subject == "Third"
        })
    });
    // Closing the tab closes the view in the core.
    let group = h.state().shell.groups.active;
    h.state_mut().close_history_tab(group, history);
    assert!(h.state().ide.vcs_history(history).is_none());
}

#[test]
fn line_annotations_label_each_run_and_open_its_revision() {
    let ws = Workspace::new().file("a.txt", "x\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    for (text, subject) in [("one\n", "First"), ("one\ntwo\n", "Second")] {
        std::fs::write(ws.root.join("a.txt"), text).unwrap();
        git(&["add", "a.txt"]).unwrap();
        git(&["commit", "-q", "-m", subject]).unwrap();
    }
    // A saved change not yet committed.
    std::fs::write(ws.root.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let mut h = opened(&ws);
    wait_until(&mut h, "the repository", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.initialised)
    });
    open(&mut h, &ws, "a.txt");
    let doc = h.state().active().unwrap();
    command(&mut h, "vcs.annotate");
    wait_until(&mut h, "the annotation", move |app| {
        matches!(
            app.ide.vcs_document_annotation(doc),
            Some(ide_core::vcs::history::AnnotationState::Ready(_))
        )
    });
    frames(&mut h, 3);
    h.get_by_label("Line annotations");
    // One label per run: First, Second, then the saved change.
    let labels = h.state().annotation_texts(doc);
    assert_eq!(labels.len(), 3, "{labels:?}");
    assert!(labels[0].contains("Test"), "{labels:?}");
    assert!(labels[1].contains("Test"), "{labels:?}");
    assert_eq!(labels[2], "Not committed");
    // A click on a revision opens the history with it selected.
    let b = h
        .get_by_label("Line annotations")
        .accesskit_node()
        .bounding_box()
        .unwrap();
    let at = egui::pos2(b.x0 as f32 + 10.0, b.y0 as f32 + 5.0);
    h.event(egui::Event::PointerMoved(at));
    frames(&mut h, 2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    wait_until(&mut h, "the history at the revision", |app| {
        let Some(TabKey::History(id)) = app.shell.active_tab() else {
            return false;
        };
        app.history_selected(id).as_deref() == Some("First")
    });
    // The file's history and annotations off.
    h.state_mut().shell.open(TabKey::Document(doc));
    frames(&mut h, 2);
    command(&mut h, "vcs.fileHistory");
    wait_until(&mut h, "the file history", |app| {
        matches!(app.shell.active_tab(), Some(TabKey::History(id))
            if app.ide.vcs_history(id).is_some_and(|v| !v.loading && v.revisions.len() == 2))
    });
    h.state_mut().shell.open(TabKey::Document(doc));
    frames(&mut h, 2);
    command(&mut h, "vcs.annotate");
    frames(&mut h, 3);
    assert!(h.state().ide.vcs_document_annotation(doc).is_none());
    assert!(h.query_by_label("Line annotations").is_none());
}

#[test]
fn the_merge_pane_takes_sides_and_marks_the_file_resolved() {
    let ws = Workspace::new().file("lib.rs", "a\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
    };
    if git(&["init", "-q", "-b", "main"]).is_none_or(|o| !o.status.success()) {
        eprintln!("git is not available: skipped");
        return;
    }
    git(&["config", "user.name", "Test"]).unwrap();
    git(&["config", "user.email", "test@example.invalid"]).unwrap();
    let base = "one\n10\nthree\nfour\nfive\nsix\nname\nend\n";
    let write = |text: &str| std::fs::write(ws.root.join("lib.rs"), text).unwrap();
    write(base);
    git(&["add", "lib.rs"]).unwrap();
    git(&["commit", "-q", "-m", "base"]).unwrap();
    git(&["checkout", "-q", "-b", "topic"]).unwrap();
    write(&base.replace("10", "12").replace("name", "corner"));
    git(&["commit", "-q", "-am", "topic"]).unwrap();
    git(&["checkout", "-q", "main"]).unwrap();
    write(&base.replace("10", "9").replace("name", "the shop"));
    git(&["commit", "-q", "-am", "main"]).unwrap();
    let _ = git(&["merge", "topic"]);
    assert!(
        std::fs::read_to_string(ws.root.join("lib.rs"))
            .unwrap()
            .contains("<<<<<<<")
    );
    let mut h = opened(&ws);
    h.state_mut().ide.set_workspace_trust(true).unwrap();
    h.state_mut().show_view("vcs");
    wait_until(&mut h, "the conflict", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.changes == 1)
    });
    frames(&mut h, 3);
    // A conflicted file opens with its merge pane.
    h.get(by().label_contains("lib.rs").role(Role::TreeItem))
        .click_secondary();
    frames(&mut h, 4);
    h.get_by_label("Open in Merge Editor").click();
    wait_until(&mut h, "the sides", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with("lib.rs"))
            && app.ide.vcs_merges().len() == 1
    });
    frames(&mut h, 4);
    wait_until(&mut h, "the merge to load", |app| {
        app.merge_ready_blocks() == Some(2)
    });
    frames(&mut h, 4);
    h.get_by_label_contains("Ours side: main");
    h.get_by_label_contains("Base side");
    h.get_by_label_contains("Theirs side: topic");
    h.get_by_label_contains("conflict marker lines left");
    // Next goes to the first block; take theirs there, then ours in the
    // second.
    h.get_by_label("Next Conflict").click();
    frames(&mut h, 3);
    h.get_by_label("Conflict 1 of 2");
    h.get_by_label("Accept Theirs").click();
    frames(&mut h, 3);
    h.get_by_label("Conflict 1 of 1");
    h.get_by_label("Accept Ours").click();
    frames(&mut h, 3);
    h.get_by_label("No conflicts left");
    h.get_by_label_contains("Save the result first");
    let doc = h.state().active().unwrap();
    assert_eq!(
        h.state().ide.document(doc).unwrap().text.text(),
        "one\n12\nthree\nfour\nfive\nsix\nthe shop\nend\n"
    );
    h.state_mut().ide.save(doc).unwrap();
    frames(&mut h, 3);
    h.get_by_label("Mark Resolved").click();
    wait_until(&mut h, "the file resolved", |app| {
        app.ide.vcs_merges().is_empty()
    });
    let staged = git(&["diff", "--cached", "--name-only"]).unwrap();
    assert_eq!(String::from_utf8_lossy(&staged.stdout).trim(), "lib.rs");
}

#[test]
fn the_explorer_says_why_a_file_is_ignored_and_results_lead_on() {
    let ws = Workspace::new()
        .file(".gitignore", "# logs\n*.log\n")
        .file("a.log", "x\n")
        .file("a.txt", "x\n");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&ws.root)
            .output()
            .ok()
            .filter(|o| o.status.success())
    };
    if git(&["init", "-q", "-b", "main"]).is_none() {
        eprintln!("git is not available: skipped");
        return;
    }
    let mut h = opened(&ws);
    wait_until(&mut h, "the repository", |app| {
        app.ide.vcs_repositories().iter().any(|r| r.initialised)
    });
    frames(&mut h, 3);
    h.get(by().label_contains("a.log").role(Role::TreeItem))
        .click_secondary();
    frames(&mut h, 3);
    // Already ignored: the rule is explained, and Ignore is not offered.
    assert!(
        h.get_by_label("Ignore in Version Control")
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_label("Why Is This Ignored?").click();
    wait_until(&mut h, "the rule file", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path.ends_with(".gitignore"))
    });
    frames(&mut h, 2);
    h.get_by_label_contains("a.log is ignored by \u{201c}*.log\u{201d} in .gitignore line 2.");

    // An inspection's results: a folder inside leads to its history.
    let results = ide_workbench::model::vcs::RunResults {
        title: "List Submodules".into(),
        message: "1 item(s)".into(),
        items: vec![ide_workbench::model::vcs::ResultItem {
            label: "src".into(),
            detail: Some("recorded abc".into()),
            action: Some(ide_workbench::model::vcs::ItemAction::History(
                ws.root.clone(),
            )),
        }],
        more: 0,
    };
    h.state_mut().dialog = Some(super::super::Dialog::VcsResults(Box::new(results)));
    frames(&mut h, 4);
    h.get_by_label_contains("src · recorded abc");
    h.get_by_label("Show History").click();
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none());
    assert!(matches!(
        h.state().shell.active_tab(),
        Some(TabKey::History(_))
    ));
}

/// NF-020: the chat (in a conversation tab since AW-009) after an
/// answer, and the request preview, in both themes. The provider's address is the only line that changes per
/// run; it is replaced.
#[test]
fn the_ai_scenes_in_both_themes() {
    use super::Reply;
    for theme in ["dark", "light"] {
        for page in ["chat", "preview"] {
            let ai = super::fake_ai(vec![Reply::Stream(
                vec!["It lists the plan. See notes.txt:1.\n```rust\nfn plan() {}\n```".into()],
                Duration::ZERO,
            )]);
            let ws = Workspace::new().file("notes.txt", "plan\n").settings(&format!(
                "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{}\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\n",
                ai.url
            ));
            let mut h = opened(&ws);
            h.state_mut().open_chat();
            frames(&mut h, 3);
            h.get_by_label("Message to AI").click();
            h.step();
            h.get_by_label("Message to AI")
                .type_text("What is in the notes?");
            h.step();
            h.get_by_label("Preview and Send…").click();
            wait_until(&mut h, "the preview", |app| {
                app.ide.ai().preview().is_some()
            });
            frames(&mut h, 6);
            if page == "chat" {
                h.get_by_label("Send").click();
                wait_until(&mut h, "the answer", |app| {
                    app.ide.ai().chat.status == "Done"
                });
                // Citations of closed files are checked on a worker
                // (P4-034): on a slow runner six frames were not enough
                // (Windows, run 51522927069).
                wait_until(&mut h, "the citations checked", |app| {
                    app.ide
                        .ai()
                        .chat
                        .citations
                        .as_ref()
                        .is_some_and(|c| !c.pending())
                });
                frames(&mut h, 6);
            }
            let scene: String = scene_summary(&h, &ws)
                .replace(&ai.url, "<provider>")
                .lines()
                .filter(|l| !l.trim_start().starts_with("TextRun "))
                .map(|l| format!("{l}\n"))
                .collect();
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("snapshots")
                .join(format!("ai-{theme}-{page}.scene"));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
                panic!(
                    "the {theme} AI {page} differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

/// AW-009: the Agents window with a run waiting for its plan's approval,
/// in both themes. The workspace path is the only per-run line; it is
/// replaced.
#[test]
fn the_agents_scene_in_both_themes() {
    use super::Reply;
    for theme in ["dark", "light"] {
        let ai = super::fake_ai(vec![Reply::Stream(
            vec!["1. Read notes.txt".into()],
            Duration::ZERO,
        )]);
        let ws = Workspace::new().file("notes.txt", "plan\n").settings(&format!(
            "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nagent = \"local/m\"\n",
            ai.url
        ));
        let mut h = opened(&ws);
        h.state_mut().ide.set_workspace_sharing(true).unwrap();
        h.state_mut()
            .run_ai_workbench_command("sorite.ai.showAgents");
        frames(&mut h, 2);
        h.state_mut()
            .ide
            .conversation_new_run("Summarise the notes", false, true)
            .unwrap();
        wait_until(&mut h, "the plan", |app| {
            app.ide.ai().agent_runs().any(|(_, s)| {
                s.agent
                    .run
                    .as_ref()
                    .is_some_and(|r| r.state().label() == "waiting for plan approval")
            })
        });
        frames(&mut h, 6);
        let root = ws.root.display().to_string();
        let scene: String = scene_summary(&h, &ws)
            .replace(&ai.url, "<provider>")
            .replace(&root, "<root>")
            .lines()
            .filter(|l| !l.trim_start().starts_with("TextRun "))
            // Token estimates follow the request's size (paths differ).
            .filter(|l| !l.starts_with("Label \"Steps "))
            // The folder's path differs per system (macOS temp folders).
            .filter(|l| !l.ends_with("; looks only\""))
            .map(|l| format!("{l}\n"))
            .collect();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("snapshots")
            .join(format!("agents-{theme}.scene"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &scene).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
        });
        if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
            panic!(
                "the {theme} Agents window differs from {}:\n{diff}",
                path.display()
            );
        }
    }
}

/// AG-010: the charter dialog and a live agent session (status bar
/// indicator and the session's part of its run card), in both themes.
#[test]
fn the_agent_session_scenes_in_both_themes() {
    use super::Reply;
    use ide_core::contracts::wire::{CharterRequest, RootId};
    for theme in ["dark", "light"] {
        let ai = super::fake_ai(vec![Reply::Stream(
            vec!["1. Read notes.txt".into()],
            Duration::ZERO,
        )]);
        let ws = Workspace::new().file("notes.txt", "plan\n").settings(&format!(
            "theme = \"builtin.{theme}\"\n[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nagent = \"local/m\"\n",
            ai.url
        ));
        let mut h = opened(&ws);
        h.state_mut().ide.set_workspace_sharing(true).unwrap();
        h.state_mut()
            .run_ai_workbench_command("sorite.ai.showAgents");
        frames(&mut h, 2);
        let (_, run) = h
            .state_mut()
            .ide
            .conversation_new_run("Find the bug", false, true)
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
            classes: vec!["debug.observe".into(), "debug.breakpoints".into()],
            budgets: None,
            purpose: "Find why the total is wrong".into(),
        };
        h.state_mut()
            .ide
            .agent_request_charter(run, &request)
            .unwrap();
        h.state_mut().review_charter(run);
        frames(&mut h, 6);
        let root_text = ws.root.display().to_string();
        let summary = |h: &Harness<'static, SoriteApp>| -> String {
            scene_summary(h, &ws)
                .replace(&ai.url, "<provider>")
                .replace(&root_text, "<root>")
                .lines()
                .filter(|l| !l.trim_start().starts_with("TextRun "))
                .filter(|l| !l.starts_with("Label \"Steps "))
                .filter(|l| !l.ends_with("; looks only\""))
                // Minutes left move with the clock.
                .filter(|l| !l.contains(" min left "))
                .map(|l| format!("{l}\n"))
                .collect()
        };
        let mut scenes = vec![("charter", summary(&h))];
        h.get_by_label("Approve Session").click();
        frames(&mut h, 6);
        scenes.push(("session", summary(&h)));
        for (name, scene) in scenes {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("snapshots")
                .join(format!("agent-session-{theme}-{name}.scene"));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = super::kit::compare_scenes(&expected, &scene) {
                panic!(
                    "the {theme} agent session {name} scene differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

/// P4-023 customisable toolbar: Customize Toolbar adds a registered
/// command as a button after the toolbar's own items; the button runs it
/// (here Reset Layout, which also clears the person's items); a command
/// that is no longer registered drops out with a notice.
#[test]
fn the_toolbar_takes_the_persons_commands_and_reset_restores_it() {
    let ws = workspace();
    let mut h = opened(&ws);
    command(&mut h, "view.customizeToolbar");
    h.get_by_label("Find a command to add").click();
    frames(&mut h, 1);
    h.get_by_label("Find a command to add")
        .type_text("Reset Layout");
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Button, "Add").click();
    frames(&mut h, 2);
    assert_eq!(h.state().shell.layout().toolbar, ["view.resetLayout"]);
    h.get_by_role_and_label(Role::Button, "Done").click();
    frames(&mut h, 2);
    let toolbar_button = |h: &Harness<'static, SoriteApp>| {
        h.query_all_by_role_and_label(Role::Button, "Reset Layout")
            .count()
    };
    assert_eq!(toolbar_button(&h), 1, "on the toolbar");
    h.get_by_role_and_label(Role::Button, "Reset Layout")
        .click();
    frames(&mut h, 3);
    assert!(
        h.state().shell.layout().toolbar.is_empty(),
        "reset clears it"
    );
    assert_eq!(toolbar_button(&h), 0);

    h.state_mut()
        .shell
        .change_layout(|l| l.toolbar = vec!["gone.command".into()]);
    frames(&mut h, 3);
    assert!(h.state().shell.layout().toolbar.is_empty());
    assert!(
        h.query_by_label_contains("gone.command").is_some(),
        "a notice says so"
    );
}

/// P4-040: in a dock too narrow for its tabs, they scroll in the room the
/// dock's buttons leave. None runs under a button, and the shown one is in
/// view at every width.
#[test]
fn the_panels_tabs_never_run_under_its_buttons() {
    let listed: Vec<_> = ["refactoring", "problems", "output", "terminal", "tests"]
        .into_iter()
        .filter_map(ide_workbench::model::views::view_def)
        .collect();
    assert!(listed.len() >= 4, "{}", listed.len());
    for shown in [listed[0], listed[listed.len() - 1]] {
        let tabs = listed.clone();
        let mut h = Harness::builder()
            .with_size(egui::vec2(160.0, 60.0))
            .build_ui(move |ui| {
                crate::app::shell_ui::panel_tabs(ui, &tabs, shown.id);
            });
        // The same dock made wider and then narrower again.
        for width in [
            160.0, 240.0, 320.0, 480.0, 1200.0, 480.0, 320.0, 240.0, 160.0,
        ] {
            h.set_size(egui::vec2(width, 60.0));
            for _ in 0..6 {
                h.step();
            }
            let close = h.get_by_label("Close panel").rect();
            let menu = format!("{} view actions", shown.title);
            let more = h.get_by_label(&menu).rect();
            assert!(
                close.right() <= width && more.right() <= close.left(),
                "{width}: {more:?} {close:?}"
            );
            // Where a click on the middle of what is left of the tab goes.
            let tab = h.get_by_label(shown.title).rect();
            assert!(
                tab.left() >= 0.0 && tab.left() < more.left() && tab.right() <= more.left() + 1.0
                    || tab.width() > more.left(),
                "{width}: {} at {tab:?}, buttons from {more:?}",
                shown.title
            );
        }
    }
}
