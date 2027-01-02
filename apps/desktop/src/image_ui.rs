//! The picture of an inspected image (Image Inspector, P4E-037) in the
//! right part of its tab: fitted or zoomed, on a ground that shows what is
//! clear, beside another one when the two are compared. The core draws;
//! words and sizes are `ide_workbench::model::images`.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Key, Pos2, Rect, Role, Sense, TextureHandle, TextureOptions, Vec2,
    WidgetInfo,
};
use ide_core::Notice;
use ide_core::artifacts::{ArtifactId, DifferenceView, Picture, PictureView};
use ide_core::image_files::INSPECT;
use ide_workbench::model::images::{self as model, Ground, Look};

use super::SoriteApp;
use crate::style;

/// Longest side of a drawing, where the graphics card has room for more.
const MAX_SIDE: usize = 8192;

/// The pictures on the graphics card, and which were looked at.
#[derive(Default)]
pub(super) struct Images {
    kept: HashMap<usize, (Arc<Picture>, TextureHandle)>,
    /// In which pass each picture was drawn last, and each artifact looked
    /// at.
    drawn: HashMap<usize, u64>,
    looked: HashMap<ArtifactId, u64>,
    /// Two squares of the ground's pattern in each direction.
    checks: Option<TextureHandle>,
}

impl Images {
    fn texture(&mut self, ctx: &egui::Context, picture: &Arc<Picture>) -> TextureHandle {
        let key = Arc::as_ptr(picture) as usize;
        self.drawn.insert(key, ctx.cumulative_pass_nr());
        let (_, texture) = self.kept.entry(key).or_insert_with(|| {
            let size = [picture.width as usize, picture.height as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            let options = TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                minification: egui::TextureFilter::Linear,
                ..TextureOptions::LINEAR
            };
            let texture = ctx.load_texture("image", image, options);
            (Arc::clone(picture), texture)
        });
        texture.clone()
    }

    fn checks(&mut self, ctx: &egui::Context) -> TextureHandle {
        self.checks
            .get_or_insert_with(|| {
                let (a, b) = (Color32::from_gray(205), Color32::from_gray(160));
                let image = ColorImage::new([2, 2], vec![a, b, b, a]);
                ctx.load_texture("image-ground", image, TextureOptions::NEAREST_REPEAT)
            })
            .clone()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }
}

impl SoriteApp {
    /// Inspect Image: the open file, which an SVG file is. Returns whether
    /// `id` was the command.
    pub(super) fn run_image_command(&mut self, id: &str) -> bool {
        if id != INSPECT {
            return false;
        }
        let open = self.active().and_then(|d| self.ide.document(d));
        let svg = open
            .filter(|d| !d.untitled)
            .map(|d| d.path.clone())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")));
        match svg {
            Some(path) => self.inspect_artifact_path(&path),
            None => self.notify(Notice::Info(
                "Open an SVG file first. Other images open as a picture from the Project window."
                    .into(),
            )),
        }
        true
    }

    /// Once per frame: pictures that are not shown any more are freed, here
    /// and in the core.
    pub(super) fn release_pictures(&mut self, ctx: &egui::Context) {
        let images = &mut self.artifact_tabs.images;
        let now = ctx.cumulative_pass_nr();
        images.drawn.retain(|_, pass| *pass + 1 >= now);
        images.looked.retain(|_, pass| *pass + 1 >= now);
        let drawn = &images.drawn;
        images.kept.retain(|key, _| drawn.contains_key(key));
        if images.kept.is_empty() {
            images.checks = None;
        }
        let looked = &images.looked;
        let pages = &self.artifact_tabs.pages;
        let left: Vec<ArtifactId> = self
            .ide
            .artifacts()
            .iter()
            .filter(|e| !looked.contains_key(&e.id))
            .filter(|e| {
                let index = pages.get(e.id).map_or(0, |p| p.look.index);
                e.picture(index).is_some()
            })
            .map(|e| e.id)
            .collect();
        for id in left {
            self.ide.release_artifact_picture(id);
        }
    }

    /// The picture of `id`, asked for when it is not there yet.
    fn look_at(&mut self, ctx: &egui::Context, id: ArtifactId) -> Option<Arc<Picture>> {
        let index = self.artifact_tabs.pages.page(id).look.index;
        self.artifact_tabs
            .images
            .looked
            .insert(id, ctx.cumulative_pass_nr());
        if model::wanted(self.ide.artifact(id)?, index) {
            let most = ctx.input(|i| i.max_texture_side).min(MAX_SIDE) as u32;
            // Refused only while much is waiting: asked again then.
            if self.ide.open_artifact_picture(id, index, most).is_err() {
                ctx.request_repaint();
            }
        }
        model::ready(self.ide.artifact(id)?, index).cloned()
    }

    /// The right part of an image's tab.
    pub(super) fn picture_view(&mut self, ui: &mut egui::Ui, id: ArtifactId, pane: usize) {
        let ctx = ui.ctx().clone();
        let t = style::tokens(&ctx);
        let c = style::colors(&ctx);
        let mut look = self.artifact_tabs.pages.page(id).look;
        let Some(inspection) = self.ide.artifact(id).and_then(|e| e.inspection()).cloned() else {
            return;
        };
        look.index = look.index.min(inspection.pictures.len().saturating_sub(1));
        // The other one may have been closed meanwhile.
        look.against = look.against.filter(|o| self.ide.artifact(*o).is_some());

        let picture = self.look_at(&ctx, id);
        let other = look.against.and_then(|o| self.look_at(&ctx, o));
        if let (Some(_), Some(_), Some(against)) = (&picture, &other, look.against)
            && let Some(entry) = self.ide.artifact(id)
            && entry.difference(against).is_none()
        {
            let _ = self.ide.compare_artifact_pictures(against, id);
        }
        let Some(entry) = self.ide.artifact(id) else {
            return;
        };
        let difference = look.against.and_then(|o| entry.difference(o)).cloned();
        let mask = match &difference {
            Some(DifferenceView::Ready(Some(d))) if d.different > 0 => Some(d.clone()),
            _ => None,
        };
        let mut copy = false;
        let mut step = None;
        ui.horizontal_wrapped(|ui| {
            if inspection.pictures.len() > 1 {
                let title = |i: usize| inspection.pictures[i].title.as_str();
                let list = egui::ComboBox::from_id_salt(("image-which", pane))
                    .selected_text(title(look.index))
                    .show_ui(ui, |ui| {
                        for i in 0..inspection.pictures.len() {
                            ui.selectable_value(&mut look.index, i, title(i));
                        }
                    });
                let chosen = title(look.index);
                list.response
                    .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, chosen));
            }
            ui.add_enabled_ui(picture.is_some(), |ui| {
                if ui
                    .selectable_label(look.zoom.is_none(), "Fit")
                    .on_hover_text("Show all of it (0)")
                    .clicked()
                {
                    (look.zoom, look.pan) = (None, [0.0; 2]);
                }
                let own = look.zoom == Some(1.0);
                if ui
                    .selectable_label(own, "Actual Size")
                    .on_hover_text("One pixel of the screen for each of the picture (1)")
                    .clicked()
                {
                    (look.zoom, look.pan) = (Some(1.0), [0.0; 2]);
                }
                if ui.button("Zoom Out").clicked() {
                    step = Some(false);
                }
                if ui.button("Zoom In").clicked() {
                    step = Some(true);
                }
                ui.separator();
                for ground in Ground::ALL {
                    ui.selectable_value(&mut look.ground, ground, ground.label())
                        .on_hover_text("What lies under the clear parts");
                }
                if look.against.is_some() {
                    ui.separator();
                    ui.selectable_value(&mut look.differences, false, "Both");
                    ui.add_enabled_ui(mask.is_some(), |ui| {
                        ui.selectable_value(&mut look.differences, true, "Differences");
                    });
                }
            });
            ui.separator();
            copy = ui
                .button("Copy Details")
                .on_hover_text("Size, colours and metadata, without places and persons")
                .clicked();
        });
        if copy && let Some(text) = model::details(entry) {
            ctx.copy_text(text);
        }
        if let Some(view) = &difference {
            ui.label(model::difference_text(view));
        }

        let asked = entry.picture(look.index);
        let undrawn = inspection
            .pictures
            .get(look.index)
            .and_then(|p| p.undrawn.as_deref());
        let Some(picture) = picture else {
            match (undrawn, asked) {
                (Some(why), _) => {
                    ui.label(egui::RichText::new(why).color(c.muted));
                }
                (None, Some(PictureView::Failed(why))) => {
                    let text = format!("The picture cannot be drawn: {why}");
                    ui.label(egui::RichText::new(text).color(c.error));
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Drawing the picture…");
                    });
                }
            }
            self.artifact_tabs.pages.page(id).look = look;
            return;
        };
        let name = model::spoken(entry, look.index);
        let other = other.zip(look.against).map(|(p, o)| {
            let entry = self.ide.artifact(o);
            (p, entry.map_or_else(String::new, |e| model::spoken(e, 0)))
        });

        // The line below says the pixel under the pointer: it keeps its
        // place whether or not there is one.
        let line = t.sizes.row;
        let notes = model::notes(&picture);
        let mut area = ui.available_rect_before_wrap();
        area.max.y -= line * (1 + notes.len()) as f32;
        let mut view = View {
            images: &mut self.artifact_tabs.images,
            look: &mut look,
            zoom: 1.0,
            step,
        };
        let pixel = |of: &Picture, at: Option<(u32, u32)>| {
            at.and_then(|(x, y)| model::pixel_text(of, x, y))
        };
        let said = match (&other, &mask) {
            (Some(_), Some(found)) if view.look.differences => {
                let at = view.show(ui, area, &picture, Some(&found.mask), &name);
                pixel(&picture, at)
            }
            (Some((other, other_name)), _) => {
                let half = (area.width() - t.spacing.s) / 2.0;
                let left = area.with_max_x(area.min.x + half);
                let right = area.with_min_x(area.max.x - half);
                let old = view.show(ui, left, other, None, other_name);
                view.step = None;
                let new = view.show(ui, right, &picture, None, &name);
                pixel(other, old).or_else(|| pixel(&picture, new))
            }
            _ => {
                let at = view.show(ui, area, &picture, None, &name);
                pixel(&picture, at)
            }
        };
        let zoom = model::zoom_text(view.zoom, &picture);
        ui.advance_cursor_after_rect(area);
        let text = match said {
            Some(said) => format!("{zoom}  ·  {said}"),
            None => zoom,
        };
        ui.label(egui::RichText::new(text).color(c.muted));
        for note in notes {
            ui.label(egui::RichText::new(note).color(c.muted));
        }
        self.artifact_tabs.pages.page(id).look = look;
    }
}

/// The two sides of a changed picture, drawn in `area` without an inspector
/// around them.
pub(super) struct Pair<'a> {
    /// Each with its name.
    pub old: Option<(&'a Arc<Picture>, &'a str)>,
    pub new: (&'a Arc<Picture>, &'a str),
    /// Marked on the new one when the look asks for the differences.
    pub mask: Option<&'a Arc<Picture>>,
}

impl Pair<'_> {
    /// Draws them, or nothing when the graphics card has no room for one.
    /// Returns the zoom and what is under the pointer.
    pub fn show(
        &self,
        ui: &mut egui::Ui,
        images: &mut Images,
        look: &mut Look,
        area: Rect,
    ) -> Option<String> {
        let most = ui.ctx().input(|i| i.max_texture_side).min(MAX_SIDE) as u32;
        let all = self.old.iter().chain([&self.new]);
        if all.into_iter().any(|(p, _)| p.width.max(p.height) > most) {
            return None;
        }
        let gap = style::tokens(ui.ctx()).spacing.s;
        let mut view = View {
            images,
            look,
            zoom: 1.0,
            step: None,
        };
        let (new, name) = self.new;
        let pixel = |of: &Picture, at: Option<(u32, u32)>| {
            at.and_then(|(x, y)| model::pixel_text(of, x, y))
        };
        let said = match (self.old, self.mask) {
            (Some(_), Some(mask)) if view.look.differences => {
                let at = view.show(ui, area, new, Some(mask), name);
                pixel(new, at)
            }
            (Some((old, old_name)), _) => {
                let half = (area.width() - gap) / 2.0;
                let left = area.with_max_x(area.min.x + half);
                let right = area.with_min_x(area.max.x - half);
                let a = view.show(ui, left, old, None, old_name);
                let b = view.show(ui, right, new, None, name);
                pixel(old, a).or_else(|| pixel(new, b))
            }
            _ => {
                let at = view.show(ui, area, new, None, name);
                pixel(new, at)
            }
        };
        let zoom = model::zoom_text(view.zoom, new);
        Some(match said {
            Some(said) => format!("{zoom}  ·  {said}"),
            None => zoom,
        })
    }
}

/// One area with a picture in it. Two beside each other share the zoom and
/// the place.
struct View<'a> {
    images: &'a mut Images,
    look: &'a mut Look,
    /// The zoom that was used last.
    zoom: f32,
    /// Zoom In or Zoom Out was pressed.
    step: Option<bool>,
}

impl View<'_> {
    /// Draw `picture` in `area`, with `mask` marked on it. Returns the pixel
    /// under the pointer.
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        picture: &Arc<Picture>,
        mask: Option<&Arc<Picture>>,
        name: &str,
    ) -> Option<(u32, u32)> {
        let ctx = ui.ctx().clone();
        let c = style::colors(&ctx);
        let t = style::tokens(&ctx);
        let scale = ctx.pixels_per_point();
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
        if response.clicked() {
            response.request_focus();
        }
        let size = [picture.width as f32, picture.height as f32];
        let room = [area.width() * scale, area.height() * scale];
        let now = self.look.zoom.unwrap_or_else(|| model::fit(size, room));
        let mut next = now;
        let mut about = Vec2::ZERO;
        let mut pan = Vec2::from(self.look.pan);

        if let Some(larger) = self.step {
            next = model::step(now, larger);
        }
        if response.has_focus() {
            let t = t.sizes.row;
            // The arrows move the picture, not the focus.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
            ui.input(|i| {
                let down = |key| i.key_pressed(key);
                if down(Key::Plus) || down(Key::Equals) {
                    next = model::step(now, true);
                }
                if down(Key::Minus) {
                    next = model::step(now, false);
                }
                if down(Key::Num1) {
                    next = 1.0;
                }
                if down(Key::Num0) {
                    next = f32::NAN;
                }
                for (key, by) in [
                    (Key::ArrowLeft, Vec2::X),
                    (Key::ArrowRight, -Vec2::X),
                    (Key::ArrowUp, Vec2::Y),
                    (Key::ArrowDown, -Vec2::Y),
                ] {
                    if down(key) {
                        pan += by * t;
                    }
                }
            });
        }
        let pointer = response.hover_pos();
        if let Some(at) = pointer {
            let (turned, scrolled) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
            if turned != 1.0 {
                next = (now * turned).clamp(model::step(0.0, true), model::step(f32::MAX, false));
                about = at - area.center();
            } else {
                pan += scrolled;
            }
        }
        pan += response.drag_delta();
        if next.is_nan() {
            (self.look.zoom, pan) = (None, Vec2::ZERO);
            next = model::fit(size, room);
        } else if next != now {
            self.look.zoom = Some(next);
            // What is under the pointer stays there.
            pan = about - (about - pan) * (next / now);
        }
        let drawn = Vec2::from(size) * next / scale;
        self.look.pan = model::held(pan.into(), drawn.into(), area.size().into());
        self.zoom = next;

        let middle = area.center() + Vec2::from(self.look.pan);
        // On whole screen pixels, so that squares stay square.
        let corner = ((middle - drawn / 2.0).to_vec2() * scale).round() / scale;
        let place = Rect::from_min_size(corner.to_pos2(), drawn);
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        match self.look.ground {
            Ground::Light => {
                painter.rect_filled(place, 0.0, Color32::WHITE);
            }
            Ground::Dark => {
                painter.rect_filled(place, 0.0, Color32::from_gray(30));
            }
            Ground::Checks => {
                let checks = self.images.checks(&ctx);
                // Only what is in sight, or a zoomed picture would count
                // its squares beyond what numbers hold exactly.
                let seen = place.intersect(area);
                let squares = (seen.size() / (2.0 * t.spacing.m)).to_pos2();
                painter.image(
                    checks.id(),
                    seen,
                    Rect::from_min_max(Pos2::ZERO, squares),
                    Color32::WHITE,
                );
            }
        }
        let texture = self.images.texture(&ctx, picture);
        let tint = if mask.is_some() {
            Color32::from_white_alpha(70)
        } else {
            Color32::WHITE
        };
        painter.image(texture.id(), place, whole, tint);
        if let Some(mask) = mask {
            let texture = self.images.texture(&ctx, mask);
            painter.image(texture.id(), place, whole, c.error);
        }
        if response.has_focus() {
            let stroke = egui::Stroke::new(t.shape.focus_ring, c.focus);
            painter.rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }
        let at = (pointer? - place.min) * scale / next;
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < size[0] && at.y < size[1];
        inside.then_some((at.x as u32, at.y as u32))
    }
}
