//! The Terminal tool window (NF-016): the core's terminal screens drawn by
//! the editor view, in tabs. State and decisions live in
//! `ide_workbench::model::terminal` (which keys go to the program, how many
//! cells fit, the text of a selection, links); this file draws the model
//! and forwards input.

use std::collections::HashMap;

use eframe::egui::{self, Event, Key, Pos2, Rect, Sense, Vec2};
use ide_core::Ide;
use ide_editor_view::{A11yLimits, Action as ViewAction, Pos, Sel, View};
use ide_workbench::model::terminal::{
    Ansi, KeyPress, LinkTarget, Tab, Terminals, byte_of_col, fit_cells, links, route, text_between,
};
use ide_workbench::term::{ScreenSnapshot, TermKey, TermSource, TerminalId, key_bytes};

use crate::components::{self, ToolItem};
use crate::editor_host::Host;
use crate::present::{TERMINAL_SLOT, Target};
use ide_workbench::model::icons::Icon;

/// What the window asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    New,
    Close(TerminalId),
    /// Ctrl+click (Cmd+click on macOS) on a file link (web links open
    /// in the browser directly).
    Open(TerminalId, LinkTarget),
}

/// The view of one terminal: kept while the terminal lives, so its
/// selection and layout survive switching tabs.
#[derive(Default)]
struct Screen {
    view: View,
    /// An input method is composing in this terminal.
    composing: bool,
}

/// The window's state. The model's [`Terminals`] owns which terminal is
/// shown; this keeps the views.
#[derive(Default)]
pub struct TerminalUi {
    pub model: Terminals,
    /// The terminal had keyboard focus last frame (app shortcuts that are
    /// plain Ctrl+letter then go to the terminal).
    pub focused: bool,
    screens: HashMap<TerminalId, Screen>,
    /// Frames drawn, for the hidden-view assertion.
    pub frames: u64,
}

impl std::fmt::Debug for TerminalUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalUi")
            .field("active", &self.model.active)
            .field("focused", &self.focused)
            .field("screens", &self.screens.len())
            .finish()
    }
}

pub fn show(
    ui: &mut egui::Ui,
    ide: &Ide,
    host: &mut Host,
    state: &mut TerminalUi,
    font_size: f32,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let tabs = state.model.tabs(ide);
    state
        .screens
        .retain(|id, _| tabs.iter().any(|t| t.id == *id));
    header(ui, &tabs, state, &mut actions);
    if let Some(error) = &state.model.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    let Some(id) = state.model.active else {
        state.focused = false;
        ui.weak("No terminal. Press + to open your shell in this folder.");
        return actions;
    };
    let Some(term) = ide.terminal(id) else {
        return actions;
    };
    state.frames += 1;
    let name = tabs
        .iter()
        .find(|t| t.id == id)
        .map_or_else(|| "terminal".to_owned(), Tab::title);

    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let theme = ide_workbench::model::tokens::editor_theme(ide.theme());
    let palette = crate::style::tokens(&ctx).palette;
    let ansi = Ansi::of(&palette, theme.foreground.0, theme.background.0);
    let shared = host.prepare(ppp, font_size, &theme);
    let (cell_w, cell_h) = (shared.char_w, shared.style.row_h);

    let footer = term.exit().map(|exit| {
        format!(
            "{} (exit code {})",
            if exit.killed { "Closed" } else { "Exited" },
            exit.code
        )
    });
    let mut available = ui.available_size();
    if footer.is_some() {
        available.y -= ui.spacing().interact_size.y;
    }
    let (rect, response) = ui.allocate_exact_size(available, Sense::click_and_drag());
    let widget_id = response.id;
    let origin = Pos2::new((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
    let size = Vec2::new((rect.width() * ppp).floor(), (rect.height() * ppp).floor());
    let to_view = |p: Pos2| (p.x * ppp - origin.x, p.y * ppp - origin.y);

    // Fit the terminal to the window (the core ignores an unchanged size).
    let (rows, cols) = fit_cells(size.x, size.y, cell_w, cell_h);
    term.resize(rows, cols);
    let snapshot = term.snapshot();
    let version = term.version();

    let screen = state.screens.entry(id).or_insert_with(|| {
        let mut view = View::new();
        view.set_line_numbers(false);
        view.set_current_line(false);
        view.set_mark_columns(0);
        view.set_sticky(false);
        view.set_wrap(false);
        Screen {
            view,
            composing: false,
        }
    });
    screen.view.set_size(size.x, size.y);
    let (cursor_byte, pad) = cursor_place(&snapshot);
    let src = TermSource {
        screen: &snapshot,
        version: version ^ ((pad as u64) << 48),
        ansi: Some(&ansi),
        pad: (pad > 0).then_some((snapshot.cursor.0.into(), pad)),
    };

    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    let has_focus = response.has_focus();
    state.focused = has_focus;

    // Pointer: select by dragging, open links with Ctrl+click.
    let modifiers = ui.input(|i| i.modifiers);
    if let Some(p) = response.interact_pointer_pos() {
        let (x, y) = to_view(p);
        let shared = host.shared.as_mut().expect("prepared");
        if response.drag_started() || response.clicked() {
            let link = (modifiers.command)
                .then(|| {
                    let pos = screen.view.pos_at(shared, &src, x, y)?;
                    let row = snapshot.rows.get(pos.line)?;
                    links(row)
                        .into_iter()
                        .find(|l| l.bytes.contains(&pos.byte))
                        .map(|l| l.target)
                })
                .flatten();
            if let Some(target) = link {
                if response.clicked() {
                    match target {
                        LinkTarget::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                        file => actions.push(Action::Open(id, file)),
                    }
                }
            } else {
                let clicks = if response.double_clicked() { 2 } else { 1 };
                screen.view.act(
                    shared,
                    &src,
                    ViewAction::Press {
                        x,
                        y,
                        extend: modifiers.shift,
                        add: false,
                        clicks,
                    },
                );
            }
        } else if response.dragged() {
            screen.view.act(shared, &src, ViewAction::Drag { x, y });
        }
    }
    if response.drag_stopped() {
        let shared = host.shared.as_mut().expect("prepared");
        screen
            .view
            .act(shared, &src, ViewAction::Release { copy: false });
    }
    if response.hovered() && modifiers.command {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Scrollback.
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() >= 1.0 {
            let lines = (scroll * ppp / cell_h).round() as isize;
            if lines != 0 {
                term.scroll(lines);
                ctx.request_repaint();
            }
        }
    }

    // The cursor is the view's caret while nothing is selected.
    let selection = selected(&screen.view);
    if selection.is_none() {
        let at = Pos::new(usize::from(snapshot.cursor.0), cursor_byte);
        screen.view.set_selections(vec![Sel::caret(at)]);
    }

    // Keys and text.
    let mut error = None;
    if has_focus {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                widget_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        let events = ui.input(|i| i.events.clone());
        let mut copied = false;
        for event in events {
            let bytes: Option<Vec<u8>> = match &event {
                Event::Text(text) if !screen.composing => Some(text.as_bytes().to_vec()),
                Event::Paste(text) => {
                    if let Err(e) = term.paste(&crate::clipboard::for_terminal(text)) {
                        error = Some(e.to_string());
                    }
                    None
                }
                // Copy with a selection copies; without one it is the
                // interrupt, as Ctrl+C is elsewhere in a terminal. (On
                // macOS the event comes from Cmd+C, and Ctrl+C arrives
                // as a key.)
                Event::Copy => match selection {
                    Some((a, b)) => {
                        if !copied {
                            ctx.copy_text(text_between(&snapshot, a, b));
                            copied = true;
                        }
                        clear_selection(&mut screen.view);
                        None
                    }
                    None if !cfg!(target_os = "macos") => Some(vec![3]),
                    None => None,
                },
                Event::Cut if !cfg!(target_os = "macos") => Some(vec![0x18]),
                Event::Ime(ime) => {
                    let shared = host.shared.as_mut().expect("prepared");
                    match ime {
                        egui::ImeEvent::Preedit { text, .. } => {
                            screen.composing = !text.is_empty();
                            screen
                                .view
                                .act(shared, &src, ViewAction::Preedit(text.clone()));
                            None
                        }
                        egui::ImeEvent::Commit(text) => {
                            screen.composing = false;
                            screen
                                .view
                                .act(shared, &src, ViewAction::Preedit(String::new()));
                            Some(text.as_bytes().to_vec())
                        }
                        _ => None,
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // Ctrl+Shift+C copies the selection (Linux and
                    // Windows terminals).
                    if *key == Key::C && modifiers.ctrl && modifiers.shift {
                        if let Some((a, b)) = selection
                            && !copied
                        {
                            ctx.copy_text(text_between(&snapshot, a, b));
                            copied = true;
                        }
                        None
                    } else if modifiers.command && matches!(key, Key::C | Key::X | Key::V) {
                        None
                    } else {
                        term_key(*key)
                            .and_then(|k| {
                                route(&KeyPress {
                                    key: k,
                                    ctrl: modifiers.ctrl,
                                    alt: modifiers.alt,
                                    shift: modifiers.shift,
                                    meta: modifiers.mac_cmd,
                                    composing: screen.composing,
                                })
                            })
                            .and_then(|k| {
                                key_bytes(
                                    k.key,
                                    k.ctrl,
                                    k.alt,
                                    k.shift,
                                    snapshot.application_cursor,
                                )
                            })
                    }
                }
                _ => None,
            };
            if let Some(bytes) = bytes {
                if snapshot.scrolled_back > 0 {
                    term.scroll(-(snapshot.scrolled_back as isize));
                }
                clear_selection(&mut screen.view);
                if let Err(e) = term.write(&bytes) {
                    error = Some(e.to_string());
                }
            }
        }
    }
    if has_focus {
        state.model.error = error;
    }

    // Draw.
    let painter = ui.painter_at(rect);
    let caret_on = has_focus && snapshot.cursor_visible && snapshot.scrolled_back == 0;
    host.draw(
        &painter,
        &mut screen.view,
        &src,
        Target {
            origin,
            size: [size.x as u32, size.y as u32],
            ppp,
            slot: TERMINAL_SLOT,
        },
        caret_on,
    );
    let shared = host.shared.as_mut().expect("prepared");
    if has_focus && let Some((x, y, w, h)) = screen.view.caret_rect(shared, &src) {
        let cursor_rect = Rect::from_min_size(
            Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp),
            Vec2::new(w / ppp, h / ppp),
        );
        ctx.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Terminal,
                rect,
                cursor_rect,
                should_interrupt_composition: false,
            });
        });
    }
    let label = format!("Terminal: {name}");
    let tree = ctx
        .accesskit_node_builder(widget_id, |_| ())
        .map(|()| screen.view.a11y_tree(shared, &src, &A11yLimits::default()));
    match &tree {
        Some(tree) => {
            crate::editor_host::publish_text(ui, widget_id, rect, origin, ppp, tree, &label);
        }
        None => {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, &label)
            });
        }
    }
    if let Some(footer) = footer {
        ui.weak(footer);
    }
    actions
}

/// The tab strip and the window's buttons (the dock's own header hides
/// the window).
fn header(ui: &mut egui::Ui, tabs: &[Tab], state: &mut TerminalUi, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        for tab in tabs {
            let r = ui.selectable_label(state.model.active == Some(tab.id), tab.title());
            if r.clicked() {
                state.model.active = Some(tab.id);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let items = [
                ToolItem {
                    icon: Icon::Close,
                    name: "Close Terminal",
                    shortcut: None,
                    priority: 1,
                    enabled: state.model.active.is_some(),
                },
                ToolItem {
                    icon: Icon::Plus,
                    name: "New Terminal",
                    shortcut: None,
                    priority: 2,
                    enabled: true,
                },
            ];
            match components::toolbar(ui, "terminal", &items) {
                Some(0) => actions.extend(state.model.active.map(Action::Close)),
                Some(1) => actions.push(Action::New),
                _ => {}
            }
        });
    });
}

/// The cursor's byte in its row, and the blank cells past the row's text
/// it stands after.
fn cursor_place(s: &ScreenSnapshot) -> (usize, usize) {
    let row = s
        .rows
        .get(usize::from(s.cursor.0))
        .map_or("", String::as_str);
    byte_of_col(row, s.cursor.1)
}

/// The selection, ordered, when it is not empty.
fn selected(view: &View) -> Option<((usize, usize), (usize, usize))> {
    let sel = view.selections().first()?;
    if sel.anchor == sel.head {
        return None;
    }
    let (a, b) = if sel.anchor <= sel.head {
        (sel.anchor, sel.head)
    } else {
        (sel.head, sel.anchor)
    };
    Some(((a.line, a.byte), (b.line, b.byte)))
}

fn clear_selection(view: &mut View) {
    if let Some(head) = view.selections().first().map(|s| s.head) {
        view.set_selections(vec![Sel::caret(head)]);
    }
}

fn term_key(key: Key) -> Option<TermKey> {
    Some(match key {
        Key::Enter => TermKey::Enter,
        Key::Backspace => TermKey::Backspace,
        Key::Tab => TermKey::Tab,
        Key::Escape => TermKey::Escape,
        Key::ArrowUp => TermKey::Up,
        Key::ArrowDown => TermKey::Down,
        Key::ArrowLeft => TermKey::Left,
        Key::ArrowRight => TermKey::Right,
        Key::Home => TermKey::Home,
        Key::End => TermKey::End,
        Key::PageUp => TermKey::PageUp,
        Key::PageDown => TermKey::PageDown,
        Key::Insert => TermKey::Insert,
        Key::Delete => TermKey::Delete,
        Key::F1 => TermKey::F(1),
        Key::F2 => TermKey::F(2),
        Key::F3 => TermKey::F(3),
        Key::F4 => TermKey::F(4),
        Key::F5 => TermKey::F(5),
        Key::F6 => TermKey::F(6),
        Key::F7 => TermKey::F(7),
        Key::F8 => TermKey::F(8),
        Key::F9 => TermKey::F(9),
        Key::F10 => TermKey::F(10),
        Key::F11 => TermKey::F(11),
        Key::F12 => TermKey::F(12),
        other => {
            let name = other.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => TermKey::Char(c),
                _ => match other {
                    Key::OpenBracket => TermKey::Char('['),
                    Key::CloseBracket => TermKey::Char(']'),
                    Key::Backslash => TermKey::Char('\\'),
                    Key::Slash => TermKey::Char('/'),
                    Key::Space => TermKey::Char(' '),
                    _ => return None,
                },
            }
        }
    })
}
