//! Pictures in the editor (Icon Preview, P4E-032): the small drawing beside
//! a line that names an SVG file or writes an `<svg>`, and the popup that
//! shows it larger with what is known of it. The core finds, checks and
//! draws (`ide_core::pictures`); what the popup says is
//! `ide_workbench::model::picture`.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Key, Pos2, Rect, Role, TextureHandle, TextureOptions, Vec2,
    WidgetInfo,
};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_core::icon_images::Raster;
use ide_core::pictures::Picture;
use ide_core::text::Selection;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::picture::{EXTENSION, Shown, at_line, picture};

use super::SoriteApp;
use crate::{icons, style};

/// Copies on the graphics card: more than an editor shows at once.
const MAX_TEXTURES: usize = 256;
/// Size of the drawing in the popup, in points.
const LARGE: f32 = 64.0;

/// The drawings on the graphics card, by what the core gave.
#[derive(Default)]
pub(crate) struct Textures {
    kept: HashMap<usize, Kept>,
    frame: u64,
}

struct Kept {
    /// Held, so that its address stays its own.
    _raster: Arc<Raster>,
    texture: TextureHandle,
    /// Only its shape counts: it is drawn in the text's colour.
    shape: bool,
    used: u64,
}

impl Textures {
    /// Once per frame: what was not shown for a while goes.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        if self.kept.len() > MAX_TEXTURES {
            self.kept.retain(|_, k| k.used + 1 >= frame);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Draw `raster` in `rect`; black ones in `text`, which is readable on
    /// any theme.
    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        raster: &Arc<Raster>,
        text: Color32,
    ) {
        let frame = self.frame;
        let kept = self.texture(painter.ctx(), raster);
        kept.used = frame;
        let scale = painter.ctx().pixels_per_point();
        let corner = (rect.min.to_vec2() * scale).round() / scale;
        painter.image(
            kept.texture.id(),
            Rect::from_min_size(corner.to_pos2(), rect.size()),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            if kept.shape { text } else { Color32::WHITE },
        );
    }

    fn texture(&mut self, ctx: &egui::Context, raster: &Arc<Raster>) -> &mut Kept {
        self.kept
            .entry(Arc::as_ptr(raster) as usize)
            .or_insert_with(|| {
                let shape = raster.is_black();
                let pixels = if shape {
                    (**raster).clone().into_mask()
                } else {
                    (**raster).clone()
                };
                let side = pixels.side as usize;
                let image = ColorImage::from_rgba_premultiplied([side, side], &pixels.rgba);
                Kept {
                    _raster: Arc::clone(raster),
                    texture: ctx.load_texture("picture", image, TextureOptions::LINEAR),
                    shape,
                    used: 0,
                }
            })
    }
}

/// The open popup.
pub(crate) struct Popup {
    pub doc: DocumentId,
    shown: Shown,
    /// The text it was opened for: an edit closes it.
    revision: u64,
    /// None until the editor has said where the caret is.
    pub at: Option<Pos2>,
    /// Its first button has the focus once.
    focused: bool,
}

impl SoriteApp {
    /// Show Icon at Caret.
    pub(super) fn show_picture_at_caret(&mut self) {
        let extension = self.ide.extensions().get(EXTENSION);
        if !extension.is_some_and(|r| r.is_enabled()) {
            self.notify(Notice::Info(
                "Turn on Icon Preview in Extensions to see the SVG icons a file uses".into(),
            ));
            return;
        }
        let Some(doc) = self.active() else {
            return;
        };
        let caret = self.ide.document(doc).map(|d| d.selection.head);
        if !caret.is_some_and(|at| self.show_picture(doc, at, None)) {
            self.notify(Notice::Info(
                "This line names no SVG file that Sorite finds, and writes none".into(),
            ));
        }
    }

    /// Open the popup for the picture at `offset` of `doc`, or the first of
    /// its line. Whether there is one.
    pub(super) fn show_picture(
        &mut self,
        doc: DocumentId,
        offset: usize,
        at: Option<Pos2>,
    ) -> bool {
        self.picture = at_line(&self.ide, doc, offset).and_then(|(range, source)| {
            Some(Popup {
                doc,
                shown: picture(&self.ide, doc, range, source)?,
                revision: self.ide.document(doc)?.revision().0,
                at,
                focused: false,
            })
        });
        self.picture.is_some()
    }

    /// The open popup. Escape and Close close it.
    pub(super) fn show_picture_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.picture.as_mut() else {
            return;
        };
        let doc = popup.doc;
        let current = self.ide.document(doc).map(|d| d.revision().0);
        if active != Some(doc) || current != Some(popup.revision) {
            self.picture = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut open = false;
        let scale = ctx.pixels_per_point();
        let side = (LARGE * scale).round() as u32;
        let drawn = match popup.shown.about {
            Ok(_) => {
                Some(
                    self.ide
                        .picture(doc, popup.shown.range.clone(), popup.shown.source, side),
                )
            }
            Err(_) => None,
        };
        let textures = &mut self.editor.pictures;
        egui::Area::new(egui::Id::unique("sorite-picture"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(t.sizes.left_panel);
                    ui.horizontal(|ui| {
                        let title = &popup.shown.name;
                        let heading = ui.strong(title);
                        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    ui.separator();
                    if let Some(drawn) = &drawn {
                        samples(ui, textures, drawn, &popup.shown.name);
                    }
                    match &popup.shown.about {
                        Ok(facts) => facts.iter().for_each(|f| {
                            ui.label(f);
                        }),
                        Err(why) => {
                            ui.label(why);
                        }
                    }
                    if popup.shown.path.is_some() {
                        ui.separator();
                        let b = ui.button("Open File");
                        if !std::mem::replace(&mut popup.focused, true) {
                            b.request_focus();
                        }
                        open = b.clicked();
                    }
                });
            });
        if open && let Some(path) = popup.shown.path.clone() {
            self.ide
                .set_selection(doc, Selection::caret(popup.shown.range.start));
            self.picture = None;
            self.open_path(&path);
            return;
        }
        if close {
            self.views.entry(doc).or_default().request_focus = true;
            self.picture = None;
        }
    }
}

/// The drawing on a light and on a dark ground, each in the colour that a
/// text has there.
fn samples(ui: &mut egui::Ui, textures: &mut Textures, drawn: &Picture, name: &str) {
    let t = style::tokens(ui.ctx());
    ui.horizontal(|ui| {
        for (ground, text, on) in [
            (Color32::WHITE, Color32::BLACK, "light"),
            (Color32::from_gray(30), Color32::WHITE, "dark"),
        ] {
            let size = Vec2::splat(LARGE + 2.0 * t.spacing.m);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, style::radius(t.shape.radius), ground);
            let inner = Rect::from_center_size(rect.center(), Vec2::splat(LARGE));
            if let Picture::Ready(raster) = drawn {
                textures.paint(ui.painter(), inner, raster, text);
            }
            let label = format!("{name} on a {on} ground");
            response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &label));
        }
    });
}
