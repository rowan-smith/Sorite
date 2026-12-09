//! Stage C1: the comparison slice in egui. A file tree, tabs, a docked
//! bottom panel, theme tokens and the editor view, on the shared session.
//! The same slice exists for Iced and Slint; the model is in `core-bridge`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use core_bridge::session::Session;
use core_bridge::slice::{Panel, Tokens, Tree, DARK};
use editor_view::{Action, Motion};
use eframe::egui::{self, Color32, Event, Key, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};

struct Slice {
    session: Session,
    tree: Tree,
    panel: Panel,
    tokens: Tokens,
    show_tree: bool,
    show_panel: bool,
    atlas: Option<(TextureHandle, u64)>,
    last_press: Option<(Instant, u8)>,
    frames: u64,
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
                if response.hovered() {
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
                }
            }
        });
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
        if response.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) || self.frames < 2 {
            response.request_focus();
        }
        let focused = response.has_focus() && ui.input(|i| i.focused);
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
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::B)) {
            self.show_tree = !self.show_tree;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::J)) {
            self.show_panel = !self.show_panel;
        }
        let t = self.tokens;
        let frame = |fill: [u8; 3]| egui::Frame::NONE.fill(c(fill));
        if self.show_tree {
            egui::Panel::left("tree").default_size(t.tree_width).frame(frame(t.panel)).show(ui, |ui| self.tree_ui(ui));
        }
        if self.show_panel {
            egui::Panel::bottom("panel").default_size(t.panel_height).frame(frame(t.panel)).show(ui, |ui| self.panel_ui(ui));
        }
        egui::Panel::top("tabs").frame(frame(t.panel)).show(ui, |ui| self.tabs_ui(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.editor_ui(ui));
    }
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
            let mut session = Session::new(config, (14.0 * ppp).round(), Box::new(move || ctx.request_repaint()));
            for f in &files {
                let _ = session.open(f);
            }
            session.activate(0);
            let root = files.first().and_then(|f| f.parent()).map_or_else(|| PathBuf::from("."), PathBuf::from);
            Ok(Box::new(Slice {
                session,
                tree: Tree::new(&root),
                panel: Panel::new(10_000),
                tokens: DARK,
                show_tree: true,
                show_panel: true,
                atlas: None,
                last_press: None,
                frames: 0,
            }))
        }),
    )
}
