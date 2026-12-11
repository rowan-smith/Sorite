//! The design tokens (UI-002, `ide_workbench::model::tokens`) as egui
//! visuals. This module and `icons.rs` are the only places in the
//! application's view code that turn a token into a colour, a size or a
//! font; views ask for roles ([`tokens`]), and a lint test
//! (`views_use_tokens_only`) keeps literals out of the views.

use eframe::egui::{self, Color32, CornerRadius, FontId, Shadow, Stroke, TextStyle, Visuals};
use ide_core::languages::HighlightClass;
use ide_core::theme::{Rgba, Theme, ThemeVariant};
use ide_workbench::model::tokens::{self, Tokens};

pub fn color(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The tokens of the theme last applied (Sorite Dark before any).
pub fn tokens(ctx: &egui::Context) -> Tokens {
    ctx.data(|d| d.get_temp::<Tokens>(egui::Id::NULL))
        .unwrap_or_else(tokens::sorite_dark)
}

/// The size tokens of the theme last applied.
pub fn sizes(ctx: &egui::Context) -> tokens::Sizes {
    tokens(ctx).sizes
}

/// The spacing tokens of the theme last applied.
pub fn spacing(ctx: &egui::Context) -> tokens::Spacing {
    tokens(ctx).spacing
}

/// Colours by role, as egui colours.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub editor: Color32,
    pub panel: Color32,
    pub toolbar: Color32,
    pub rail: Color32,
    pub status: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub strong: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub selection: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub focus: Color32,
    pub disabled: Color32,
    pub badge: Color32,
    pub input: Color32,
}

pub fn colors(ctx: &egui::Context) -> Colors {
    let p = tokens(ctx).palette;
    Colors {
        editor: color(p.editor),
        panel: color(p.panel),
        toolbar: color(p.toolbar),
        rail: color(p.rail),
        status: color(p.status),
        border: color(p.border),
        text: color(p.text),
        muted: color(p.text_muted),
        strong: color(p.text_strong),
        accent: color(p.accent),
        on_accent: color(p.on_accent),
        selection: color(p.selection),
        success: color(p.success),
        warning: color(p.warning),
        error: color(p.error),
        hover: color(p.hover),
        pressed: color(p.pressed),
        focus: color(p.focus_ring),
        disabled: color(p.disabled),
        badge: color(p.badge),
        input: color(p.input),
    }
}

/// A banner's fill: the warning colour, faint.
pub fn banner(ctx: &egui::Context) -> Color32 {
    let p = tokens(ctx).palette;
    color(tokens::over(
        Rgba::from_rgba(p.warning.0[0], p.warning.0[1], p.warning.0[2], 0x26),
        p.panel,
    ))
}

/// The inner margin of a banner or a framed group.
pub fn margin(ctx: &egui::Context) -> egui::Margin {
    egui::Margin::same(tokens(ctx).spacing.m as i8)
}

/// Syntax colours of the current theme's editor, for code shown outside
/// the editor (AI answers, previews).
#[derive(Clone, Default)]
struct Syntax(std::sync::Arc<std::collections::BTreeMap<HighlightClass, Rgba>>);

/// The colour of a highlight class in the current theme, if it has one.
pub fn syntax(ctx: &egui::Context, class: HighlightClass) -> Option<Color32> {
    ctx.data(|d| d.get_temp::<Syntax>(egui::Id::NULL))
        .and_then(|s| s.0.get(&class).copied())
        .map(color)
}

/// A small inner margin (a tight group).
pub fn margin_small(ctx: &egui::Context) -> egui::Margin {
    egui::Margin::same(tokens(ctx).spacing.s as i8)
}

/// A corner radius from a token.
pub fn radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// Apply a theme: its tokens become egui's visuals and text sizes. The
/// editor colours are read by the editor host (`editor_theme`).
pub fn apply(ctx: &egui::Context, theme: &Theme) {
    let t = tokens::for_theme(theme);
    let c = {
        let syntax = Syntax(std::sync::Arc::new(tokens::editor_theme(theme).syntax));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::NULL, t);
            d.insert_temp(egui::Id::NULL, syntax);
        });
        colors(ctx)
    };
    let mut v = match t.variant {
        ThemeVariant::Light => Visuals::light(),
        ThemeVariant::Dark => Visuals::dark(),
    };
    let r = radius(t.shape.radius);
    let border = Stroke::new(t.shape.border, c.border);
    v.panel_fill = c.panel;
    v.window_fill = c.panel;
    v.window_stroke = border;
    v.window_corner_radius = radius(t.shape.radius_large);
    v.menu_corner_radius = radius(t.shape.radius_large);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.extreme_bg_color = c.input;
    v.faint_bg_color = c.toolbar;
    v.override_text_color = None;
    v.hyperlink_color = c.accent;
    v.selection.bg_fill = c.selection;
    v.selection.stroke = Stroke::new(t.shape.focus_ring, c.focus);
    v.error_fg_color = c.error;
    v.warn_fg_color = c.warning;
    v.weak_text_color = Some(c.muted);
    let w = &mut v.widgets;
    for (state, fill, text) in [
        (&mut w.noninteractive, c.panel, c.text),
        (&mut w.inactive, c.panel, c.text),
        (&mut w.hovered, c.hover, c.strong),
        (&mut w.active, c.pressed, c.strong),
        (&mut w.open, c.pressed, c.strong),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.fg_stroke = Stroke::new(t.shape.border, text);
        state.corner_radius = r;
        state.expansion = 0.0;
    }
    w.noninteractive.bg_stroke = border;
    w.inactive.bg_stroke = Stroke::NONE;
    // Buttons show their extent at rest (a quiet fill); menus and toolbar
    // buttons drop their frame where egui asks for that.
    w.inactive.weak_bg_fill = c.badge;
    w.inactive.bg_fill = c.input;
    w.hovered.bg_stroke = border;
    w.active.bg_stroke = Stroke::new(t.shape.border, c.focus);
    w.open.bg_stroke = border;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        let ui = t.text.ui;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(ui));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(ui));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(t.text.small));
        s.text_styles
            .insert(TextStyle::Heading, FontId::proportional(t.text.heading));
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(ui));
        s.spacing.item_spacing = egui::vec2(t.spacing.m, t.spacing.s);
        s.spacing.button_padding = egui::vec2(t.spacing.m, t.spacing.xs);
        s.spacing.menu_margin = egui::Margin::same(t.spacing.s as i8);
        s.spacing.window_margin = egui::Margin::same(t.spacing.l as i8);
        s.spacing.indent = t.sizes.indent;
        s.spacing.interact_size.y = t.sizes.row;
    });
}

/// Add a system symbol font (`bytes`, from [`crate::symbol_font`]) as the
/// last fallback of both egui font families, so key titles written the
/// platform's way (⌘ ⌥ ⇧ ⌃ ⎋ ⌫ ⌦ ⇥ ↩ on macOS) are drawn rather than shown
/// as missing glyphs: egui's bundled interface font lacks them.
pub fn install_symbol_fallback(ctx: &egui::Context, bytes: Vec<u8>) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "system-symbols".into(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("system-symbols".into());
    }
    ctx.set_fonts(fonts);
}
