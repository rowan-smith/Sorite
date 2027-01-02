//! Changing a colour that a file writes (P4E-027): the popup that opens at
//! its sample, or with Change Colour… at the caret. What a colour is and
//! what changing it does is `ide_workbench::model::colours`.

use eframe::egui::{self, Color32, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::contracts::colour::Notation;
use ide_core::documents::DocumentId;
use ide_workbench::model::colours::{Change, ENOUGH, NOTATIONS, from_hsv, to_hsv};

use super::SoriteApp;
use crate::{components, style};

/// The open popup.
pub(crate) struct Popup {
    pub change: Change,
    /// What its text field holds.
    pub field: String,
    /// None until the editor has said where the caret is.
    pub at: Option<egui::Pos2>,
    /// Where the picker stands: hue, saturation, value.
    hsv: [f32; 3],
    /// The field has the focus once, when the popup opens.
    focused: bool,
}

fn shown([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a) // not a size: the file's own colour
}

fn name_of(colour: [u8; 4]) -> String {
    let [r, g, b, a] = colour;
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// A sample of a colour, half of it on white and half on black, so that
/// what is not opaque shows.
pub(super) fn sample(ui: &egui::Ui, rect: egui::Rect, colour: [u8; 4]) {
    let painter = ui.painter();
    let (left, right) = rect.split_left_right_at_fraction(0.5); // not a size: a half
    painter.rect_filled(left, 0.0, Color32::WHITE);
    painter.rect_filled(right, 0.0, Color32::BLACK);
    painter.rect_filled(rect, 0.0, shown(colour));
    let line = egui::Stroke::new(1.0, style::colors(ui.ctx()).muted);
    painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
}

/// Columns and rows of the field's mesh: between them colours are drawn
/// straight, which is close enough to see no edge.
const STEPS: u32 = 16;
/// How far one press of an arrow key moves in the picker.
const KEY_STEP: f32 = 0.02;

/// A part of the picker that the pointer or the arrow keys move: the
/// response, and the new place in it from 0 to 1 when it moved.
fn handle(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    at: egui::Vec2,
) -> (egui::Rect, egui::Response, Option<egui::Vec2>) {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let mut moved = r
        .interact_pointer_pos()
        .map(|p| (p - rect.min) / rect.size());
    if r.has_focus() {
        let keys = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, keys));
        let step = ui.input(|i| {
            let n = |key| i.num_presses(key) as f32;
            egui::vec2(
                n(Key::ArrowRight) - n(Key::ArrowLeft),
                n(Key::ArrowDown) - n(Key::ArrowUp),
            )
        });
        if step != egui::Vec2::ZERO {
            moved = Some(at + step * KEY_STEP);
        }
    }
    let moved = moved.map(|p| p.clamp(egui::Vec2::ZERO, egui::Vec2::splat(1.0)));
    (rect, r, moved)
}

/// Colours over `rect`, `colour` of the place from 0 to 1 in it.
fn gradient(
    ui: &egui::Ui,
    rect: egui::Rect,
    (columns, rows): (u32, u32),
    colour: impl Fn(f32, f32) -> [u8; 3],
) {
    let mut mesh = egui::Mesh::default();
    for row in 0..=rows {
        for column in 0..=columns {
            let (x, y) = (column as f32 / columns as f32, row as f32 / rows as f32);
            let [r, g, b] = colour(x, y);
            mesh.colored_vertex(rect.lerp_inside([x, y]), shown([r, g, b, 255]));
            if row < rows && column < columns {
                let (a, below) = (row * (columns + 1) + column, columns + 1);
                mesh.add_triangle(a, a + 1, a + below);
                mesh.add_triangle(a + 1, a + below, a + below + 1);
            }
        }
    }
    ui.painter().add(mesh);
}

/// The picker: a field of saturation and brightness, and a bar of hues.
fn picker(ui: &mut egui::Ui, hsv: &mut [f32; 3]) -> bool {
    let t = style::tokens(ui.ctx());
    let width = ui.available_width();
    let mut changed = false;
    let ring = |painter: &egui::Painter, at: egui::Pos2| {
        // White inside black: seen on every colour.
        let side = t.spacing.s;
        painter.circle_stroke(at, side, egui::Stroke::new(2.0, Color32::BLACK));
        painter.circle_stroke(at, side - 1.0, egui::Stroke::new(1.0, Color32::WHITE)); // not a size: inside the first
    };

    let size = egui::vec2(width, t.sizes.field * 0.5); // not a size: half a field's width
    let (rect, r, moved) = handle(ui, size, egui::vec2(hsv[1], 1.0 - hsv[2]));
    if let Some(p) = moved {
        (hsv[1], hsv[2]) = (p.x, 1.0 - p.y);
        changed = true;
    }
    let hue = hsv[0];
    gradient(ui, rect, (STEPS, STEPS), |x, y| from_hsv([hue, x, 1.0 - y]));
    ring(
        &ui.painter_at(rect),
        rect.lerp_inside([hsv[1], 1.0 - hsv[2]]),
    );
    components::focus_ring(ui, rect, &r);
    let (saturation, value) = (percent(hsv[1]), percent(hsv[2]));
    r.widget_info(|| {
        let name = format!("Saturation {saturation}%, brightness {value}%");
        WidgetInfo::labeled(Role::Slider, true, name)
    });

    ui.add_space(t.spacing.s);
    let size = egui::vec2(width, t.sizes.icon);
    let (rect, r, moved) = handle(ui, size, egui::vec2(hsv[0], 0.5)); // not a size: the middle
    if let Some(p) = moved {
        // The far end is red again, which is where the bar begins.
        hsv[0] = p.x.min(0.999); // not a size: just before the end
        changed = true;
    }
    gradient(ui, rect, (6, 1), |x, _| from_hsv([x, 1.0, 1.0]));
    ring(&ui.painter_at(rect), rect.lerp_inside([hsv[0], 0.5])); // not a size: the middle
    components::focus_ring(ui, rect, &r);
    let degrees = (hsv[0] * 360.0).round();
    r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, format!("Hue {degrees}°")));
    changed
}

fn percent(part: f32) -> f32 {
    (part * 100.0).round()
}

impl SoriteApp {
    /// Open the popup for the colour at `offset` of `doc`.
    pub(super) fn colour_popup_at(&mut self, doc: DocumentId, offset: usize, at: egui::Pos2) {
        self.open_colour(doc, offset, Some(at));
    }

    /// Change Colour…: the colour the caret is on.
    pub(super) fn change_colour_at_caret(&mut self) {
        let caret = self
            .active()
            .and_then(|doc| Some((doc, self.ide.document(doc)?.selection.head)));
        match caret {
            Some((doc, offset)) if self.open_colour(doc, offset, None) => {}
            _ => self.notify(Notice::Info(
                "No colour at the caret. Colour Preview, in Extensions, finds them while it is on"
                    .into(),
            )),
        }
    }

    fn open_colour(&mut self, doc: DocumentId, offset: usize, at: Option<egui::Pos2>) -> bool {
        let Some(change) = Change::begin(&self.ide, doc, offset) else {
            return false;
        };
        self.colour_change = Some(Popup {
            field: change.text(),
            hsv: to_hsv(change.colour, 0.0),
            change,
            at,
            focused: false,
        });
        true
    }

    /// The open popup: the colour's text, a picker, its contrasts and the
    /// file's other colours. Enter changes the file, Escape does not.
    pub(super) fn colour_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.colour_change.as_mut() else {
            return;
        };
        if active != Some(popup.change.doc) {
            self.colour_change = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let c = style::colors(ctx);
        enum Do {
            Change,
            Copy,
            Close,
        }
        let mut action = None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(Do::Close);
        }
        egui::Area::new(egui::Id::unique("sorite-colour"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    // A row: its label and its field.
                    ui.set_width(
                        t.sizes.field_narrow + ui.spacing().item_spacing.x + t.sizes.field,
                    );
                    let Popup {
                        change,
                        field,
                        hsv,
                        focused,
                        ..
                    } = popup;
                    let title = ui.strong("Change Colour");
                    title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Change Colour"));
                    let before = change.clone();

                    let typed = components::setting_text(ui, "Colour", field);
                    if !*focused {
                        typed.request_focus();
                        *focused = true;
                    }
                    if typed.changed() {
                        change.take(field);
                    }
                    let valid = ide_core::contracts::colour::read(field.trim())
                        .is_some_and(|r| r.len == field.trim().len());
                    if typed.lost_focus() && valid && ui.input(|i| i.key_pressed(Key::Enter)) {
                        action = Some(Do::Change);
                    }

                    let [r, g, b, a] = change.colour;
                    if from_hsv(*hsv) != [r, g, b] {
                        *hsv = to_hsv(change.colour, hsv[0]);
                    }
                    if picker(ui, hsv) {
                        let [r, g, b] = from_hsv(*hsv);
                        change.choose([r, g, b, a]);
                    }
                    let mut opacity = (f64::from(change.colour[3]) / 2.55).round(); // not a size: percent
                    let was = opacity;
                    components::setting_number(ui, "Opacity %", &mut opacity, 0.0..=100.0);
                    if opacity != was {
                        let [r, g, b, _] = change.colour;
                        change.choose([r, g, b, (opacity * 2.55).round() as u8]); // not a size: percent
                    }

                    let options: Vec<(Notation, &str)> = NOTATIONS
                        .iter()
                        .copied()
                        .filter(|(n, _)| *n == change.notation || change.can(*n))
                        .collect();
                    // Typed as Lab or LCH: kept as typed, not one to choose.
                    let here = options.iter().position(|(n, _)| *n == change.notation);
                    let mut index = here.unwrap_or(options.len());
                    let names: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
                    components::setting_select(ui, "Written as", &mut index, &names);
                    if Some(index) != here
                        && let Some((notation, _)) = options.get(index)
                    {
                        change.write_as(*notation);
                    }

                    if change.clipped && change.colour == change.before {
                        ui.weak("This screen's colours cannot show it: the nearest is shown.");
                    }
                    for (name, ratio) in change.contrasts() {
                        let verdict = if ratio >= ENOUGH {
                            "enough for text"
                        } else {
                            "too little for text"
                        };
                        ui.weak(format!("Contrast with {name}: {ratio:.1}, {verdict}"));
                    }

                    let palette = change.palette.clone();
                    ui.horizontal_wrapped(|ui| {
                        for colour in palette {
                            let side = egui::Vec2::splat(t.sizes.icon);
                            let (rect, r) = ui.allocate_exact_size(side, egui::Sense::click());
                            sample(ui, rect, colour);
                            components::focus_ring(ui, rect, &r);
                            let name = name_of(colour);
                            r.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, format!("Use {name}"))
                            });
                            if r.on_hover_text(&name).clicked() {
                                change.choose(colour);
                            }
                        }
                    });
                    let moved =
                        change.colour != before.colour || change.notation != before.notation;
                    if moved && !typed.changed() {
                        *field = change.text();
                    }

                    ui.horizontal(|ui| {
                        let side = egui::Vec2::splat(t.sizes.icon);
                        for (colour, name) in [(change.before, "Before"), (change.colour, "After")]
                        {
                            let (rect, r) = ui.allocate_exact_size(side, egui::Sense::hover());
                            sample(ui, rect, colour);
                            let name = format!("{name}: {}", name_of(colour));
                            r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
                            r.on_hover_text(&name);
                        }
                        if ui.add_enabled(valid, egui::Button::new("Change")).clicked() {
                            action = Some(Do::Change);
                        }
                        if ui.add_enabled(valid, egui::Button::new("Copy")).clicked() {
                            action = Some(Do::Copy);
                        }
                        if ui.button("Cancel").clicked() {
                            action = Some(Do::Close);
                        }
                    });
                    if !valid {
                        ui.colored_label(c.error, "This is not a colour Sorite can read.");
                    }
                });
            });
        match action {
            Some(Do::Change) => {
                if let Some(popup) = self.colour_change.take() {
                    let doc = popup.change.doc;
                    if let Err(why) = popup.change.apply(&mut self.ide) {
                        self.notify(Notice::Warning(why));
                    }
                    self.views.entry(doc).or_default().request_focus = true;
                }
            }
            Some(Do::Copy) => ctx.copy_text(popup.change.text()),
            Some(Do::Close) => {
                let doc = popup.change.doc;
                self.colour_change = None;
                self.views.entry(doc).or_default().request_focus = true;
            }
            None => {}
        }
    }
}
