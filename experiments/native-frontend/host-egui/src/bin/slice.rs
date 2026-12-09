//! Stage C1: the comparison slice in egui. A file tree, tabs, a docked
//! bottom panel, theme tokens and the editor view, on the shared session.
//! The same slice exists for Iced and Slint; the model is in `core-bridge`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use core_bridge::session::Session;
use core_bridge::slice::{Panel, Tokens, Tree, DARK};
use core_bridge::workbench::{self, Focus, Side, Workbench, MENUS};
use editor_view::{Action, Motion};
use eframe::egui::{self, Color32, Event, Key, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};

struct Slice {
    session: Session,
    tree: Tree,
    panel: Panel,
    tokens: Tokens,
    wb: Workbench,
    layout_dirty: bool,
    quit: bool,
    atlas: Option<(TextureHandle, u64)>,
    last_press: Option<(Instant, u8)>,
    frames: u64,
    reveal_tree: bool,
}

fn c(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

impl Slice {
    fn tree_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        let rows = self.tree.rows().len();
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, t.row_height, rows, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for i in range {
                let row = self.tree.rows()[i].clone();
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), t.row_height), Sense::click());
                if self.wb.focus == Focus::Tree && self.wb.tree_cursor == i {
                    ui.painter().rect_filled(rect, 0.0, c(t.selected));
                    if self.reveal_tree {
                        ui.scroll_to_rect(rect, None);
                    }
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, c(t.hover));
                }
                let mark = if row.dir { if row.expanded { "v " } else { "> " } } else { "  " };
                ui.painter().text(
                    Pos2::new(rect.min.x + 8.0 + row.depth as f32 * t.indent, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{mark}{}", row.name),
                    egui::FontId::proportional(t.font_size),
                    c(if row.dir { t.text } else { t.muted }),
                );
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &row.name));
                if response.clicked() {
                    clicked = Some(i);
                    self.wb.focus = Focus::Tree;
                    self.wb.tree_cursor = i;
                }
            }
        });
        self.reveal_tree = false;
        if let Some(i) = clicked
            && let Some(file) = self.tree.activate(i)
        {
            let _ = self.session.open(&file);
        }
    }

    fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut close = None;
            for i in 0..self.session.tabs.len() {
                let active = self.session.active == Some(i);
                let text = egui::RichText::new(self.session.title(i)).size(t.font_size).color(c(if active { t.text } else { t.muted }));
                let button = egui::Button::new(text).fill(c(if active { t.editor } else { t.panel })).min_size(Vec2::new(0.0, t.tab_height));
                let r = ui.add(button);
                if r.clicked() {
                    self.session.activate(i);
                }
                if r.middle_clicked() {
                    close = Some(i);
                }
            }
            if let Some(i) = close {
                self.session.close(i);
            }
        });
    }

    fn panel_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        ui.label(egui::RichText::new("Problems").size(t.font_size).color(c(t.text)));
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, t.row_height, self.panel.lines.len(), |ui, range| {
            for i in range {
                ui.label(egui::RichText::new(self.panel.line(i)).size(t.font_size).color(c(t.muted)));
            }
        });
    }

    /// Keys go to the workbench first; what it uses never reaches a region.
    fn keys(&mut self, ctx: &egui::Context) {
        let mut events = ctx.input(|i| i.events.clone());
        events.retain(|e| {
            let Event::Key { key, pressed: true, modifiers: m, .. } = e else { return true };
            let k = match key {
                Key::ArrowLeft => workbench::Key::Left,
                Key::ArrowRight => workbench::Key::Right,
                Key::ArrowUp => workbench::Key::Up,
                Key::ArrowDown => workbench::Key::Down,
                Key::Enter => workbench::Key::Enter,
                Key::Escape => workbench::Key::Escape,
                Key::F6 => workbench::Key::F6,
                Key::F10 => workbench::Key::F10,
                Key::Tab => workbench::Key::Tab,
                Key::Space => workbench::Key::Space,
                other => match other.name().chars().next() {
                    Some(ch) if other.name().len() == 1 => workbench::Key::Char(ch.to_ascii_lowercase()),
                    _ => return true,
                },
            };
            match workbench::press(&mut self.wb, &mut self.session, k, m.command, m.shift) {
                Some(quit) => {
                    self.quit |= quit;
                    false
                }
                None if self.wb.focus == Focus::Tree => {
                    let rows = self.tree.rows().len();
                    match k {
                        workbench::Key::Up => self.wb.tree_cursor = self.wb.tree_cursor.saturating_sub(1),
                        workbench::Key::Down => self.wb.tree_cursor = (self.wb.tree_cursor + 1).min(rows.saturating_sub(1)),
                        workbench::Key::Enter | workbench::Key::Space => {
                            if let Some(file) = self.tree.activate(self.wb.tree_cursor) {
                                let _ = self.session.open(&file);
                                self.wb.focus = Focus::Editor;
                            }
                        }
                        _ => return true,
                    }
                    self.reveal_tree = true;
                    false
                }
                None => true,
            }
        });
        // Text typed while a menu is open or another region has focus is
        // not for the editor.
        if self.wb.menu.is_some() || self.wb.focus != Focus::Editor {
            events.retain(|e| !matches!(e, Event::Text(_)));
        }
        ctx.input_mut(|i| i.events = events);
    }

    fn menu_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens;
        let mut run = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (m, menu) in MENUS.iter().enumerate() {
                let open = self.wb.menu.is_some_and(|o| o.0 == m);
                let text = egui::RichText::new(menu.title).size(t.font_size).color(c(t.text));
                let r = ui.add(egui::Button::new(text).fill(c(if open { t.selected } else { t.window })));
                if r.clicked() {
                    self.wb.click_menu(m);
                }
                let Some((_, at)) = self.wb.menu.filter(|o| o.0 == m) else { continue };
                egui::Area::new(egui::Id::unique("menu-items")).order(egui::Order::Foreground).fixed_pos(r.rect.left_bottom()).show(ui.ctx(), |ui| {
                    let size = Vec2::new(300.0, menu.items.len() as f32 * t.row_height + 4.0);
                    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_filled(area, 4.0, c(t.panel));
                    ui.painter().rect_stroke(area, 4.0, egui::Stroke::new(1.0, c(t.border)), egui::StrokeKind::Inside);
                    for (n, item) in menu.items.iter().enumerate() {
                        let row = Rect::from_min_size(area.min + Vec2::new(1.0, 2.0 + n as f32 * t.row_height), Vec2::new(size.x - 2.0, t.row_height));
                        let resp = ui.interact(row, ui.scope_id().with(n), Sense::click());
                        if n == at || resp.hovered() {
                            ui.painter().rect_filled(row, 0.0, c(t.selected));
                        }
                        let font = egui::FontId::proportional(t.font_size);
                        ui.painter().text(row.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, item.label, font.clone(), c(t.text));
                        ui.painter().text(row.right_center() - Vec2::new(10.0, 0.0), egui::Align2::RIGHT_CENTER, item.shortcut, font, c(t.muted));
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, item.label));
                        if resp.clicked() {
                            run = Some(item.command);
                        }
                    }
                });
            }
        });
        if let Some(command) = run {
            self.quit |= workbench::run(&mut self.wb, &mut self.session, command);
        }
    }

    fn upload_atlas(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let atlas = &mut self.session.shared.atlas;
        let size = [atlas.width as usize, atlas.height as usize];
        match &mut self.atlas {
            Some((tex, generation)) if *generation == atlas.generation => {
                if let Some((y0, y1)) = atlas.dirty.take() {
                    let rows = &atlas.pixels[(y0 * atlas.width * 4) as usize..(y1 * atlas.width * 4) as usize];
                    tex.set_partial([0, y0 as usize], egui::ColorImage::from_rgba_premultiplied([size[0], (y1 - y0) as usize], rows), TextureOptions::NEAREST);
                }
            }
            _ => {
                let tex = ctx.load_texture("editor-glyphs", egui::ColorImage::from_rgba_premultiplied(size, &atlas.pixels), TextureOptions::NEAREST);
                atlas.dirty = None;
                self.atlas = Some((tex, atlas.generation));
            }
        }
        self.atlas.as_ref().expect("uploaded").0.id()
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.interact(rect, ui.scope_id().with("editor"), Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let origin = Pos2::new((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
        let size = Vec2::new((rect.width() * ppp).floor(), (rect.height() * ppp).floor());
        if response.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
            self.wb.focus = Focus::Editor;
            self.wb.popup = None;
        }
        if self.wb.focus == Focus::Editor {
            response.request_focus();
        } else {
            response.surrender_focus();
        }
        let focused = self.wb.focus == Focus::Editor && self.wb.menu.is_none() && ui.input(|i| i.focused);
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        }
        let mut actions = Vec::new();
        if focused {
            ui.input(|i| {
                for event in &i.events {
                    match event {
                        Event::Text(t) => actions.push(Action::Text(t.clone())),
                        Event::Paste(t) => actions.push(Action::Paste(t.clone())),
                        Event::Ime(egui::ImeEvent::Preedit { text, .. }) => actions.push(Action::Preedit(text.clone())),
                        Event::Ime(egui::ImeEvent::Commit(t)) => actions.push(Action::Commit(t.clone())),
                        Event::Key { key, pressed: true, modifiers: m, .. } => {
                            let word = m.command;
                            actions.extend(match key {
                                Key::ArrowLeft => Some(Action::Move(if word { Motion::WordLeft } else { Motion::Left }, m.shift)),
                                Key::ArrowRight => Some(Action::Move(if word { Motion::WordRight } else { Motion::Right }, m.shift)),
                                Key::ArrowUp => Some(Action::Move(Motion::Up, m.shift)),
                                Key::ArrowDown => Some(Action::Move(Motion::Down, m.shift)),
                                Key::Home => Some(Action::Move(if m.command { Motion::DocStart } else { Motion::LineStart }, m.shift)),
                                Key::End => Some(Action::Move(if m.command { Motion::DocEnd } else { Motion::LineEnd }, m.shift)),
                                Key::PageUp => Some(Action::Move(Motion::PageUp, m.shift)),
                                Key::PageDown => Some(Action::Move(Motion::PageDown, m.shift)),
                                Key::Enter => Some(Action::Newline),
                                Key::Backspace => Some(Action::Backspace),
                                Key::Delete => Some(Action::Delete),
                                Key::Tab => Some(Action::Tab),
                                Key::Z if m.command && m.shift => Some(Action::Redo),
                                Key::Z if m.command => Some(Action::Undo),
                                Key::A if m.command => Some(Action::SelectAll),
                                _ => None,
                            });
                        }
                        _ => {}
                    }
                }
            });
        }
        let (pressed, pointer, mods, scroll) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos(), i.modifiers, i.smooth_scroll_delta));
        if let Some(p) = pointer {
            let (x, y) = (p.x * ppp - origin.x, p.y * ppp - origin.y);
            if pressed && response.contains_pointer() {
                let clicks = match self.last_press {
                    Some((t, n)) if t.elapsed() < Duration::from_millis(400) => n % 3 + 1,
                    _ => 1,
                };
                self.last_press = Some((Instant::now(), clicks));
                actions.push(Action::Press { x, y, extend: mods.shift, add: mods.alt, clicks });
            } else if response.dragged() {
                actions.push(Action::Drag { x, y });
            }
        }
        if response.contains_pointer() && scroll != Vec2::ZERO {
            actions.push(Action::Scroll { dx: -scroll.x * ppp, dy: -scroll.y * ppp });
        }
        // The session needs the size before the first action.
        self.session.paint(size.x, size.y);
        for a in actions {
            self.session.act(a);
        }
        if !self.session.paint(size.x, size.y) {
            ui.painter().rect_filled(rect, 0.0, c(self.tokens.editor));
            return;
        }
        let texture = self.upload_atlas(&ctx);
        let atlas = &self.session.shared.atlas;
        let (aw, ah) = (atlas.width as f32, atlas.height as f32);
        let (wu, wv) = atlas.white();
        let white = Pos2::new(wu / aw, wv / ah);
        let scene = &self.session.scene;
        let mut mesh = egui::Mesh::with_texture(texture);
        let at = |x: f32, y: f32| Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp);
        let rgba = |c: [u8; 4]| Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]);
        let solid = |mesh: &mut egui::Mesh, r: &editor_view::Rect| {
            mesh.add_rect_with_uv(Rect::from_min_max(at(r.x, r.y), at(r.x + r.w, r.y + r.h)), Rect::from_min_max(white, white), rgba(r.color));
        };
        for r in &scene.below {
            solid(&mut mesh, r);
        }
        for g in &scene.glyphs {
            let uv = Rect::from_min_max(Pos2::new(g.u / aw, g.v / ah), Pos2::new((g.u + g.w) / aw, (g.v + g.h) / ah));
            mesh.add_rect_with_uv(Rect::from_min_max(at(g.x, g.y), at(g.x + g.w, g.y + g.h)), uv, rgba(g.color));
        }
        for r in &scene.above {
            solid(&mut mesh, r);
        }
        if focused {
            let (on, blinking) = self.session.caret_phase(Instant::now());
            if on {
                for r in &scene.carets {
                    solid(&mut mesh, r);
                }
            }
            if blinking {
                let since = self.session.last_input.elapsed();
                ctx.request_repaint_after(Duration::from_millis((530 - (since.as_millis() % 530) as u64).max(1)));
            } else if !on {
                ctx.request_repaint();
            }
        }
        ui.painter_at(rect).add(egui::Shape::mesh(mesh));
        if focused && let Some((x, y, w, h)) = self.session.caret_rect() {
            let cursor_rect = Rect::from_min_size(at(x, y), Vec2::new(w / ppp, h / ppp));
            ctx.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: Default::default(), rect, cursor_rect, should_interrupt_composition: false }));
            let t = self.tokens;
            if let Some((px, py, pw, ph)) = self.wb.popup_rect((x / ppp, y / ppp, w / ppp, h / ppp), (rect.width(), rect.height()), t.row_height)
                && let Some(popup) = self.wb.popup.clone()
            {
                let area = Rect::from_min_size(rect.min + Vec2::new(px, py), Vec2::new(pw, ph));
                let mut pick = None;
                egui::Area::new(egui::Id::unique("completions")).order(egui::Order::Foreground).fixed_pos(area.min).show(&ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(area.size(), Sense::hover());
                    ui.painter().rect_filled(r, 4.0, c(t.panel));
                    ui.painter().rect_stroke(r, 4.0, egui::Stroke::new(1.0, c(t.border)), egui::StrokeKind::Inside);
                    let first = popup.selected.saturating_sub(7);
                    for (n, item) in popup.items.iter().enumerate().skip(first).take(8) {
                        let row = Rect::from_min_size(r.min + Vec2::new(1.0, 2.0 + (n - first) as f32 * t.row_height), Vec2::new(pw - 2.0, t.row_height));
                        let resp = ui.interact(row, ui.scope_id().with(n), Sense::click());
                        if n == popup.selected {
                            ui.painter().rect_filled(row, 0.0, c(t.selected));
                        }
                        ui.painter().text(row.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, item, egui::FontId::monospace(t.font_size), c(t.text));
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, n == popup.selected, item));
                        if resp.clicked() {
                            pick = Some(item[popup.typed..].to_owned());
                        }
                    }
                });
                if let Some(text) = pick {
                    self.wb.popup = None;
                    self.session.act(Action::Text(text));
                }
            }
        }
    }
}

impl eframe::App for Slice {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        self.session.poll();
        if let Some(at) = self.session.ide.next_wakeup() {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        self.keys(&ctx);
        if self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let t = self.tokens;
        let frame = |fill: [u8; 3]| egui::Frame::NONE.fill(c(fill));
        egui::Panel::top("menu").frame(frame(t.window)).show(ui, |ui| self.menu_ui(ui));
        if self.wb.tree_visible() {
            let side = self.wb.tree_side();
            let panel = match side {
                Side::Left => egui::Panel::left("tree-left"),
                Side::Right => egui::Panel::right("tree-right"),
            };
            let shown = panel.default_size(self.wb.tree_width()).frame(frame(t.panel)).show(ui, |ui| self.tree_ui(ui));
            let width = shown.response.rect.width();
            if (width - self.wb.tree_width()).abs() >= 1.0 {
                self.wb.set_tree_width(width);
                self.layout_dirty = true;
            }
        }
        if self.wb.panel_visible() {
            let shown = egui::Panel::bottom("panel").default_size(self.wb.panel_height()).frame(frame(t.panel)).show(ui, |ui| self.panel_ui(ui));
            let height = shown.response.rect.height();
            if (height - self.wb.panel_height()).abs() >= 1.0 {
                self.wb.set_panel_height(height);
                self.layout_dirty = true;
            }
        }
        // A splitter drag is stored once, when the button is released.
        if self.layout_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.layout_dirty = false;
            self.wb.save();
        }
        egui::Panel::top("tabs").frame(frame(t.panel)).show(ui, |ui| self.tabs_ui(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.editor_ui(ui));
    }
}

fn ide_core_config() -> PathBuf {
    std::env::temp_dir().join("sorite-slice-config")
}

fn main() -> eframe::Result {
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Sorite slice (egui)").with_inner_size([1280.0, 800.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Sorite slice (egui)",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let ppp = ctx.pixels_per_point();
            let mut session = Session::new(config.clone(), (14.0 * ppp).round(), Box::new(move || ctx.request_repaint()));
            for f in &files {
                let _ = session.open(f);
            }
            session.activate(0);
            let config_dir = config.clone().unwrap_or_else(|| ide_core_config());
            let root = files.first().and_then(|f| f.parent()).map_or_else(|| PathBuf::from("."), PathBuf::from);
            let wb = Workbench::load(&config_dir, &root);
            Ok(Box::new(Slice {
                session,
                tree: Tree::new(&root),
                panel: Panel::new(10_000),
                tokens: DARK,
                wb,
                layout_dirty: false,
                quit: false,
                atlas: None,
                last_press: None,
                frames: 0,
                reveal_tree: false,
            }))
        }),
    )
}
