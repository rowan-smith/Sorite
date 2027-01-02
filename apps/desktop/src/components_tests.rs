//! UI-003: the shared components through the gallery, driven by keys and
//! the accessibility tree: every control named, toggles, the overflowing
//! toolbar, splitters, context menus from the keyboard, dialogs that trap
//! and give back focus, key-binding capture, view states, the virtualised
//! grid; plus scene snapshots of the gallery in both themes at 100 and
//! 200 per cent.

use std::path::Path;

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::theme;

use super::kit::{assert_every_control_named, compare_scenes, outline};
use crate::components::DialogFocus;
use crate::gallery::{self, Gallery};

struct State {
    gallery: Gallery,
    focus: DialogFocus,
    dark: bool,
    applied: Option<bool>,
}

fn harness(width: f32, ppp: f32, dark: bool) -> Harness<'static, State> {
    Harness::builder()
        .with_size(egui::vec2(width, 1800.0))
        .with_pixels_per_point(ppp)
        .build_ui_state(
            |ui, s: &mut State| {
                if s.applied != Some(s.dark) {
                    let t = if s.dark {
                        theme::builtin_dark()
                    } else {
                        theme::builtin_light()
                    };
                    crate::style::apply(ui.ctx(), &t, Default::default());
                    s.applied = Some(s.dark);
                }
                s.focus.track(ui.ctx(), s.gallery.dialog_open);
                egui::Frame::central_panel(ui.style())
                    .fill(ui.visuals().panel_fill)
                    .show(ui, |ui| gallery::show(ui, &mut s.gallery));
            },
            State {
                gallery: Gallery::default(),
                focus: DialogFocus::default(),
                dark,
                applied: None,
            },
        )
}

fn steps<S>(h: &mut Harness<'static, S>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

#[test]
fn every_component_is_named_for_assistive_technology() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 3);
    assert_every_control_named(h.root().accesskit_node());
    // Kinds a screen reader tells apart.
    let alert = h.get_by_label("Error: The search could not run: the pattern is not valid.");
    assert_eq!(alert.accesskit_node().role(), Role::Alert);
    let status = h.get_by_label("Unavailable: Open a folder to search it.");
    assert_eq!(status.accesskit_node().role(), Role::Status);
    let progress = h.get_by_label("Indexing: 42%");
    assert_eq!(progress.accesskit_node().role(), Role::ProgressIndicator);
    assert_eq!(
        h.get_by_label("Search text").accesskit_node().role(),
        Role::SearchInput
    );
    assert_eq!(
        h.get_by_label("Problems (12)").accesskit_node().role(),
        Role::Tab
    );
}

#[test]
fn toggles_work_from_the_keyboard_and_report_their_state() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    h.get_by_label("Match case").focus();
    steps(&mut h, 2);
    h.key_press(Key::Space);
    steps(&mut h, 2);
    assert!(h.state().gallery.options.case);
    assert_eq!(
        h.get_by_label("Match case").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.get_by_label("Pin tool window").focus();
    steps(&mut h, 2);
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert!(h.state().gallery.pinned);
}

#[test]
fn a_narrow_toolbar_moves_low_priority_items_into_a_menu() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    assert!(h.query_by_label("More gallery actions").is_none());
    assert!(h.query_by_label("Build").is_some());
    let mut h = harness(120.0, 1.0, true);
    steps(&mut h, 2);
    assert!(
        h.query_by_label("Run (Shift+F10)").is_some(),
        "the highest priority stays"
    );
    assert!(h.query_by_label("Build").is_none());
    h.get_by_label("More gallery actions").click();
    steps(&mut h, 2);
    h.get_by_label("Build").click();
    steps(&mut h, 2);
    assert_eq!(h.state().gallery.last, "build");
}

#[test]
fn a_splitter_moves_with_the_keyboard() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    let node = h.get_by_label("Resize gallery panel");
    assert_eq!(node.accesskit_node().role(), Role::Splitter);
    node.focus();
    steps(&mut h, 2);
    h.key_press(Key::ArrowRight);
    steps(&mut h, 1);
    assert_eq!(h.state().gallery.split, 276.0);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    steps(&mut h, 1);
    assert_eq!(h.state().gallery.split, 212.0);
    h.key_press(Key::Home);
    steps(&mut h, 1);
    let sizes = ide_workbench::model::tokens::sorite_dark().sizes;
    assert_eq!(h.state().gallery.split, sizes.side_min);
    h.key_press(Key::End);
    steps(&mut h, 1);
    assert_eq!(h.state().gallery.split, sizes.side_max);
}

#[test]
fn shift_f10_and_the_menu_key_open_a_context_menu() {
    for (modifiers, key) in [(Modifiers::SHIFT, Key::F10), (Modifiers::NONE, Key::Menu)] {
        let mut h = harness(1280.0, 1.0, true);
        steps(&mut h, 2);
        assert!(h.query_by_label("Hide").is_none());
        h.get_by_label("Search").focus();
        steps(&mut h, 2);
        h.key_press_modifiers(modifiers, key);
        steps(&mut h, 2);
        h.get_by_label("Hide").click();
        steps(&mut h, 2);
        assert_eq!(h.state().gallery.last, "hide Search", "{key:?}");
    }
}

#[test]
fn a_dialog_keeps_focus_inside_and_gives_it_back() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    let opener = h.get_by_label("Open Dialog…");
    opener.focus();
    steps(&mut h, 2);
    h.key_press(Key::Enter);
    steps(&mut h, 3);
    assert!(h.state().gallery.dialog_open);
    let inside = ["New name:", "Cancel", "Rename"];
    for _ in 0..6 {
        h.key_press(Key::Tab);
        steps(&mut h, 1);
        let focused = h
            .root()
            .query_all_by(|n| n.is_focused())
            .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
            .collect::<Vec<_>>();
        assert!(
            focused
                .iter()
                .all(|f| inside.contains(&f.as_str()) || f.is_empty()),
            "focus left the dialog: {focused:?}"
        );
    }
    h.key_press(Key::Escape);
    steps(&mut h, 3);
    assert!(!h.state().gallery.dialog_open, "Escape closes the dialog");
    assert!(
        h.get_by_label("Open Dialog…").is_focused(),
        "focus goes back to the opener"
    );
}

#[test]
fn a_key_binding_is_captured_cleared_and_kept_on_escape() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    h.get_by_label("Run: Ctrl+Shift+F5").focus();
    steps(&mut h, 2);
    h.key_press_modifiers(Modifiers::CTRL, Key::F6);
    steps(&mut h, 2);
    assert_eq!(h.state().gallery.binding.as_deref(), Some("Ctrl+F6"));
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert_eq!(h.state().gallery.binding.as_deref(), Some("Ctrl+F6"));
    h.get_by_label("Run: Ctrl+F6").focus();
    steps(&mut h, 2);
    h.key_press(Key::Delete);
    steps(&mut h, 2);
    assert_eq!(h.state().gallery.binding, None);
    assert!(h.query_by_label("Run: not set").is_some());
}

#[test]
fn a_grid_of_a_million_rows_builds_only_what_is_in_view() {
    let mut h = harness(1280.0, 1.0, true);
    steps(&mut h, 2);
    let grid_name = format!("Results: {} rows, 3 columns", gallery::GRID_ROWS);
    let grid = h.get_by_label(&grid_name);
    assert_eq!(grid.accesskit_node().role(), Role::Grid);
    let cells = h
        .root()
        .query_all(
            egui_kittest::kittest::by()
                .role(Role::Label)
                .label_contains("item "),
        )
        .count();
    assert!(cells > 0 && cells < 64, "{cells} rows built");
    grid.focus();
    // egui keeps arrow keys on a control from its second focused frame.
    steps(&mut h, 2);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::ArrowRight);
    steps(&mut h, 2);
    assert_eq!(h.state().gallery.cell, (1, 1));
}

/// The gallery as a scene summary (the accessibility tree and the large
/// fills), in both themes at 100 and 200 per cent. After an intended
/// change: `UPDATE_SNAPSHOTS=1 cargo test -p sorite-desktop components::the_gallery`.
#[test]
fn the_gallery_scene_in_both_themes_and_two_scales() {
    for (dark, name) in [(true, "dark"), (false, "light")] {
        for ppp in [1.0, 2.0] {
            let mut h = harness(1280.0, ppp, dark);
            steps(&mut h, 3);
            let mut scene = String::from("# tree\n");
            for line in outline(h.root().accesskit_node()) {
                scene.push_str(&line);
                scene.push('\n');
            }
            scene.push_str("# fills\n");
            let snap = |v: f32| (v / 4.0).round() as i32 * 4;
            fn rects(shape: &egui::Shape, out: &mut Vec<(egui::Rect, egui::Color32)>) {
                match shape {
                    egui::Shape::Rect(r) if r.fill.a() > 0 => out.push((r.rect, r.fill)),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| rects(s, out)),
                    _ => {}
                }
            }
            let mut fills = Vec::new();
            for clipped in &h.output().shapes {
                rects(&clipped.shape, &mut fills);
            }
            for (r, c) in fills {
                if r.width() * r.height() < 2000.0 {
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
                .join(format!("gallery-{name}-{}x.scene", ppp as u32));
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &scene).unwrap();
                continue;
            }
            let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!("{}: {e}; write it with UPDATE_SNAPSHOTS=1", path.display())
            });
            if let Err(diff) = compare_scenes(&expected, &scene) {
                panic!(
                    "the {name} gallery at {ppp}x differs from {}:\n{diff}",
                    path.display()
                );
            }
        }
    }
}

/// Frame replacement is a shared component (EM-005): a second tool window
/// (a Run window showing one task's output over its list) uses the same
/// stack and header as the Extensions view. Crumbs are links a pointer or
/// the keyboard follows; the current page is not a link.
#[test]
fn a_second_tool_window_replaces_its_frame_and_goes_back_by_breadcrumb() {
    use ide_workbench::model::frames::FrameStack;
    struct Run {
        frames: FrameStack<&'static str>,
        shown: Vec<String>,
    }
    let mut frames = FrameStack::new("Run");
    frames.push("build", vec!["cargo build".into(), "Output".into()]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(260.0, 200.0))
        .build_ui_state(
            |ui, s: &mut Run| {
                let crumbs = s.frames.breadcrumb();
                let (back, ()) = crate::components::frame_header(ui, &crumbs, |ui| {
                    let _ = ui.button("Stop");
                });
                if let Some(depth) = back {
                    s.frames.back_to(depth);
                }
                s.shown = s.frames.breadcrumb().into_iter().map(|c| c.text).collect();
                ui.label(match s.frames.current() {
                    Some(page) => format!("Page {page}"),
                    None => "Task list".into(),
                });
            },
            Run {
                frames,
                shown: Vec::new(),
            },
        );
    steps(&mut h, 2);
    assert_eq!(h.state().shown, ["Run", "cargo build", "Output"]);
    assert_eq!(
        h.get_by_label("Back to Run").accesskit_node().role(),
        Role::Link
    );
    assert_eq!(
        h.get_by_label("Output").accesskit_node().role(),
        Role::Label
    );
    h.get_by_label("Page build");
    assert_every_control_named(h.root().accesskit_node());

    // The keyboard: Tab to the first crumb, Enter follows it.
    h.key_press(Key::Tab);
    steps(&mut h, 1);
    assert!(h.get_by_label("Back to Run").is_focused());
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(h.state().shown, ["Run"]);
    h.get_by_label("Task list");
    assert!(h.query_by_label("Back to Run").is_none());

    // A pointer follows a crumb too.
    h.state_mut()
        .frames
        .push("build", vec!["cargo build".into(), "Output".into()]);
    steps(&mut h, 2);
    h.get_by_label("Back to Run").click();
    steps(&mut h, 2);
    assert_eq!(h.state().shown, ["Run"]);
}

/// P4-040: a line that arrives above an approval, or a dialog that opens
/// under the pointer, never turns a click into the approval. The keyboard
/// and assistive technology are not affected.
#[test]
fn an_approval_that_just_moved_takes_no_click() {
    #[derive(Default)]
    struct State {
        lines: usize,
        hidden: bool,
        given: usize,
    }
    let mut h = egui_kittest::Harness::builder()
        .with_step_dt(0.05)
        .build_ui_state(
            |ui, s: &mut State| {
                for n in 0..s.lines {
                    ui.label(format!("line {n}"));
                }
                if !s.hidden && crate::components::granting_button(ui, "Approve", true).1 {
                    s.given += 1;
                }
            },
            State::default(),
        );
    let steps = |h: &mut egui_kittest::Harness<'_, State>, n: usize| (0..n).for_each(|_| h.step());
    steps(&mut h, 10);
    h.get_by_label("Approve").click();
    steps(&mut h, 3);
    assert_eq!(h.state().given, 1, "in its place for half a second");

    // A line arrives above it, and the click comes at once.
    h.state_mut().lines = 1;
    h.step();
    h.get_by_label("Approve").click();
    steps(&mut h, 3);
    assert_eq!(h.state().given, 1, "it had just moved");
    steps(&mut h, 10);
    h.get_by_label("Approve").click();
    steps(&mut h, 3);
    assert_eq!(h.state().given, 2);

    // Gone and back in the same place, as a dialog that opens again.
    h.state_mut().hidden = true;
    steps(&mut h, 10);
    h.state_mut().hidden = false;
    h.step();
    h.get_by_label("Approve").click();
    steps(&mut h, 3);
    assert_eq!(h.state().given, 2, "it had just appeared");

    // By name, it does not matter where it is.
    h.state_mut().lines = 3;
    h.step();
    h.get_by_label("Approve").click_accesskit();
    steps(&mut h, 3);
    assert_eq!(h.state().given, 3);
}

/// P4-040: a long finding ends in an ellipsis inside its panel, keeps the
/// place it is at, and shows the whole text when it is pointed at. A short
/// one shows nothing more.
#[test]
fn a_long_finding_stays_in_its_panel_and_is_shown_whole_when_pointed_at() {
    const LONG: &str = "this expression creates a reference which is immediately dereferenced by the compiler: change this to";
    let all = format!("{LONG}\nfor further information visit the rule");
    for (width, message, all, cut) in [
        (420.0, LONG, all.as_str(), true),
        (420.0, "unused", "unused", false),
        (2000.0, LONG, all.as_str(), true),
        (2000.0, LONG, LONG, false),
    ] {
        let (message, all) = (message.to_owned(), all.to_owned());
        let whole = format!("{all}\nclippy needless_borrow main.rs:12");
        let name = format!("{message} clippy needless_borrow main.rs:12");
        let mut labels = crate::labels::Labels::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 200.0))
            .build_ui(move |ui| {
                labels.begin_frame(ui.ctx());
                crate::problems_ui::finding_row(
                    ui,
                    &mut labels,
                    &message,
                    "clippy needless_borrow main.rs:12",
                    &all,
                );
            });
        h.run();
        let row = h.get_by_role_and_label(Role::Button, &name).rect();
        assert!(row.right() <= width, "{row:?} in {width}");
        h.event(egui::Event::PointerMoved(row.center()));
        for _ in 0..8 {
            h.step();
        }
        assert_eq!(h.query_by_label(&whole).is_some(), cut, "{width} {name}");
    }
}

/// Found by DS-017: headings of a table wider than its room took the room
/// of what stands beside it.
#[test]
fn a_wide_table_stays_in_its_room_and_its_headings_move_with_the_cells() {
    let mut cell = (0, 0);
    let mut h = Harness::builder()
        .with_size(egui::vec2(300.0, 200.0))
        .build_ui(move |ui| {
            let room = ui.available_width();
            let columns: Vec<(&str, f32)> = vec![("Heading", 120.0); 8];
            crate::components::grid(ui, "Wide", &columns, 3, &mut cell, |r, c| {
                format!("{r}.{c}")
            });
            assert!(ui.min_rect().width() <= room, "{:?}", ui.min_rect());
        });
    let headings = |h: &Harness<'_>| -> Vec<f32> {
        h.output()
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Heading" => Some(t.pos.x),
                _ => None,
            })
            .collect()
    };
    h.run();
    let before = headings(&h);
    h.hover_at(egui::pos2(100.0, 60.0));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-90.0, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Trackpad,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let after = headings(&h);
    assert!(after[0] < before[0], "{before:?} {after:?}");
}

/// Enter on a row of a tree is the key alone. As a click too, a group would
/// open and close at once. The space bar stays a click.
#[test]
fn enter_on_a_tree_row_is_not_a_click_as_well() {
    use crate::components::{TreeKey, tree_row};
    let mut h = Harness::builder().build_ui_state(
        |ui, (clicks, keys): &mut (usize, Vec<TreeKey>)| {
            crate::style::apply(ui.ctx(), &theme::builtin_dark(), Default::default());
            let id = ui.scope_id().with("row");
            let r = tree_row(ui, id, 20.0, "Group", 1, Some(true), true, true);
            *clicks += usize::from(r.response.clicked());
            keys.extend(r.key);
        },
        (0, Vec::new()),
    );
    steps(&mut h, 2);
    h.get_by_label("Group").click();
    steps(&mut h, 2);
    assert_eq!(h.state().0, 1);
    h.key_press(Key::Enter);
    steps(&mut h, 2);
    assert_eq!(h.state(), &(1, vec![TreeKey::Enter]));
    h.key_press(Key::Space);
    steps(&mut h, 2);
    assert_eq!(h.state(), &(2, vec![TreeKey::Enter]));
}
