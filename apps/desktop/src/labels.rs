//! User text in the shell (tab titles, paths, branch names) laid out by the
//! editor view's layout: the same shaping, font fallback, emoji and
//! bidirectional text as the editor, not the toolkit's text engine (NF-011).
//!
//! One [`Labels`] per window: its own fonts, layout cache (bounded by
//! [`ide_editor_view::Shared::capacity`]) and glyph atlas, with the
//! interface font family at the interface text size. The other type sizes
//! ([`Labels::small`], [`Labels::at`]) share them: layouts and glyphs are
//! keyed by size, so one font collection, cache and texture serve every
//! size (NF-018 owner decision; before, each size had its own).

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui::{self, Color32, Pos2, Role, Sense, Vec2, WidgetInfo};
use ide_editor_view::{Colors, Label, Scene, Shared, Style};

use crate::present;

/// Interface fonts of each system, then the generic families. Emoji after
/// the text fonts, as in the editor's list.
pub const FAMILY: &str = "system-ui, Segoe UI, Helvetica Neue, Ubuntu, DejaVu Sans, Liberation Sans, sans-serif, emoji, Segoe UI Emoji, Apple Color Emoji";

/// What every size of a window's labels shares.
struct Text {
    shared: Shared,
    atlas: present::Atlas,
}

#[derive(Default)]
pub struct Labels {
    text: Option<Rc<RefCell<Text>>>,
    /// This size's style, followed at the start of each frame.
    style: Option<Style>,
    /// Labels laid out since start (a hidden shell lays out none).
    pub laid: u64,
    /// Text at other type sizes (breadcrumbs at `small`, file badges at
    /// `badge`), sharing this one's fonts, cache and atlas; made the first
    /// time it is asked for. Keyed by the size's bits (sizes are tokens,
    /// exact).
    tiers: Vec<(u32, Box<Labels>)>,
    /// This tier's size in points at the token scale, `None` for the
    /// interface size.
    size: Option<f32>,
}

impl std::fmt::Debug for Labels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Labels")
            .field(
                "cached",
                &self.text.as_ref().map(|t| t.borrow().shared.cached()),
            )
            .field("laid", &self.laid)
            .finish()
    }
}

impl Labels {
    /// Start of a frame: follow the interface text size and scale, and age
    /// the layout cache (once, for every size).
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.follow(ctx);
        if let Some(text) = &self.text {
            text.borrow_mut().shared.begin_frame();
        }
        let text = self.text.clone();
        for (_, tier) in &mut self.tiers {
            tier.text = text.clone();
            tier.follow(ctx);
        }
    }

    /// The installed font family `name`, if there is one.
    pub fn font(
        &mut self,
        ctx: &egui::Context,
        name: &str,
    ) -> Option<ide_editor_view::fonts::Font> {
        if self.text.is_none() {
            self.follow(ctx);
        }
        self.text.as_ref()?.borrow_mut().shared.font(name)
    }

    /// This size's style from the current tokens and scale.
    fn follow(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        let mut points = ctx.global_style().text_styles[&egui::TextStyle::Button].size;
        if let Some(size) = self.size {
            // The interface size scaled as the tokens scale `ui` to this.
            points *= size / crate::style::tokens(ctx).text.ui;
        }
        let px = (points * ppp).round().max(1.0);
        let mut style = Style {
            family: FAMILY.into(),
            row_h: (px * crate::style::tokens(ctx).text.line_height).round(),
            ..Style::new(px)
        };
        if let Some(name) = crate::style::interface_family(ctx) {
            style.prefer(&name);
        }
        if self.size.is_none() {
            let text = self.text.get_or_insert_with(|| {
                Rc::new(RefCell::new(Text {
                    shared: Shared::new(style.clone(), Colors::default()),
                    atlas: present::Atlas::default(),
                }))
            });
            // The interface size is the cache's own style; the others are
            // laid out at theirs without clearing it.
            text.borrow_mut().shared.set_style(style.clone());
        }
        self.style = Some(style);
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
        if self.text.is_none() || self.style.is_none() {
            self.follow(ctx);
        }
        let (Some(shared), Some(style)) = (&self.text, &self.style) else {
            return Label::default();
        };
        self.laid += 1;
        let ppp = ctx.pixels_per_point();
        shared.borrow_mut().shared.label_in(
            style,
            text,
            color.to_srgba_unmultiplied(),
            max_width * ppp,
        )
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
        if self.text.is_none() {
            self.follow(ctx);
        }
        let key = size.to_bits();
        let i = match self.tiers.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                let mut tier = Box::new(Labels {
                    size: Some(size),
                    text: self.text.clone(),
                    ..Labels::default()
                });
                tier.follow(ctx);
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
        let Some(text) = &self.text else {
            return;
        };
        let ppp = painter.ctx().pixels_per_point();
        let origin = Pos2::new((at.x * ppp).round(), (at.y * ppp).round());
        let scene = Scene {
            glyphs: label.glyphs.clone(),
            ..Scene::default()
        };
        let text = &mut *text.borrow_mut();
        present::present(
            painter,
            &mut text.atlas,
            &mut text.shared,
            &scene,
            origin,
            ppp,
            false,
        );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_size_shares_one_cache_and_texture() {
        let ctx = egui::Context::default();
        let mut labels = Labels::default();
        labels.begin_frame(&ctx);
        let body = labels.lay(&ctx, "main.rs", Color32::WHITE, f32::INFINITY);
        let small = labels
            .small(&ctx)
            .lay(&ctx, "main.rs", Color32::WHITE, f32::INFINITY);
        let badge = labels
            .at(&ctx, 7.0)
            .lay(&ctx, "RS", Color32::WHITE, f32::INFINITY);
        assert!(small.height < body.height && small.width < body.width);
        assert!(badge.height < small.height);
        let root = labels.text.clone().unwrap();
        assert_eq!(labels.tiers.len(), 2);
        for (_, tier) in &labels.tiers {
            assert!(Rc::ptr_eq(tier.text.as_ref().unwrap(), &root));
        }
        // A frame later (the size follows the tokens and scale): still one.
        labels.begin_frame(&ctx);
        for (_, tier) in &labels.tiers {
            assert!(Rc::ptr_eq(tier.text.as_ref().unwrap(), &root));
        }
        assert_eq!(
            labels.lay(&ctx, "main.rs", Color32::WHITE, f32::INFINITY),
            body
        );
    }
}
