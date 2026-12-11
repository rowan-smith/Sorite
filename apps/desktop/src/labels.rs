//! User text in the shell (tab titles, paths, branch names) laid out by the
//! editor view's layout: the same shaping, font fallback, emoji and
//! bidirectional text as the editor, not the toolkit's text engine (NF-011).
//!
//! One [`Labels`] per window: its own fonts, layout cache (bounded by
//! [`ide_editor_view::Shared::capacity`]) and glyph atlas, with the
//! interface font family at the interface text size.

use eframe::egui::{self, Color32, Pos2, Role, Sense, Vec2, WidgetInfo};
use ide_editor_view::{Colors, Label, Scene, Shared, Style};

use crate::present;

/// Interface fonts of each system, then the generic families. Emoji after
/// the text fonts, as in the editor's list.
pub const FAMILY: &str = "system-ui, Segoe UI, Helvetica Neue, Ubuntu, DejaVu Sans, Liberation Sans, sans-serif, emoji, Segoe UI Emoji, Apple Color Emoji";

#[derive(Default)]
pub struct Labels {
    shared: Option<Shared>,
    atlas: present::Atlas,
    /// Labels laid out since start (a hidden shell lays out none).
    pub laid: u64,
    /// Text at other type sizes (breadcrumbs at `small`, file badges at
    /// `badge`), each with its own cache and atlas; made the first time it
    /// is asked for. Keyed by the size's bits (sizes are tokens, exact).
    tiers: Vec<(u32, Box<Labels>)>,
    /// This tier's size in points at the token scale, `None` for the
    /// interface size.
    size: Option<f32>,
}

impl std::fmt::Debug for Labels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Labels")
            .field("cached", &self.shared.as_ref().map(Shared::cached))
            .field("laid", &self.laid)
            .finish()
    }
}

impl Labels {
    /// Start of a frame: follow the interface text size and scale, and age
    /// the layout cache.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        for (_, tier) in &mut self.tiers {
            tier.begin_frame(ctx);
        }
        let ppp = ctx.pixels_per_point();
        let mut points = ctx.global_style().text_styles[&egui::TextStyle::Button].size;
        if let Some(size) = self.size {
            // The interface size scaled as the tokens scale `ui` to this.
            points *= size / crate::style::tokens(ctx).text.ui;
        }
        let px = (points * ppp).round().max(1.0);
        let style = Style {
            family: FAMILY.into(),
            row_h: (px * crate::style::tokens(ctx).text.line_height).round(),
            ..Style::new(px)
        };
        let shared = self
            .shared
            .get_or_insert_with(|| Shared::new(style.clone(), Colors::default()));
        shared.set_style(style);
        shared.begin_frame();
    }

    /// Lay out `text` in `color`, at most `max_width` points wide (an
    /// ellipsis ends what does not fit). Sizes of the result are physical
    /// pixels.
    pub fn lay(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        color: Color32,
        max_width: f32,
    ) -> Label {
        if self.shared.is_none() {
            self.begin_frame(ctx);
        }
        let shared = self.shared.as_mut().expect("created above");
        self.laid += 1;
        let ppp = ctx.pixels_per_point();
        shared.label(text, color.to_srgba_unmultiplied(), max_width * ppp)
    }

    /// The labels at the `small` type size: lay out and paint a small
    /// label through this, not through `self`.
    pub fn small(&mut self, ctx: &egui::Context) -> &mut Labels {
        let size = crate::style::tokens(ctx).text.small;
        self.at(ctx, size)
    }

    /// The labels at `size` points (a type token): lay out and paint
    /// through this, not through `self`.
    pub fn at(&mut self, ctx: &egui::Context, size: f32) -> &mut Labels {
        let key = size.to_bits();
        let i = match self.tiers.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                let mut tier = Box::new(Labels {
                    size: Some(size),
                    ..Labels::default()
                });
                tier.begin_frame(ctx);
                self.tiers.push((key, tier));
                self.tiers.len() - 1
            }
        };
        &mut self.tiers[i].1
    }

    /// Size of a laid-out label in points.
    pub fn size(ctx: &egui::Context, label: &Label) -> Vec2 {
        let ppp = ctx.pixels_per_point();
        Vec2::new(label.width / ppp, label.height / ppp)
    }

    /// Draw `label` with its top-left corner at `at` (points), snapped to
    /// the pixel grid.
    pub fn paint(&mut self, painter: &egui::Painter, at: Pos2, label: &Label) {
        let Some(shared) = self.shared.as_mut() else {
            return;
        };
        let ppp = painter.ctx().pixels_per_point();
        let origin = Pos2::new((at.x * ppp).round(), (at.y * ppp).round());
        let scene = Scene {
            glyphs: label.glyphs.clone(),
            ..Scene::default()
        };
        present::present(painter, &mut self.atlas, shared, &scene, origin, ppp, false);
    }

    /// A label widget: `text` laid out and drawn, named `text` for
    /// assistive technology.
    pub fn show(&mut self, ui: &mut egui::Ui, text: &str, color: Color32) -> egui::Response {
        let room = ui.available_width();
        self.show_within(ui, text, color, room)
    }

    /// [`Self::show`], at most `max_width` points wide (an ellipsis ends
    /// what does not fit): for a label that shares its row with buttons.
    pub fn show_within(
        &mut self,
        ui: &mut egui::Ui,
        text: &str,
        color: Color32,
        max_width: f32,
    ) -> egui::Response {
        let label = self.lay(ui.ctx(), text, color, max_width.max(1.0));
        let size = Self::size(ui.ctx(), &label);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        if ui.is_rect_visible(rect) {
            self.paint(ui.painter(), rect.min, &label);
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        response
    }
}
