//! Map core themes onto egui visuals. The app theme styles chrome; the
//! editor theme is read directly by the editor widget.

use eframe::egui::{self, Color32, Visuals};
use ide_core::theme::{Rgba, Theme, ThemeVariant};

pub fn color(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn apply(ctx: &egui::Context, theme: &Theme) {
    let app = &theme.app;
    let mut visuals = match app.variant {
        ThemeVariant::Light => Visuals::light(),
        ThemeVariant::Dark => Visuals::dark(),
    };
    visuals.panel_fill = color(app.panel);
    visuals.window_fill = color(app.surface);
    visuals.extreme_bg_color = color(theme.editor.background);
    visuals.faint_bg_color = color(app.surface);
    visuals.override_text_color = Some(color(app.text));
    visuals.hyperlink_color = color(app.accent);
    visuals.selection.bg_fill = color(theme.editor.selection);
    visuals.widgets.noninteractive.bg_stroke.color = color(app.border);
    visuals.error_fg_color = color(app.error);
    visuals.warn_fg_color = color(theme.editor.warning);
    ctx.set_visuals(visuals);
}
