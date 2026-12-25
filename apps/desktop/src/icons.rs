//! The icon set (`ide_workbench::model::icons`) drawn with egui: each icon
//! is stroked from its polylines at the token stroke weight, scaled to
//! its rectangle, so it is sharp at every scale and never depends on a
//! font having a glyph. Icon-only buttons carry an accessible name and a
//! tooltip (U21).

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_workbench::model::file_icons::{FileIcon, PackImage};
use ide_workbench::model::icons::{self, Icon, MARK};

use crate::{pack_icons, style};

/// Stroke an icon into `rect` (square or not: it is centred).
pub fn paint(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    let icon = match pack_icons::replacement(painter.ctx(), icon) {
        Some(own) => {
            if let Some(image) = &own.image
                && pack_icons::paint(painter, rect, image, color)
            {
                return;
            }
            own.glyph
        }
        None => icon,
    };
    outline(painter, rect, icon, color);
}

/// The built-in drawing of `icon`.
fn outline(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    let tokens = style::tokens(painter.ctx());
    let side = rect.width().min(rect.height());
    let scale = side / 24.0;
    let origin = rect.center() - egui::vec2(side, side) / 2.0;
    let stroke = egui::Stroke::new(tokens.shape.icon_stroke * scale, color);
    for line in icons::outline(icon) {
        let points: Vec<egui::Pos2> = line
            .iter()
            .map(|[x, y]| origin + egui::vec2(x * scale, y * scale))
            .collect();
        if points.len() == 2 && points[0].distance(points[1]) < stroke.width {
            // A dot (the "more" icon): a round cap.
            painter.circle_filled(points[0], stroke.width * 0.75, color);
        } else {
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

/// The Sorite mark in `rect`, in its own colours.
pub fn paint_mark(painter: &egui::Painter, rect: egui::Rect) {
    let side = rect.width().min(rect.height());
    let scale = side / 28.0;
    let origin = rect.center() - egui::vec2(side, side) / 2.0;
    for (points, [r, g, b]) in MARK {
        let points = points
            .iter()
            .map(|[x, y]| origin + egui::vec2(x * scale, y * scale))
            .collect();
        painter.add(egui::Shape::convex_polygon(
            points,
            egui::Color32::from_rgb(r, g, b),
            egui::Stroke::NONE,
        ));
    }
}

/// A file's icon in `rect` (`icon` square): the language module's badge
/// in its tone, at the `badge` type size, laid out by the editor's layout
/// so any character a module uses has a font (fallback included); else
/// the generic file or folder icon in the secondary text colour.
/// Decorative: the row or tab carries the name.
pub fn paint_file(
    painter: &egui::Painter,
    labels: &mut crate::labels::Labels,
    rect: egui::Rect,
    icon: &FileIcon,
) {
    let t = style::tokens(painter.ctx());
    let color = match icon.tone {
        Some(tone) => style::color(t.palette.tone(tone)),
        None => style::color(t.palette.text_muted),
    };
    let own = |image: &PackImage, rect| {
        let color = match image.tone {
            Some(tone) => style::color(t.palette.tone(tone)),
            None => style::color(t.palette.text_muted),
        };
        pack_icons::paint(painter, rect, image, color)
    };
    match &icon.badge {
        _ if icon.image.as_ref().is_some_and(|i| own(i, rect)) => {}
        Some(badge) => {
            let ctx = painter.ctx().clone();
            let small = labels.at(&ctx, t.text.badge);
            // Never cut: a badge is at most three characters.
            let label = small.lay(&ctx, badge, color, rect.width() * 2.0);
            let size = crate::labels::Labels::size(&ctx, &label);
            small.paint(painter, rect.center() - size / 2.0, &label);
        }
        None => outline(painter, rect, icon.glyph, color),
    }
    // A mark over the base (generated, excluded, a link): a quarter of
    // the icon in its lower right corner.
    let side = rect.width() / 2.0; // not a size: half the icon
    let mark = egui::Rect::from_min_size(rect.max - egui::vec2(side, side), egui::vec2(side, side));
    if let Some(overlay) = icon.overlay {
        outline(painter, mark, overlay, color);
    }
    if let Some(overlay) = &icon.overlay_image {
        own(overlay, mark);
    }
}

/// A square icon-only button with an accessible name and a tooltip.
pub fn button(ui: &mut egui::Ui, icon: Icon, name: &str) -> egui::Response {
    button_enabled(ui, icon, name, true)
}

/// The side of an icon button in `ui`, in points.
pub fn button_side(ui: &egui::Ui) -> f32 {
    let t = style::tokens(ui.ctx());
    t.sizes
        .icon_button
        .min(ui.spacing().interact_size.y + t.spacing.s)
}

pub fn button_enabled(ui: &mut egui::Ui, icon: Icon, name: &str, enabled: bool) -> egui::Response {
    action_button(ui, icon, name, enabled, Tone::Neutral, false)
}

/// The colour role of an icon button's glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Interface text: most buttons.
    Neutral,
    /// Starts something (Run): the success role.
    Go,
    /// Starts a debugger (Debug): the error role.
    Debug,
}

/// An icon button whose glyph has a tone (Run green, Debug red). Disabled,
/// it takes the disabled role like every other button; `active` (a run
/// or a debug session of its kind is going) gives it the pressed fill and
/// says so to a screen reader as a selected button.
pub fn action_button(
    ui: &mut egui::Ui,
    icon: Icon,
    name: &str,
    enabled: bool,
    tone: Tone,
    active: bool,
) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let side = button_side(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, enabled, name);
        if active {
            info.selected = Some(true);
        }
        info
    });
    if active {
        ui.painter()
            .rect_filled(rect, style::radius(t.shape.radius), c.pressed);
    } else if enabled && (response.hovered() || response.has_focus()) {
        let fill = if response.is_pointer_button_down_on() {
            c.pressed
        } else {
            c.hover
        };
        ui.painter()
            .rect_filled(rect, style::radius(t.shape.radius), fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            style::radius(t.shape.radius),
            egui::Stroke::new(t.shape.focus_ring, c.focus),
            egui::StrokeKind::Inside,
        );
    }
    let color = match tone {
        _ if !enabled => c.disabled,
        Tone::Go => c.success,
        Tone::Debug => c.error,
        Tone::Neutral if response.hovered() => c.strong,
        Tone::Neutral => c.text,
    };
    let icon_side = t.sizes.icon.min(side);
    paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(icon_side, icon_side)),
        icon,
        color,
    );
    response.on_hover_text(name)
}

/// The icon of a view: a contributed one names its own.
pub fn of_view(view: &ide_workbench::model::views::ViewDef) -> Icon {
    if let Some(icon) = view
        .icon
        .and_then(ide_workbench::model::icons::of_contributed)
    {
        return icon;
    }
    match view.id {
        "explorer" => Icon::Folder,
        "search" => Icon::Search,
        "debug" => Icon::Bug,
        "history" => Icon::Clock,
        "vcs" => Icon::Git,
        "outline" => Icon::Outline,
        "toolchains" => Icon::Box,
        "notifications" => Icon::Bell,
        "preview" => Icon::Eye,
        "problems" => Icon::Problems,
        "locations" => Icon::Target,
        "tasks" => Icon::Tasks,
        "terminal" => Icon::Terminal,
        "extensions" => Icon::Extensions,
        "output" => Icon::Output,
        "resources" => Icon::Table,
        "tests" => Icon::Check,
        "dependencies" => Icon::Layers,
        "profiler" => Icon::Clock,
        "http" => Icon::External,
        "documentation" => Icon::Info,
        "hierarchy" => Icon::Outline,
        "frameworks" => Icon::Layers,
        "queries" => Icon::Filter,
        "architecture" => Icon::Outline,
        "refactoring" => Icon::Code,
        "services" => Icon::Box,
        _ => Icon::Layers,
    }
}
