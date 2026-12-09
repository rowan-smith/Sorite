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
use core_bridge::workbench::{self, Focus, Side, Workbench, MENUS};
use editor_view::raster::{Order, Retained};
use editor_view::{Action, Motion};
use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

slint::slint! {
    #[edition = "1.19"]
    import { ListView } from "std-widgets.slint";

    export struct MenuItem { label: string, shortcut: string }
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
        in property <bool> show-tree: true;
        in property <bool> show-panel: true;
        in property <bool> tree-right;
        in property <int> tree-cursor: -1;
        in-out property <length> tree-scroll;
        out property <length> tree-view-height;
        in property <color> c-selected;
        in property <color> c-border;
        in property <length> menu-height: 26px;
        in property <length> menu-title: 56px;
        in property <length> grip: 4px;
        in property <[string]> menu-titles;
        in property <int> menu-open: -1;
        in property <int> menu-at;
        in property <[MenuItem]> menu-items;
        in property <[string]> popup-items;
        in property <int> popup-selected;
        in property <length> popup-x;
        in property <length> popup-y;
        in property <length> popup-w;
        callback menu-clicked(int);
        callback item-clicked(int);
        callback popup-clicked(int);
        callback dragged(int, length, length);
        callback drag-ended();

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
        // The key receiver. Which region the keys are for is decided by
        // the shared workbench model, not by Slint's focus.
        fs := FocusScope {
            key-pressed(e) => {
                return root.key(e.text, e.modifiers.control, e.modifiers.shift, e.modifiers.alt) ? accept : reject;
            }
            focus-changed-event => { focus-changed(self.has-focus); }
        }
        Rectangle {
            x: 0; y: 0; width: parent.width; height: menu-height;
            background: c-window;
            for title[i] in menu-titles: Rectangle {
                x: i * menu-title; width: menu-title; height: parent.height;
                background: i == menu-open ? c-selected : (mt.has-hover ? c-hover : transparent);
                accessible-role: button;
                accessible-label: title;
                mt := TouchArea { clicked => { menu-clicked(i); } }
                Text { text: title; color: c-text; font-size: font; vertical-alignment: center; horizontal-alignment: center; }
            }
        }
        if show-tree: Rectangle {
            x: tree-right ? root.width - tree-width : 0;
            y: menu-height;
            width: tree-width;
            height: root.height - menu-height;
            background: c-panel;
            ListView {
                content-y <=> root.tree-scroll;
                changed visible-height => { root.tree-view-height = self.visible-height; }
                init => { root.tree-view-height = self.visible-height; }
                for row[i] in tree-rows: Rectangle {
                    height: row-height;
                    background: i == tree-cursor ? c-selected : (ta.has-hover ? c-hover : transparent);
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
        if show-tree: Rectangle {
            x: tree-right ? root.width - tree-width - grip : tree-width;
            y: menu-height;
            width: grip;
            height: root.height - menu-height;
            background: c-border;
            TouchArea {
                mouse-cursor: ew-resize;
                moved => { if (self.pressed) { root.dragged(0, parent.x + self.mouse-x, 0); } }
                pointer-event(e) => { if (e.kind == PointerEventKind.up) { root.drag-ended(); } }
            }
        }
        main := Rectangle {
            x: show-tree && !tree-right ? tree-width + grip : 0;
            y: menu-height;
            width: root.width - (show-tree ? tree-width + grip : 0);
            height: root.height - menu-height;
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
                if show-panel: Rectangle {
                    height: grip;
                    background: c-border;
                    TouchArea {
                        mouse-cursor: ns-resize;
                        moved => { if (self.pressed) { root.dragged(1, 0, self.absolute-position.y + self.mouse-y); } }
                        pointer-event(e) => { if (e.kind == PointerEventKind.up) { root.drag-ended(); } }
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
        // Overlays: declared last, so drawn above everything else.
        if menu-open >= 0: Rectangle {
            x: menu-open * menu-title;
            y: menu-height;
            width: 300px;
            height: menu-items.length * row-height + 4px;
            background: c-panel;
            border-color: c-border;
            border-width: 1px;
            border-radius: 4px;
            for item[i] in menu-items: Rectangle {
                x: 1px; y: 2px + i * row-height; width: parent.width - 2px; height: row-height;
                background: i == menu-at || mi.has-hover ? c-selected : transparent;
                accessible-role: button;
                accessible-label: item.label;
                mi := TouchArea { clicked => { item-clicked(i); } }
                Text { x: 10px; height: parent.height; text: item.label; color: c-text; font-size: font; vertical-alignment: center; }
                Text { x: 0; width: parent.width - 10px; height: parent.height; text: item.shortcut; color: c-muted; font-size: font; vertical-alignment: center; horizontal-alignment: right; }
            }
        }
        if popup-items.length > 0: Rectangle {
            x: popup-x;
            y: popup-y;
            width: popup-w;
            height: popup-items.length * row-height + 4px;
            background: c-panel;
            border-color: c-border;
            border-width: 1px;
            border-radius: 4px;
            for item[i] in popup-items: Rectangle {
                x: 1px; y: 2px + i * row-height; width: parent.width - 2px; height: row-height;
                background: i == popup-selected ? c-selected : transparent;
                accessible-role: list-item;
                accessible-label: item;
                pi := TouchArea { clicked => { popup-clicked(i); } }
                Text { x: 8px; height: parent.height; text: item; color: c-text; font-size: font; font-family: "monospace"; vertical-alignment: center; }
            }
        }
    }
}

struct State {
    session: Session,
    retained: Retained,
    tree: Tree,
    wb: Workbench,
    popup_first: usize,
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
    let on = state.focused && state.caret_on && state.wb.focus == Focus::Editor && state.wb.menu.is_none();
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

/// Copy the workbench model into the window's properties.
fn sync_wb(ui: &Slice, state: &mut State) {
    let t = DARK;
    let wb = &state.wb;
    ui.set_show_tree(wb.tree_visible());
    ui.set_tree_right(wb.tree_side() == Side::Right);
    ui.set_tree_width(wb.tree_width());
    ui.set_show_panel(wb.panel_visible());
    ui.set_panel_height(wb.panel_height());
    ui.set_tree_cursor(if wb.focus == Focus::Tree { wb.tree_cursor as i32 } else { -1 });
    ui.set_menu_open(wb.menu.map_or(-1, |m| m.0 as i32));
    ui.set_menu_at(wb.menu.map_or(0, |m| m.1 as i32));
    if let Some((m, _)) = wb.menu {
        let items: Vec<MenuItem> = MENUS[m].items.iter().map(|i| MenuItem { label: i.label.into(), shortcut: i.shortcut.into() }).collect();
        ui.set_menu_items(ModelRc::new(VecModel::from(items)));
    }
    // The highlighted tree row stays in view.
    if wb.focus == Focus::Tree {
        let (y, top, height) = (wb.tree_cursor as f32 * t.row_height, -ui.get_tree_scroll(), ui.get_tree_view_height());
        if y < top {
            ui.set_tree_scroll(-y);
        } else if y + t.row_height > top + height {
            ui.set_tree_scroll(-(y + t.row_height - height));
        }
    }
    let scale = ui.window().scale_factor();
    let caret = state.session.caret_rect().map(|(x, y, w, h)| (x / scale, y / scale, w / scale, h / scale));
    let wb = &state.wb;
    match (caret.and_then(|c| wb.popup_rect(c, state.size, t.row_height)), &wb.popup) {
        (Some((x, y, w, _)), Some(popup)) => {
            let first = popup.selected.saturating_sub(7);
            state.popup_first = first;
            let items: Vec<SharedString> = popup.items.iter().skip(first).take(8).map(|i| i.as_str().into()).collect();
            ui.set_popup_items(ModelRc::new(VecModel::from(items)));
            ui.set_popup_selected((popup.selected - first) as i32);
            let left = if wb.tree_visible() && wb.tree_side() == Side::Left { wb.tree_width() + 4.0 } else { 0.0 };
            ui.set_popup_x(left + x);
            ui.set_popup_y(26.0 + t.tab_height + y);
            ui.set_popup_w(w);
        }
        _ => ui.set_popup_items(ModelRc::default()),
    }
}

fn wb_key(text: &str) -> Option<workbench::Key> {
    let is = |k: Key| SharedString::from(k).as_str() == text;
    Some(if is(Key::LeftArrow) {
        workbench::Key::Left
    } else if is(Key::RightArrow) {
        workbench::Key::Right
    } else if is(Key::UpArrow) {
        workbench::Key::Up
    } else if is(Key::DownArrow) {
        workbench::Key::Down
    } else if is(Key::Return) {
        workbench::Key::Enter
    } else if is(Key::Escape) {
        workbench::Key::Escape
    } else if is(Key::F6) {
        workbench::Key::F6
    } else if is(Key::F10) {
        workbench::Key::F10
    } else if is(Key::Tab) {
        workbench::Key::Tab
    } else if text == " " {
        workbench::Key::Space
    } else {
        let c = text.chars().next().filter(|c| !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(c))?;
        workbench::Key::Char(c.to_ascii_lowercase())
    })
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
    ui.set_c_selected(color(t.selected));
    ui.set_c_border(color(t.border));
    ui.set_menu_titles(ModelRc::new(VecModel::from(MENUS.iter().map(|m| SharedString::from(m.title)).collect::<Vec<_>>())));
    ui.set_tab_height(t.tab_height);
    ui.set_indent(t.indent);

    let weak = ui.as_weak();
    let waker = weak.clone();
    let scale = ui.window().scale_factor();
    let config_dir = config.clone().unwrap_or_else(|| std::env::temp_dir().join("sorite-slice-config"));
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
        wb: Workbench::load(&config_dir, &root),
        popup_first: 0,
        size: (800.0, 500.0),
        focused: false,
        caret_on: true,
        last_press: None,
    }));
    sync_tabs(&ui, &state.borrow());
    sync_tree(&ui, &mut state.borrow_mut());
    sync_wb(&ui, &mut state.borrow_mut());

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
            let mut guard = state.borrow_mut();
            let s = &mut *guard;
            let k = wb_key(text.as_str());
            let was_menu = s.wb.menu.is_some();
            let mut used = false;
            if let Some(k) = k {
                match workbench::press(&mut s.wb, &mut s.session, k, ctrl, shift) {
                    Some(true) => {
                        let _ = slint::quit_event_loop();
                        return true;
                    }
                    Some(false) => used = true,
                    None => {}
                }
            }
            if !used && !was_menu {
                match s.wb.focus {
                    Focus::Editor => {
                        if let Some(action) = key_action(text.as_str(), ctrl, shift, alt) {
                            s.session.act(action);
                            used = true;
                        }
                    }
                    Focus::Tree => {
                        let rows = s.tree.rows().len();
                        used = true;
                        match k {
                            Some(workbench::Key::Up) => s.wb.tree_cursor = s.wb.tree_cursor.saturating_sub(1),
                            Some(workbench::Key::Down) => s.wb.tree_cursor = (s.wb.tree_cursor + 1).min(rows.saturating_sub(1)),
                            Some(workbench::Key::Enter | workbench::Key::Space) => {
                                if let Some(file) = s.tree.activate(s.wb.tree_cursor) {
                                    let _ = s.session.open(&file);
                                    s.wb.focus = Focus::Editor;
                                } else {
                                    sync_tree(&ui, s);
                                }
                            }
                            _ => used = false,
                        }
                    }
                    Focus::Panel => {}
                }
            }
            if !used && !was_menu {
                return false;
            }
            s.caret_on = true;
            sync_tabs(&ui, s);
            refresh(&ui, s, false);
            sync_wb(&ui, s);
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
                s.wb.focus = Focus::Editor;
                s.wb.popup = None;
                s.wb.menu = None;
                s.session.act(Action::Press { x, y, extend: false, add: false, clicks });
            } else {
                s.session.act(Action::Drag { x, y });
            }
            s.caret_on = true;
            refresh(&ui, &mut s, false);
            sync_wb(&ui, &mut s);
            arm();
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_menu_clicked(move |m| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            s.wb.click_menu(m as usize);
            sync_wb(&ui, &mut s);
            ui.invoke_focus_editor();
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_item_clicked(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let mut guard = state.borrow_mut();
            let s = &mut *guard;
            let Some((m, _)) = s.wb.menu else { return };
            if workbench::run(&mut s.wb, &mut s.session, MENUS[m].items[i as usize].command) {
                let _ = slint::quit_event_loop();
            }
            sync_tabs(&ui, s);
            refresh(&ui, s, false);
            sync_wb(&ui, s);
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_popup_clicked(move |i| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            let first = s.popup_first;
            if let Some(popup) = s.wb.popup.take() {
                s.session.act(Action::Text(popup.items[first + i as usize][popup.typed..].to_owned()));
            }
            refresh(&ui, &mut s, false);
            sync_wb(&ui, &mut s);
        });
    }
    {
        let (weak, state) = (weak.clone(), state.clone());
        ui.on_dragged(move |which, x, y| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            let size = ui.window().size().to_logical(ui.window().scale_factor());
            if which == 0 {
                let w = if s.wb.tree_side() == Side::Left { x } else { size.width - x };
                s.wb.set_tree_width(w);
            } else {
                s.wb.set_panel_height(size.height - y);
            }
            sync_wb(&ui, &mut s);
        });
    }
    {
        let state = state.clone();
        // Stored once, when the drag ends.
        ui.on_drag_ended(move || state.borrow_mut().wb.save());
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
            s.wb.focus = Focus::Tree;
            s.wb.tree_cursor = i as usize;
            sync_wb(&ui, &mut s);
            ui.invoke_focus_editor();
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
