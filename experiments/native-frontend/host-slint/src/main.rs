//! Stage C1: the comparison slice in Slint 1.19. A file tree, tabs, a
//! docked bottom panel, theme tokens and the editor view, on the shared
//! session. The same slice exists for egui and Iced.
//!
//! How the editor is embedded: a Slint item cannot draw from a caller's
//! glyph atlas from Rust without a custom renderer hook, so the editor is
//! the retained software surface shown as one `Image`, replaced whenever
//! the surface changes. Keys and pointer events come from a `FocusScope`
//! and a `TouchArea`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use core_bridge::session::Session;
use core_bridge::slice::{Panel, Tree, DARK};
use editor_view::raster::{Order, Retained};
use editor_view::{Action, Motion};
use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ListView } from "std-widgets.slint";

    export struct TreeRow { name: string, depth: int, dir: bool, expanded: bool }

    export component Slice inherits Window {
        title: "Sorite slice (Slint)";
        preferred-width: 1280px;
        preferred-height: 800px;
        // Theme tokens, set from the shared model.
        in property <color> c-window;
        in property <color> c-panel;
        in property <color> c-editor;
        in property <color> c-text;
        in property <color> c-muted;
        in property <color> c-hover;
        in property <length> row-height: 22px;
        in property <length> font: 13px;
        in property <length> tree-width: 260px;
        in property <length> panel-height: 180px;
        in property <length> tab-height: 30px;
        in property <length> indent: 14px;

        in property <[TreeRow]> tree-rows;
        in property <[string]> panel-rows;
        in property <[string]> tabs;
        in property <int> active-tab;
        in property <image> frame;
        in-out property <bool> show-tree: true;
        in-out property <bool> show-panel: true;

        callback tree-clicked(int);
        callback tab-clicked(int);
        callback key(string, bool, bool, bool) -> bool;
        callback pointer(int, length, length);
        callback scrolled(length, length);
        callback resized(length, length);
        callback focus-changed(bool);
        callback wake();
        public function focus-editor() { fs.focus(); }

        background: c-window;
        HorizontalLayout {
            spacing: 0;
            if show-tree: Rectangle {
                width: tree-width;
                background: c-panel;
                ListView {
                    for row[i] in tree-rows: Rectangle {
                        height: row-height;
                        background: ta.has-hover ? c-hover : transparent;
                        accessible-role: button;
                        accessible-label: row.name;
                        ta := TouchArea { clicked => { tree-clicked(i); } }
                        Text {
                            x: 8px + row.depth * indent;
                            height: parent.height;
                            text: (row.dir ? (row.expanded ? "v " : "> ") : "  ") + row.name;
                            color: row.dir ? c-text : c-muted;
                            font-size: font;
                            vertical-alignment: center;
                        }
                    }
                }
            }
            VerticalLayout {
                spacing: 0;
                Rectangle {
                    height: tab-height;
                    background: c-panel;
                    HorizontalLayout {
                        alignment: start;
                        for title[i] in tabs: Rectangle {
                            background: i == active-tab ? c-editor : (tt.has-hover ? c-hover : c-panel);
                            accessible-role: tab;
                            accessible-label: title;
                            tt := TouchArea { clicked => { tab-clicked(i); } }
                            HorizontalLayout {
                                padding-left: 10px;
                                padding-right: 10px;
                                Text {
                                    text: title;
                                    color: i == active-tab ? c-text : c-muted;
                                    font-size: font;
                                    vertical-alignment: center;
                                }
                            }
                        }
                    }
                }
                editor := Rectangle {
                    background: c-editor;
                    clip: true;
                    changed width => { resized(self.width, self.height); }
                    changed height => { resized(self.width, self.height); }
                    init => { resized(self.width, self.height); }
                    Image {
                        x: 0;
                        y: 0;
                        source: frame;
                        width: frame.width * 1px;
                        height: frame.height * 1px;
                        image-rendering: pixelated;
                    }
                    fs := FocusScope {
                        key-pressed(e) => {
                            return root.key(e.text, e.modifiers.control, e.modifiers.shift, e.modifiers.alt) ? accept : reject;
                        }
                        focus-changed-event => { focus-changed(self.has-focus); }
                        TouchArea {
                            pointer-event(e) => {
                                if (e.button == PointerEventButton.left && e.kind == PointerEventKind.down) {
                                    fs.focus();
                                    root.pointer(0, self.mouse-x, self.mouse-y);
                                }
                            }
                            moved => {
                                if (self.pressed) {
                                    root.pointer(1, self.mouse-x, self.mouse-y);
                                }
                            }
                            scroll-event(e) => {
                                root.scrolled(e.delta-x, e.delta-y);
                                return accept;
                            }
                        }
                    }
                }
                if show-panel: Rectangle {
                    height: panel-height;
                    background: c-panel;
                    VerticalLayout {
                        Text {
                            text: " Problems";
                            color: c-text;
                            font-size: font;
                            height: row-height;
                            vertical-alignment: center;
                        }
                        ListView {
                            for line in panel-rows: Text {
                                height: row-height;
                                text: " " + line;
                                color: c-muted;
                                font-size: font;
                                vertical-alignment: center;
                            }
                        }
                    }
                }
            }
        }
    }
}

struct State {
    session: Session,
    retained: Retained,
    tree: Tree,
    size: (f32, f32),
    focused: bool,
    caret_on: bool,
    last_press: Option<(Instant, u8)>,
}

fn color(rgb: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// Bring the image up to the session. A new image is made only when the
/// surface changed.
fn refresh(ui: &Slice, state: &mut State, force: bool) {
    let scale = ui.window().scale_factor();
    let (w, h) = ((state.size.0 * scale).floor().max(1.0) as u32, (state.size.1 * scale).floor().max(1.0) as u32);
    if !state.session.paint(w as f32, h as f32) {
        return;
    }
    let on = state.focused && state.caret_on;
    let damage = state.retained.update(&state.session.scene, &state.session.shared.atlas, w, h, on);
    if !damage.is_empty() || force {
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(state.retained.front(), w, h);
        ui.set_frame(slint::Image::from_rgba8(buffer));
    }
}

fn sync_tabs(ui: &Slice, state: &State) {
    let titles: Vec<SharedString> = (0..state.session.tabs.len()).map(|i| state.session.title(i).into()).collect();
    ui.set_tabs(ModelRc::new(VecModel::from(titles)));
    ui.set_active_tab(state.session.active.map_or(-1, |i| i as i32));
}

fn sync_tree(ui: &Slice, state: &mut State) {
    let rows: Vec<TreeRow> = state.tree.rows().iter().map(|r| TreeRow { name: r.name.as_str().into(), depth: r.depth as i32, dir: r.dir, expanded: r.expanded }).collect();
    ui.set_tree_rows(ModelRc::new(VecModel::from(rows)));
}

fn key_action(text: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
    let is = |k: Key| SharedString::from(k).as_str() == text;
    Some(if is(Key::LeftArrow) {
        Action::Move(if ctrl { Motion::WordLeft } else { Motion::Left }, shift)
    } else if is(Key::RightArrow) {
        Action::Move(if ctrl { Motion::WordRight } else { Motion::Right }, shift)
    } else if is(Key::UpArrow) {
        Action::Move(Motion::Up, shift)
    } else if is(Key::DownArrow) {
        Action::Move(Motion::Down, shift)
    } else if is(Key::Home) {
        Action::Move(if ctrl { Motion::DocStart } else { Motion::LineStart }, shift)
    } else if is(Key::End) {
        Action::Move(if ctrl { Motion::DocEnd } else { Motion::LineEnd }, shift)
    } else if is(Key::PageUp) {
        Action::Move(Motion::PageUp, shift)
    } else if is(Key::PageDown) {
        Action::Move(Motion::PageDown, shift)
    } else if is(Key::Return) {
        Action::Newline
    } else if is(Key::Backspace) {
        Action::Backspace
    } else if is(Key::Delete) {
        Action::Delete
    } else if is(Key::Tab) {
        Action::Tab
    } else if ctrl && shift && text.eq_ignore_ascii_case("z") {
        Action::Redo
    } else if ctrl && text == "z" {
        Action::Undo
    } else if ctrl && text == "a" {
        Action::SelectAll
    } else if !ctrl && !alt && !text.is_empty() && !text.chars().any(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c)) {
        Action::Text(text.to_owned())
    } else {
        return None;
    })
}

fn main() -> Result<(), slint::PlatformError> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut config = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--config" {
            config = it.next().map(PathBuf::from);
        } else {
            files.push(a.into());
        }
    }
    let ui = Slice::new()?;
    let t = DARK;
    ui.set_c_window(color(t.window));
    ui.set_c_panel(color(t.panel));
    ui.set_c_editor(color(t.editor));
    ui.set_c_text(color(t.text));
    ui.set_c_muted(color(t.muted));
    ui.set_c_hover(color(t.hover));
    ui.set_row_height(t.row_height);
    ui.set_font(t.font_size);
    ui.set_tree_width(t.tree_width);
    ui.set_panel_height(t.panel_height);
    ui.set_tab_height(t.tab_height);
    ui.set_indent(t.indent);

    let weak = ui.as_weak();
    let waker = weak.clone();
    let scale = ui.window().scale_factor();
    let mut session = Session::new(
        config,
        (14.0 * scale).round(),
        Box::new(move || {
            let _ = waker.upgrade_in_event_loop(|ui| ui.invoke_wake());
        }),
    );
    for f in &files {
        let _ = session.open(f);
    }
    session.activate(0);
    let root = files.first().and_then(|f| f.parent()).map_or_else(|| PathBuf::from("."), PathBuf::from);
    let band = session.shared.style.row_h as u32;
    let panel = Panel::new(10_000);
    let lines: Vec<SharedString> = panel.lines.iter().map(|l| l.as_str().into()).collect();
    ui.set_panel_rows(ModelRc::new(VecModel::from(lines)));
    let state = Rc::new(RefCell::new(State {
        session,
        retained: Retained::new(Order::Rgba, band),
        tree: Tree::new(&root),
        size: (800.0, 500.0),
        focused: false,
        caret_on: true,
        last_press: None,
    }));
    sync_tabs(&ui, &state.borrow());
    sync_tree(&ui, &mut state.borrow_mut());

    // One timer for the caret, running only while it blinks.
    let blink = Rc::new(slint::Timer::default());
    let arm = {
        let (blink, weak, state) = (blink.clone(), weak.clone(), state.clone());
        Rc::new(move || {
            let (weak, state, timer) = (weak.clone(), state.clone(), blink.clone());
            blink.start(slint::TimerMode::Repeated, Duration::from_millis(265), move || {
                let Some(ui) = weak.upgrade() else { return };
                let mut s = state.borrow_mut();
                let (on, blinking) = s.session.caret_phase(Instant::now());
                s.caret_on = on;
                if !blinking || !s.focused {
                    s.caret_on = true;
                    timer.stop();
                }
                refresh(&ui, &mut s, false);
            });
        })
    };

    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_wake(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if s.session.poll() {
                refresh(&ui, &mut s, false);
            }
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_resized(move |w, h| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.size = (w, h);
            refresh(&ui, &mut s, true);
        });
    }
    {
        let (weak, state, arm) = (weak.clone(), state.clone(), arm.clone());
        ui.on_focus_changed(move |focused| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.focused = focused;
            s.caret_on = true;
            s.session.last_input = Instant::now();
            refresh(&ui, &mut s, false);
            if focused {
                arm();
            }
        });
    }
    {
        let (weak, state, arm) = (weak.clone(), state.clone(), arm.clone());
        ui.on_key(move |text, ctrl, shift, alt| {
            let Some(ui) = weak.upgrade() else { return false };
            if ctrl && text == "b" {
                ui.set_show_tree(!ui.get_show_tree());
                return true;
            }
            if ctrl && text == "j" {
                ui.set_show_panel(!ui.get_show_panel());
                return true;
            }
            let Some(action) = key_action(text.as_str(), ctrl, shift, alt) else { return false };
            let mut s = state.borrow_mut();
            s.caret_on = true;
            s.session.act(action);
            refresh(&ui, &mut s, false);
            arm();
            true
        });
    }
    {
        let (weak, state, arm) = (weak.clone(), state.clone(), arm.clone());
        ui.on_pointer(move |kind, x, y| {
            let Some(ui) = weak.upgrade() else { return };
            let scale = ui.window().scale_factor();
            let mut s = state.borrow_mut();
            let (x, y) = (x * scale, y * scale);
            if kind == 0 {
                let now = Instant::now();
                let clicks = match s.last_press {
                    Some((t, n)) if now - t < Duration::from_millis(400) => n % 3 + 1,
                    _ => 1,
                };
                s.last_press = Some((now, clicks));
                s.session.act(Action::Press { x, y, extend: false, add: false, clicks });
            } else {
                s.session.act(Action::Drag { x, y });
            }
            s.caret_on = true;
            refresh(&ui, &mut s, false);
            arm();
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_scrolled(move |dx, dy| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.session.act(Action::Scroll { dx: -dx, dy: -dy });
            refresh(&ui, &mut s, false);
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_tree_clicked(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if let Some(file) = s.tree.activate(i as usize) {
                let _ = s.session.open(&file);
                sync_tabs(&ui, &s);
                refresh(&ui, &mut s, false);
            } else {
                sync_tree(&ui, &mut s);
            }
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_tab_clicked(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.session.activate(i as usize);
            sync_tabs(&ui, &s);
            refresh(&ui, &mut s, false);
        });
    }
    ui.invoke_focus_editor();
    let _ = ui.get_panel_rows().row_count();
    ui.run()
}
