//! Shared native components (UI-003): the pieces every view is built
//! from, each with its keyboard and accessibility behaviour, drawn from
//! the design tokens. Behaviour that can be tested without a window
//! (overflow, splitter steps, virtualisation, states) is in
//! `ide_workbench::model::components`; this module draws it and forwards
//! input. Components hold no service logic: a control returns what the
//! person did, and the view runs the command.
//!
//! Interaction rules, in one place:
//! - Every control is reached with Tab and shows the token focus ring.
//! - Icon-only controls carry an accessible name and a tooltip that names
//!   the shortcut when there is one.
//! - Escape closes a transient surface (menu, popup, dialog).
//! - A dialog traps focus while open and gives it back when it closes.
//! - Shift+F10 and the menu key open a focused control's context menu.
//! - Hover, pressed, selected and disabled look the same everywhere.

use eframe::egui::{self, Key, Modifiers, Role, Sense, WidgetInfo};
use ide_workbench::model::components::{
    self as model, Fit, GridWindow, Progress, SplitKey, Splitter, ViewState,
};
use ide_workbench::model::icons::Icon;

use crate::labels::Labels;
use crate::{icons, style};

/// Report a selected state to assistive technology (egui reports
/// `WidgetInfo::selected` as toggled).
pub fn mark_selected(ui: &egui::Ui, response: &egui::Response, selected: bool) {
    ui.ctx()
        .accesskit_node_builder(response.id, |b| b.set_selected(selected));
}

/// Draw the token focus ring around a focused control.
pub fn focus_ring(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
    if response.has_focus() {
        let t = style::tokens(ui.ctx());
        ui.painter().rect_stroke(
            rect,
            style::radius(t.shape.radius),
            egui::Stroke::new(t.shape.focus_ring, style::colors(ui.ctx()).focus),
            egui::StrokeKind::Inside,
        );
    }
}

/// Open the context menu of a focused control on Shift+F10 or the menu
/// key. Use with `response.context_menu(..)`, which the pointer opens.
pub fn context_menu_keys(ui: &egui::Ui, response: &egui::Response) -> bool {
    if !response.has_focus() {
        return false;
    }
    let pressed = ui.input_mut(|i| {
        i.consume_key(Modifiers::SHIFT, Key::F10) | i.consume_key(Modifiers::NONE, Key::Menu)
    });
    if pressed {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(response));
    }
    pressed
}

/// A control's context menu: the pointer opens it at the pointer
/// (secondary click), Shift+F10 and the menu key open it below the
/// focused control.
pub fn context_menu(
    ui: &egui::Ui,
    response: &egui::Response,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    context_menu_at(ui, response, response.rect, add_contents);
}

/// [`context_menu`] whose keyboard opening goes below `key_anchor` (the
/// caret of a text area) rather than below the whole control.
pub fn context_menu_at(
    ui: &egui::Ui,
    response: &egui::Response,
    key_anchor: egui::Rect,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let by_key_id = egui::Popup::default_response_id(response).with("by-key");
    if context_menu_keys(ui, response) {
        ui.ctx().data_mut(|d| d.insert_temp(by_key_id, true));
    } else if response.secondary_clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(by_key_id, false));
    }
    let by_key = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(by_key_id))
        .unwrap_or(false);
    let mut popup = egui::Popup::context_menu(response);
    if by_key {
        popup = popup.anchor(egui::PopupAnchor::ParentRect(key_anchor));
    }
    popup.show(add_contents);
}

/// Keep arrow keys (and Escape, when asked) on a focused control instead
/// of letting them move focus.
pub(crate) fn keep_keys(ui: &egui::Ui, id: egui::Id, escape: bool) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape,
                ..Default::default()
            },
        );
    });
}

/// The header of a tool window: its title and a compact toolbar on the
/// right, `panel_header` high.
pub fn tool_window_header<R>(
    ui: &mut egui::Ui,
    title: &str,
    toolbar: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let height = style::sizes(ui.ctx()).panel_header;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.strong(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), toolbar)
                .inner
        },
    )
    .inner
}

/// The header of a tool window showing a page over its root (frame
/// replacement, a shared component): the breadcrumb in place of the
/// title, then the toolbar on the right. Every crumb but the current page
/// is a link (Tab reaches it, Enter or Space chooses it); returns the
/// depth chosen, if any, and the toolbar's result.
pub fn frame_header<R>(
    ui: &mut egui::Ui,
    crumbs: &[ide_workbench::model::frames::Crumb],
    toolbar: impl FnOnce(&mut egui::Ui) -> R,
) -> (Option<usize>, R) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let height = t.sizes.panel_header;
    let mut chosen = None;
    let inner = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                // The crumbs first (reading and Tab order), in the room the
                // toolbar left last frame, each truncated to its share;
                // then the toolbar on the right.
                let measured = ui.scope_id().with("sorite-frame-header-toolbar");
                let toolbar_width = ui
                    .ctx()
                    .data(|d| d.get_temp::<f32>(measured))
                    .unwrap_or(0.0);
                let room = (ui.available_width() - toolbar_width - t.spacing.s).max(0.0);
                {
                    ui.allocate_ui_with_layout(
                        egui::vec2(room, height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = t.spacing.xs;
                            let chevron = t.sizes.icon * t.text.small / t.text.ui;
                            // Natural widths; when they do not fit, the
                            // crumbs between the first and the current one
                            // give up room first, then those two.
                            let font = egui::TextStyle::Body.resolve(ui.style());
                            let mut widths: Vec<f32> = crumbs
                                .iter()
                                .map(|c| {
                                    ui.fonts_mut(|f| {
                                        f.layout_no_wrap(
                                            c.text.clone(),
                                            font.clone(),
                                            egui::Color32::WHITE, // not a size: measuring only
                                        )
                                        .size()
                                        .x
                                    }) + t.spacing.xs
                                })
                                .collect();
                            let gaps = crumbs.len().saturating_sub(1) as f32
                                * (chevron + 2.0 * t.spacing.xs);
                            let mut over = widths.iter().sum::<f32>() + gaps - room;
                            let n = widths.len();
                            let order: Vec<usize> =
                                (1..n.saturating_sub(1)).chain([0, n - 1]).collect();
                            for i in order {
                                if over <= 0.0 {
                                    break;
                                }
                                let give = (widths[i] - chevron).max(0.0).min(over);
                                widths[i] -= give;
                                over -= give;
                            }
                            for (i, crumb) in crumbs.iter().enumerate() {
                                if i > 0 {
                                    let (at, _) = ui.allocate_exact_size(
                                        egui::vec2(chevron, chevron),
                                        Sense::hover(),
                                    );
                                    icons::paint(ui.painter(), at, Icon::Chevron, c.muted);
                                }
                                let text = if crumb.current {
                                    egui::RichText::new(&crumb.text).strong()
                                } else {
                                    egui::RichText::new(&crumb.text).color(c.muted)
                                };
                                let label = egui::Label::new(text).truncate();
                                let label = if crumb.current {
                                    label
                                } else {
                                    label.sense(Sense::click())
                                };
                                let r = ui
                                    .allocate_ui(egui::vec2(widths[i], height), |ui| ui.add(label))
                                    .inner;
                                if crumb.current {
                                    let name = crumb.text.clone();
                                    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
                                } else {
                                    let name = format!("Back to {}", crumb.text);
                                    r.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
                                    focus_ring(ui, r.rect, &r);
                                    let keyed = r.has_focus()
                                        && ui.input_mut(|i| {
                                            i.consume_key(Modifiers::NONE, Key::Enter)
                                                || i.consume_key(Modifiers::NONE, Key::Space)
                                        });
                                    if r.clicked() || keyed {
                                        chosen = Some(crumb.depth);
                                    }
                                }
                            }
                        },
                    );
                }
                let (inner, used) = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let inner = toolbar(ui);
                        (inner, ui.min_rect().width())
                    })
                    .inner;
                if (used - toolbar_width).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(measured, used));
                    ui.ctx()
                        .request_discard("the frame header's toolbar width changed");
                }
                inner
            },
        )
        .inner;
    (chosen, inner)
}

/// An icon toggle (match case, pin, filter): a toggle button to a screen
/// reader. Returns the response; `on` flips on click or Space.
pub fn icon_toggle(ui: &mut egui::Ui, icon: Icon, name: &str, on: &mut bool) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let side = t
        .sizes
        .icon_button
        .min(ui.spacing().interact_size.y + t.spacing.s);
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, state, name));
    let fill = if state {
        Some(c.selection)
    } else if response.hovered() {
        Some(c.hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter()
            .rect_filled(rect, style::radius(t.shape.radius), fill);
    }
    focus_ring(ui, rect, &response);
    let icon_side = t.sizes.icon.min(side);
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(icon_side, icon_side)),
        icon,
        if state { c.accent } else { c.text },
    );
    response.on_hover_text(name)
}

/// A text toggle for options that have a conventional short label
/// (`Aa`, `W`, `.*`), named in full for screen readers.
pub fn text_toggle(ui: &mut egui::Ui, text: &str, name: &str, on: &mut bool) -> egui::Response {
    let c = style::colors(ui.ctx());
    let mut button =
        egui::Button::new(egui::RichText::new(text).color(if *on { c.accent } else { c.text }))
            .selected(*on)
            .small();
    if !*on {
        button = button.frame(false);
    }
    let mut response = ui.add(button);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, state, name));
    response.on_hover_text(name)
}

/// A button of an activity bar: the tool's icon, its selected state and
/// an optional count badge. A tab to a screen reader.
pub fn activity_button(
    ui: &mut egui::Ui,
    icon: Icon,
    name: &str,
    selected: bool,
    badge: Option<&str>,
) -> egui::Response {
    activity_button_on(ui, icon, name, selected, badge, false)
}

/// [`activity_button`] on the left (`right` false) or right bar: the
/// selected-tool indicator sits on the bar's outer edge.
pub fn activity_button_on(
    ui: &mut egui::Ui,
    icon: Icon,
    name: &str,
    selected: bool,
    badge: Option<&str>,
    right: bool,
) -> egui::Response {
    activity_button_toned(
        ui,
        icon,
        name,
        selected,
        badge.map(|b| (b, BadgeTone::Accent)),
        right,
    )
}

/// How a view badge is coloured: the accent (unread notifications) or a
/// view badge's level (ADR 0080 decision 5). There is no tone for trust
/// or approvals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Accent,
    Info,
    Warning,
    Error,
}

impl From<ide_core::presentation::BadgeLevel> for BadgeTone {
    fn from(level: ide_core::presentation::BadgeLevel) -> Self {
        use ide_core::presentation::BadgeLevel as L;
        match level {
            L::Info => Self::Info,
            L::Warning => Self::Warning,
            L::Error => Self::Error,
        }
    }
}

/// [`activity_button_on`] with a toned badge.
pub fn activity_button_toned(
    ui: &mut egui::Ui,
    icon: Icon,
    name: &str,
    selected: bool,
    badge: Option<(&str, BadgeTone)>,
    right: bool,
) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let side = t.sizes.activity_bar - t.spacing.m;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), Sense::click());
    let label = match badge {
        Some((b, BadgeTone::Accent)) => format!("{name} ({b})"),
        Some((b, BadgeTone::Info)) => format!("{name} ({b}, information)"),
        Some((b, BadgeTone::Warning)) => format!("{name} ({b}, warnings)"),
        Some((b, BadgeTone::Error)) => format!("{name} ({b}, errors)"),
        None => name.to_owned(),
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, true, &label));
    mark_selected(ui, &response, selected);
    let fill = if response.is_pointer_button_down_on() {
        Some(c.pressed)
    } else if selected || response.hovered() || response.has_focus() {
        Some(c.hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter()
            .rect_filled(rect, style::radius(t.shape.radius), fill);
    }
    if selected {
        // The selected-tool indicator on the bar's outer edge.
        let x = if right {
            rect.right() + t.spacing.s - t.shape.indicator
        } else {
            rect.left() - t.spacing.s
        };
        let bar = egui::Rect::from_min_size(
            egui::pos2(x, rect.top() + t.spacing.s),
            egui::vec2(t.shape.indicator, rect.height() - 2.0 * t.spacing.s),
        );
        ui.painter().rect_filled(bar, 0.0, c.accent);
    }
    focus_ring(ui, rect, &response);
    let icon_side = t.sizes.icon;
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(icon_side, icon_side)),
        icon,
        if selected || response.hovered() {
            c.strong
        } else {
            c.muted
        },
    );
    if let Some((text, tone)) = badge {
        let (fill, ink) = match tone {
            BadgeTone::Accent | BadgeTone::Info => (c.accent, c.on_accent),
            BadgeTone::Warning => (c.warning, c.editor),
            BadgeTone::Error => (c.error, c.on_accent),
        };
        let galley = ui.painter().layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Small.resolve(ui.style()),
            ink,
        );
        let size = galley.size() + egui::vec2(t.spacing.s, 0.0);
        let at = egui::Rect::from_min_size(
            egui::pos2(rect.right() - size.x, rect.top()),
            egui::vec2(size.x.max(size.y), size.y),
        );
        ui.painter()
            .rect_filled(at, style::radius(t.shape.radius_large), fill);
        ui.painter()
            .galley(at.center() - galley.size() / 2.0, galley, ink);
    }
    response.on_hover_text(name)
}

/// An item of an overflowing toolbar.
pub struct ToolItem<'a> {
    pub icon: Icon,
    pub name: &'a str,
    /// Shortcut shown in the tooltip, if any.
    pub shortcut: Option<&'a str>,
    /// Higher stays visible longer when the toolbar is narrow.
    pub priority: u8,
    pub enabled: bool,
}

/// A row of icon buttons that moves its lowest-priority items into a
/// "More" menu when it does not fit (nothing overlaps). Returns the index
/// of the item chosen.
pub fn toolbar(ui: &mut egui::Ui, id: &str, items: &[ToolItem<'_>]) -> Option<usize> {
    let t = style::tokens(ui.ctx());
    let side = t
        .sizes
        .icon_button
        .min(ui.spacing().interact_size.y + t.spacing.s);
    let gap = ui.spacing().item_spacing.x;
    let fits: Vec<Fit> = items
        .iter()
        .map(|i| Fit {
            width: side,
            priority: i.priority,
        })
        .collect();
    let layout = model::overflow(&fits, ui.available_width(), gap, side);
    let mut chosen = None;
    ui.horizontal(|ui| {
        for &i in &layout.shown {
            let item = &items[i];
            let name = match item.shortcut {
                Some(s) => format!("{} ({s})", item.name),
                None => item.name.to_owned(),
            };
            if icons::button_enabled(ui, item.icon, &name, item.enabled).clicked() {
                chosen = Some(i);
            }
        }
        if !layout.hidden.is_empty() {
            let more = icons::button(ui, Icon::More, &format!("More {id} actions"));
            egui::Popup::menu(&more).show(|ui| {
                for &i in &layout.hidden {
                    let item = &items[i];
                    if ui
                        .add_enabled(item.enabled, egui::Button::new(item.name))
                        .clicked()
                    {
                        chosen = Some(i);
                        ui.close();
                    }
                }
            });
        }
    });
    chosen
}

/// The option toggles beside a search field.
const OPTION_TOGGLES: f32 = 3.0; // not a size: a count

/// Search options a search input offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// A search field with its option toggles. The field is named by `name`.
pub fn search_input(
    ui: &mut egui::Ui,
    text: &mut String,
    name: &str,
    hint: &str,
    options: &mut SearchOptions,
) -> egui::Response {
    ui.horizontal(|ui| {
        let width = ui.available_width()
            - OPTION_TOGGLES * (style::sizes(ui.ctx()).icon_button + ui.spacing().item_spacing.x);
        let field = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(width.max(style::sizes(ui.ctx()).field_narrow)),
        );
        let field_name = name.to_owned();
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, &field_name));
        text_toggle(ui, "Aa", "Match case", &mut options.case);
        text_toggle(ui, "W", "Whole word", &mut options.word);
        text_toggle(ui, ".*", "Use regular expression", &mut options.regex);
        field
    })
    .inner
}

/// A view's loading, empty, error or unavailable state, centred, with its
/// command as a button. Returns the command id when the person runs it.
pub fn state(ui: &mut egui::Ui, state: &ViewState) -> Option<String> {
    let c = style::colors(ui.ctx());
    let mut run = None;
    ui.vertical_centered(|ui| {
        ui.add_space(style::spacing(ui.ctx()).xl);
        let color = match state {
            ViewState::Error { .. } => c.error,
            ViewState::Unavailable { .. } => c.warning,
            _ => c.muted,
        };
        if matches!(state, ViewState::Loading { .. }) {
            ui.add(egui::Spinner::new());
        }
        let response =
            ui.add(egui::Label::new(egui::RichText::new(state.message()).color(color)).wrap());
        let announcement = state.announcement();
        let role = match state {
            ViewState::Error { .. } => Role::Alert,
            _ => Role::Status,
        };
        response.widget_info(|| WidgetInfo::labeled(role, true, &announcement));
        if let Some(action) = state.action()
            && ui.button(&action.label).clicked()
        {
            run = Some(action.command.clone());
        }
    });
    run
}

/// Progress: a bar when the fraction is known, a spinner otherwise, and
/// a Cancel button when it can be cancelled. Returns the cancel command
/// when pressed.
pub fn progress(ui: &mut egui::Ui, progress: &Progress) -> Option<String> {
    let mut cancel = None;
    ui.horizontal(|ui| {
        let announcement = progress.announcement();
        let response = match progress.fraction {
            Some(f) => ui.add(
                egui::ProgressBar::new(f.clamp(0.0, 1.0))
                    .desired_width(style::sizes(ui.ctx()).field_narrow)
                    .text(&progress.title),
            ),
            None => {
                let r = ui.add(egui::Spinner::new());
                ui.label(&progress.title);
                r
            }
        };
        let value = progress.fraction.map(f64::from);
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::ProgressIndicator, true, &announcement);
            info.value = value;
            info
        });
        if let Some(action) = &progress.cancel
            && ui.small_button(&action.label).clicked()
        {
            cancel = Some(action.command.clone());
        }
    });
    cancel
}

/// How serious a notification is (the notification model's levels).
pub use ide_workbench::model::notifications::Level;

/// The icon and colour of a notification level.
pub fn level_look(ctx: &egui::Context, level: Level) -> (Icon, egui::Color32) {
    let c = style::colors(ctx);
    match level {
        Level::Info => (Icon::Info, c.accent),
        Level::Success => (Icon::Check, c.success),
        Level::Warning => (Icon::Alert, c.warning),
        Level::Error => (Icon::Alert, c.error),
    }
}

/// One transient notification: an icon by level, the title and text, its
/// action buttons and a dismiss button. `source` names who raised it (an
/// extension is always named). A live region: a screen reader announces
/// errors at once, others when it is idle. Returns `Some(Some(i))` for
/// action `i`, `Some(None)` for dismiss.
pub fn notification(
    ui: &mut egui::Ui,
    level: Level,
    title: &str,
    text: &str,
    source: Option<&str>,
    actions: &[&str],
) -> Option<Option<usize>> {
    let (icon, color) = level_look(ui.ctx(), level);
    let mut out = None;
    egui::Frame::popup(ui.style()).show(ui, |ui| {
        ui.set_max_width(style::sizes(ui.ctx()).popup);
        ui.horizontal(|ui| {
            let side = style::sizes(ui.ctx()).icon;
            let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), Sense::hover());
            icons::paint(ui.painter(), rect, icon, color);
            let shown = match (title.is_empty(), text.is_empty()) {
                (false, false) => format!("{title}\n{text}"),
                (false, true) => title.to_owned(),
                _ => text.to_owned(),
            };
            let message = ui.add(egui::Label::new(&shown).wrap());
            let mut announcement = format!("{}: {}", level.name(), shown.replace('\n', ". "));
            if let Some(source) = source {
                announcement.push_str(&format!(" ({source})"));
            }
            let (role, live) = if level == Level::Error {
                (Role::Alert, egui::accesskit::Live::Assertive)
            } else {
                (Role::Status, egui::accesskit::Live::Polite)
            };
            message.widget_info(|| WidgetInfo::labeled(role, true, &announcement));
            ui.ctx()
                .accesskit_node_builder(message.id, |node| node.set_live(live));
            if icons::button(ui, Icon::Close, "Dismiss notification").clicked() {
                out = Some(None);
            }
        });
        if let Some(source) = source {
            ui.weak(source);
        }
        if !actions.is_empty() {
            ui.horizontal(|ui| {
                for (i, a) in actions.iter().enumerate() {
                    if ui.button(*a).clicked() {
                        out = Some(Some(i));
                    }
                }
            });
        }
    });
    out
}

/// An area inside a view that no theme may restyle (approvals, trust, who
/// made an extension). While a contributed theme changes the window, it is
/// drawn in the built-in colours on its own backing with a border that
/// stands out from it, so no colour around it can hide it.
pub fn protected_area<R>(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // Room at the sides only: a bar's height is fixed.
    let side = style::margin_small(ui.ctx()).left;
    protected_frame(ui, egui::Margin::symmetric(side, 0), draw)
}

fn protected_frame<R>(
    ui: &mut egui::Ui,
    margin: egui::Margin,
    draw: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let ctx = ui.ctx().clone();
    if !style::is_restyled(&ctx) {
        return draw(ui);
    }
    style::protected(&ctx, || {
        let c = style::colors(&ctx);
        let border = egui::Stroke::new(style::tokens(&ctx).shape.border, c.muted);
        ui.scope(|ui| {
            ui.set_style(ctx.global_style());
            egui::Frame::new()
                .fill(c.panel)
                .stroke(border)
                .inner_margin(margin)
                .show(ui, draw)
                .inner
        })
        .inner
    })
}

/// A banner above the editor: a message and its actions, on the banner
/// fill; the message is an alert for assistive technology. Returns the index of
/// the action chosen.
pub fn banner(ui: &mut egui::Ui, text: &str, actions: &[&str]) -> Option<usize> {
    protected_frame(ui, egui::Margin::ZERO, |ui| {
        banner_content(ui, text, actions)
    })
}

fn banner_content(ui: &mut egui::Ui, text: &str, actions: &[&str]) -> Option<usize> {
    let mut chosen = None;
    egui::Frame::new()
        .fill(style::banner(ui.ctx()))
        .inner_margin(style::margin(ui.ctx()))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                // The message is the alert; its actions follow it.
                let message = ui.label(text);
                message.widget_info(|| WidgetInfo::labeled(Role::Alert, true, text));
                for (i, a) in actions.iter().enumerate() {
                    if ui.button(*a).clicked() {
                        chosen = Some(i);
                    }
                }
            });
        });
    chosen
}

/// The safe answer of a confirmation (Cancel, Stay restricted, Later):
/// it takes the keyboard focus while nothing in the dialog has it, so
/// Enter or Space answers it, as the WebView host's native dialogs
/// default to Cancel (NF-024). Tabbing to another answer keeps focus
/// there.
pub fn safe_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let r = ui.button(text);
    if ui.ctx().memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    r
}

/// How long a button that gives a permission must have been in its place
/// before a press of the mouse counts, in seconds.
const STEADY: f64 = 0.3; // not a size: seconds

/// A button that gives a permission (approve, allow, trust). It takes a
/// press of the mouse only when it already was where it is now: a line
/// that arrives above it, or a dialog that opens under the pointer, must
/// not turn a click meant for something else into an approval. The
/// keyboard and assistive technology name the button and always count.
/// The flag is `true` when it was chosen; use it, not the response's click.
pub fn granting_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> (egui::Response, bool) {
    #[derive(Clone, Copy)]
    struct Place {
        at: egui::Pos2,
        /// In that place since then.
        since: f64,
        /// The last frame that drew it.
        frame: u64,
        /// Whether the press that is held, or was let go now, counts.
        counts: bool,
    }
    let r = ui.add_enabled(enabled, egui::Button::new(text));
    let (now, pressed) = ui.input(|i| (i.time, i.pointer.primary_pressed()));
    let frame = ui.ctx().cumulative_frame_nr();
    let id = r.id.with("sorite-steady");
    let counts = ui.data_mut(|d| {
        // One that the last frame did not draw has just appeared.
        let mut place = d
            .get_temp::<Place>(id)
            .filter(|p| p.at.distance(r.rect.min) < 1.0 && p.frame + 1 >= frame)
            .unwrap_or(Place {
                at: r.rect.min,
                since: now,
                frame,
                counts: false,
            });
        place.frame = frame;
        if pressed {
            place.counts = now - place.since >= STEADY;
        }
        d.insert_temp(id, place);
        place.counts
    });
    let by_pointer = ui.input(|i| i.pointer.primary_released());
    let chosen = r.clicked() && (counts || !by_pointer);
    (r, chosen)
}

/// What a dialog's frame reports.
pub struct DialogResponse<R> {
    pub inner: R,
    /// Escape was pressed while it was the top dialog: close it.
    pub escape: bool,
}

/// A modal dialog: a header with the title, the body, and a footer of
/// buttons on the right. Focus is trapped inside while it is open (egui's
/// modal layer) and given back by [`DialogFocus`] when it closes.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: egui::Id,
    title: &str,
    body: impl FnOnce(&mut egui::Ui) -> R,
    footer: impl FnOnce(&mut egui::Ui),
) -> DialogResponse<R> {
    // What the application asks is never restyled by a theme.
    let modal = style::protected(ctx, || {
        egui::Modal::new(id).show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            let heading = ui.heading(title);
            let title = title.to_owned();
            heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
            ui.add_space(style::spacing(ui.ctx()).s);
            let inner = body(ui);
            ui.add_space(style::spacing(ui.ctx()).m);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), footer);
            inner
        })
    });
    let escape = modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    DialogResponse {
        inner: modal.inner,
        escape,
    }
}

/// Where focus was before a dialog opened, to give it back on close.
#[derive(Debug, Default)]
pub struct DialogFocus {
    before: Option<egui::Id>,
    open: bool,
    /// Frames left to give focus back: egui keeps the closed dialog's
    /// modal layer for one more frame and refuses focus beneath it.
    restoring: u8,
}

impl DialogFocus {
    /// Call it every frame before the dialogs draw: while none is open it
    /// remembers the focused widget (opening a modal drops focus beneath
    /// it); when one closes it gives focus back.
    pub fn track(&mut self, ctx: &egui::Context, open: bool) {
        if self.open && !open {
            self.restoring = 2;
        }
        self.open = open;
        if open {
            self.restoring = 0;
            return;
        }
        if self.restoring > 0 {
            self.restoring -= 1;
            if let Some(id) = self.before {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            return;
        }
        self.before = ctx.memory(|m| m.focused());
    }
}

/// A labelled row of a settings page.
fn setting_row<R>(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let width = style::sizes(ui.ctx()).field_narrow;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(width, ui.spacing().interact_size.y),
            Sense::hover(),
        );
        ui.painter().text(
            egui::pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        );
        control(ui)
    })
    .inner
}

/// A form row whose label sits at the top of a control that may be taller
/// than one line (an editor's fields: run configurations, tasks).
pub fn labelled<R>(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        let width = style::sizes(ui.ctx()).field_narrow;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(width, ui.spacing().interact_size.y),
            Sense::hover(),
        );
        ui.painter().text(
            egui::pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        );
        control(ui)
    })
    .inner
}

/// A line of text with a hint shown while it is empty, named by its label.
/// The label is also its id, so the focus stays when lines above change;
/// one page has no two fields of the same name.
pub fn hinted(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) -> egui::Response {
    labelled(ui, label, |ui| {
        let r = ui.add(
            egui::TextEdit::singleline(value)
                .id_salt(label)
                .hint_text(hint)
                .desired_width(style::sizes(ui.ctx()).field),
        );
        let name = label.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
        r
    })
}

/// Lines of text (one item a line), in the monospace font, named by its
/// label.
pub fn lines_field(ui: &mut egui::Ui, label: &str, value: &mut String) -> egui::Response {
    labelled(ui, label, |ui| {
        let r = ui.add(
            egui::TextEdit::multiline(value)
                .id_salt(label)
                .desired_rows(3)
                .desired_width(style::sizes(ui.ctx()).field)
                .font(egui::TextStyle::Monospace),
        );
        let name = label.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, &name));
        r
    })
}

/// A value shown, not edited.
pub fn readonly(ui: &mut egui::Ui, label: &str, value: &str) {
    labelled(ui, label, |ui| ui.label(value));
}

/// A switch setting.
pub fn setting_toggle(ui: &mut egui::Ui, label: &str, value: &mut bool) -> egui::Response {
    setting_row(ui, label, |ui| {
        let r = ui.add(egui::Checkbox::without_text(value));
        let (name, on) = (label.to_owned(), *value);
        r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &name));
        r
    })
}

/// A choice from a list.
pub fn setting_select(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut usize,
    options: &[&str],
) -> egui::Response {
    setting_row(ui, label, |ui| {
        let current = options.get(*value).copied().unwrap_or_default();
        let combo = egui::ComboBox::from_id_salt(("setting", label))
            .selected_text(current)
            .width(style::sizes(ui.ctx()).field)
            .show_index(ui, value, options.len(), |i| options[i]);
        let name = label.to_owned();
        combo.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
        combo
    })
}

/// A number in a range.
pub fn setting_number(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
) -> egui::Response {
    setting_row(ui, label, |ui| {
        let r = ui.add(egui::DragValue::new(value).range(range));
        let name = label.to_owned();
        let v = *value;
        r.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::SpinButton, true, &name);
            info.value = Some(v);
            info
        });
        r
    })
}

/// A line of text.
pub fn setting_text(ui: &mut egui::Ui, label: &str, value: &mut String) -> egui::Response {
    setting_row(ui, label, |ui| {
        let r =
            ui.add(egui::TextEdit::singleline(value).desired_width(style::sizes(ui.ctx()).field));
        let name = label.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
        r
    })
}

/// A path with a Browse button. Returns true when Browse was pressed (the
/// view opens the native picker: components never touch the disk).
pub fn setting_path(ui: &mut egui::Ui, label: &str, value: &mut String) -> bool {
    setting_row(ui, label, |ui| {
        let r =
            ui.add(egui::TextEdit::singleline(value).desired_width(style::sizes(ui.ctx()).field));
        let name = label.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
        ui.button("Browse…").clicked()
    })
}

/// A list of strings: each with a remove button, and an Add button.
/// Holds at most `max` entries (a stated bound).
pub fn setting_list(ui: &mut egui::Ui, label: &str, values: &mut Vec<String>, max: usize) {
    ui.label(label);
    let mut remove = None;
    for (i, v) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let r =
                ui.add(egui::TextEdit::singleline(v).desired_width(style::sizes(ui.ctx()).field));
            let name = format!("{label} {}", i + 1);
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
            if icons::button(ui, Icon::Minus, &format!("Remove {label} {}", i + 1)).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        values.remove(i);
    }
    if values.len() < max && icons::button(ui, Icon::Plus, &format!("Add to {label}")).clicked() {
        values.push(String::new());
    }
}

/// A key binding: shows the binding; while focused, the next key press
/// (with its modifiers) becomes the binding, Escape leaves it as it was
/// and Delete clears it. Tab still moves focus. Returns true when the
/// binding changed.
pub fn key_binding(ui: &mut egui::Ui, label: &str, binding: &mut Option<String>) -> bool {
    setting_row(ui, label, |ui| {
        let shown = binding.clone().unwrap_or_else(|| "Not set".into());
        let response = ui.add(
            egui::Button::new(shown).min_size(egui::vec2(style::sizes(ui.ctx()).field_narrow, 0.0)),
        );
        if response.clicked() {
            response.request_focus();
        }
        let mut changed = false;
        if response.has_focus() {
            keep_keys(ui, response.id, true);
            let pressed = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !matches!(key, Key::Tab) => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, m)) = pressed {
                match key {
                    Key::Escape => response.surrender_focus(),
                    Key::Delete | Key::Backspace if m.is_none() => {
                        changed = binding.take().is_some();
                    }
                    _ => {
                        // `command` is Ctrl off macOS (egui may report
                        // only it), ⌘ on macOS.
                        let ctrl = m.ctrl || (m.command && !m.mac_cmd);
                        let new = model::binding(ctrl, m.alt, m.shift, m.mac_cmd, key.name());
                        if new.is_some() && new != *binding {
                            *binding = new;
                            changed = true;
                        }
                    }
                }
                ui.input_mut(|i| i.consume_key(m, key));
            }
        }
        let name = format!("{label}: {}", binding.as_deref().unwrap_or("not set"));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        response.on_hover_text("Focus and press keys to change; Delete clears; Escape keeps it");
        changed
    })
}

/// Which way a panel grows from its splitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grows {
    /// A left panel: the splitter is on its right edge.
    Right,
    /// A right panel.
    Left,
    /// A bottom panel: the splitter is on its top edge.
    Up,
}

/// A keyboard handle for a splitter: a focusable strip on the panel's
/// edge (the pointer still drags egui's own handle). Arrows move it by a
/// step, Shift+arrows by a large step, Home and End to the range's ends.
/// Returns the new size.
pub fn splitter(
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &str,
    panel: egui::Rect,
    grows: Grows,
    split: Splitter,
) -> Option<f32> {
    let grip = style::sizes(ui.ctx()).splitter;
    let rect = match grows {
        Grows::Right => egui::Rect::from_x_y_ranges(
            panel.right() - grip / 2.0..=panel.right() + grip / 2.0,
            panel.y_range(),
        ),
        Grows::Left => egui::Rect::from_x_y_ranges(
            panel.left() - grip / 2.0..=panel.left() + grip / 2.0,
            panel.y_range(),
        ),
        Grows::Up => egui::Rect::from_x_y_ranges(
            panel.x_range(),
            panel.top() - grip / 2.0..=panel.top() + grip / 2.0,
        ),
    };
    let response = ui.interact(rect, id, Sense::FOCUSABLE);
    let value = f64::from(split.percent());
    let label = name.to_owned();
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Splitter, true, &label);
        info.value = Some(value);
        info
    });
    if response.has_focus() {
        ui.painter()
            .rect_filled(rect, 0.0, style::colors(ui.ctx()).focus);
    }
    split_keys(ui, &response, grows, split)
}

/// Keyboard for the resize handle egui draws on a panel's edge (it is
/// already a focusable, pointer-draggable splitter in the accessibility
/// tree): name it after the panel and move it with the keys of
/// [`splitter`]. `panel_id` is the panel's id (its `PanelState` key).
pub fn panel_splitter(
    ui: &egui::Ui,
    panel_id: egui::Id,
    name: &str,
    grows: Grows,
    split: Splitter,
) -> Option<f32> {
    // egui's own id for a panel's resize handle.
    let handle = panel_id.with("__resize");
    let label = name.to_owned();
    ui.ctx()
        .accesskit_node_builder(handle, |node| node.set_label(label));
    let response = ui.ctx().read_response(handle)?;
    if response.has_focus() {
        let t = style::tokens(ui.ctx());
        ui.painter().rect_stroke(
            response.rect,
            0.0,
            egui::Stroke::new(t.shape.focus_ring, style::colors(ui.ctx()).focus),
            egui::StrokeKind::Inside,
        );
    }
    split_keys(ui, &response, grows, split)
}

fn split_keys(
    ui: &egui::Ui,
    response: &egui::Response,
    grows: Grows,
    split: Splitter,
) -> Option<f32> {
    if !response.has_focus() {
        return None;
    }
    keep_keys(ui, response.id, false);
    let (grow, shrink) = match grows {
        Grows::Right => (Key::ArrowRight, Key::ArrowLeft),
        Grows::Left => (Key::ArrowLeft, Key::ArrowRight),
        Grows::Up => (Key::ArrowUp, Key::ArrowDown),
    };
    let key = ui.input_mut(|i| {
        // Shift first: a plain key also matches with Shift held.
        [
            (Modifiers::SHIFT, grow, SplitKey::GrowMore),
            (Modifiers::SHIFT, shrink, SplitKey::ShrinkMore),
            (Modifiers::NONE, grow, SplitKey::Grow),
            (Modifiers::NONE, shrink, SplitKey::Shrink),
            (Modifiers::NONE, Key::Home, SplitKey::Min),
            (Modifiers::NONE, Key::End, SplitKey::Max),
        ]
        .into_iter()
        .find_map(|(m, k, s)| i.consume_key(m, k).then_some(s))
    });
    key.map(|k| split.key(k))
}

/// A virtualised read-only grid (results, tables): a header row and only
/// the cells in view are built, whatever the number of rows. Arrow keys
/// move the current cell while the grid has focus. Returns the current
/// cell.
pub fn grid(
    ui: &mut egui::Ui,
    id: &str,
    columns: &[(&str, f32)],
    rows: usize,
    current: &mut (usize, usize),
    mut cell: impl FnMut(usize, usize) -> String,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = t.sizes.row;
    let widths: Vec<f32> = columns.iter().map(|(_, w)| *w).collect();
    let total_w: f32 = widths.iter().sum();
    let focus = ui.interact(
        ui.available_rect_before_wrap(),
        ui.make_persistent_id(("grid", id)),
        Sense::FOCUSABLE,
    );
    let name = format!("{id}: {rows} rows, {} columns", columns.len());
    focus.widget_info(|| WidgetInfo::labeled(Role::Grid, true, &name));
    if focus.has_focus() {
        keep_keys(ui, focus.id, false);
    }
    if focus.has_focus() && rows > 0 && !columns.is_empty() {
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                current.0 = (current.0 + 1).min(rows - 1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                current.0 = current.0.saturating_sub(1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                current.1 = (current.1 + 1).min(columns.len() - 1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                current.1 = current.1.saturating_sub(1);
            }
        });
    }
    // The headings stay above the cells and move sideways with them.
    let room = egui::vec2(ui.available_width(), row_h);
    let (head, _) = ui.allocate_exact_size(room, Sense::hover());
    let scrolled = egui::ScrollArea::both()
        .id_salt(("grid", id))
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            ui.set_min_size(egui::vec2(total_w, row_h * rows as f32));
            let window = GridWindow::new(
                (viewport.min.x, viewport.min.y),
                (viewport.width(), viewport.height()),
                row_h,
                rows,
                &widths,
            );
            let origin = ui.min_rect().min;
            let x0: f32 = widths[..window.columns.start].iter().sum();
            for r in window.rows.clone() {
                let mut x = x0;
                for col in window.columns.clone() {
                    let rect = egui::Rect::from_min_size(
                        origin + egui::vec2(x, r as f32 * row_h),
                        egui::vec2(widths[col], row_h),
                    );
                    if (r, col) == *current {
                        ui.painter().rect_filled(rect, 0.0, c.selection);
                    }
                    let text = cell(r, col);
                    // On the left, under its heading.
                    let inner = egui::UiBuilder::new()
                        .max_rect(rect.shrink2(egui::vec2(t.spacing.s, 0.0)))
                        .layout(egui::Layout::left_to_right(egui::Align::Center));
                    ui.scope_builder(inner, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).color(c.text)).truncate(),
                        );
                    });
                    x += widths[col];
                }
            }
        });
    let mut x = head.left() - scrolled.state.clamped_offset().x;
    for (title, w) in columns {
        let of = egui::Rect::from_min_size(egui::pos2(x, head.top()), egui::vec2(*w, row_h));
        ui.painter_at(of.intersect(head)).text(
            of.left_center() + egui::vec2(t.spacing.s, 0.0),
            egui::Align2::LEFT_CENTER,
            title,
            egui::TextStyle::Body.resolve(ui.style()),
            c.strong,
        );
        x += w;
    }
}

/// A small chart of one series over time, oldest on the left, from zero
/// to `top`. `name` says in words what it shows and stands above it; the
/// value under the pointer is shown beside it.
pub fn chart(
    ui: &mut egui::Ui,
    name: &str,
    samples: &[f64],
    top: f64,
    amount: impl Fn(f64) -> String,
) -> egui::Response {
    let step = 1.0 / (ide_core::services::MAX_SAMPLES - 1) as f32;
    let last = samples.len().saturating_sub(1);
    let points: Vec<(f32, Option<f64>)> = (samples.iter().enumerate())
        .map(|(i, v)| (1.0 - step * (last - i) as f32, Some(*v)))
        .collect();
    timeline(ui, name, &points, top, amount)
}

/// [`chart`] of samples at their own times: each has its place from the
/// left (0) to the right (1), and one without a value breaks the line.
pub fn timeline(
    ui: &mut egui::Ui,
    name: &str,
    points: &[(f32, Option<f64>)],
    top: f64,
    amount: impl Fn(f64) -> String,
) -> egui::Response {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    ui.add(egui::Label::new(egui::RichText::new(name).color(c.text)).wrap());
    let size = egui::vec2(
        ui.available_width().min(t.sizes.list_max),
        2.0 * t.sizes.row, // not a size: two rows
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::GraphicsObject, true, name));
    let line = egui::Stroke::new(t.shape.border, c.border);
    let painter = ui.painter_at(rect.expand(t.spacing.xs));
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], line);
    let top = if top > 0.0 { top } else { 1.0 };
    let at = |x: f32, value: f64| {
        let part = (value / top).clamp(0.0, 1.0) as f32;
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.bottom() - part * rect.height(),
        )
    };
    let stroke = egui::Stroke::new(2.0, c.accent); // not a size: a line of a chart
    for run in points.split(|(_, value)| value.is_none()) {
        let run: Vec<egui::Pos2> = (run.iter())
            .filter_map(|(x, value)| Some(at(*x, (*value)?)))
            .collect();
        match run.as_slice() {
            [] => {}
            [one] => {
                painter.circle_filled(*one, t.spacing.xs, c.accent);
            }
            _ => {
                painter.add(egui::Shape::line(run, stroke));
            }
        }
    }
    let nearest = response.hover_pos().and_then(|p| {
        let near = |x: f32| (rect.left() + x * rect.width() - p.x).abs();
        (points.iter())
            .filter_map(|(x, value)| Some((*x, (*value)?)))
            .min_by(|a, b| near(a.0).total_cmp(&near(b.0)))
    });
    if let Some((x, value)) = nearest {
        let on = at(x, value);
        painter.line_segment(
            [
                egui::pos2(on.x, rect.top()),
                egui::pos2(on.x, rect.bottom()),
            ],
            line,
        );
        painter.circle_filled(on, t.spacing.xs, c.accent);
        return response.on_hover_text_at_pointer(amount(value));
    }
    response
}

/// What a tree row asks for after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
}

/// A row of a tree tool window (Search, Problems): one row high, the
/// selected and hovered looks, the focus ring, a tree item to a screen
/// reader (level, expanded, selected). Only the tab stop (the selected
/// row, else the first) takes focus with Tab; arrows and Enter on the
/// focused row come back as a [`TreeKey`].
pub struct TreeRow {
    pub response: egui::Response,
    pub rect: egui::Rect,
    pub key: Option<TreeKey>,
}

#[allow(clippy::too_many_arguments)]
pub fn tree_row(
    ui: &mut egui::Ui,
    id: egui::Id,
    height: f32,
    name: &str,
    level: usize,
    expanded: Option<bool>,
    selected: bool,
    tab_stop: bool,
) -> TreeRow {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let mut response = ui.interact(
        rect,
        id,
        if tab_stop {
            Sense::click() | Sense::FOCUSABLE
        } else {
            Sense::CLICK
        },
    );
    response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, name));
    ui.ctx().accesskit_node_builder(response.id, |b| {
        b.set_level(level);
        if let Some(e) = expanded {
            b.set_expanded(e);
        }
        b.set_selected(selected);
    });
    if selected {
        ui.painter().rect_filled(rect, 0.0, c.selection);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, c.hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(t.shape.border),
            0.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    if response.clicked() {
        response.request_focus();
    }
    let mut key = None;
    if response.has_focus() {
        keep_keys(ui, response.id, false);
        let keys = [
            (Key::ArrowDown, TreeKey::Down),
            (Key::ArrowUp, TreeKey::Up),
            (Key::ArrowRight, TreeKey::Right),
            (Key::ArrowLeft, TreeKey::Left),
            (Key::Enter, TreeKey::Enter),
        ];
        key = ui.input_mut(|input| {
            keys.iter()
                .find_map(|(k, nav)| input.consume_key(Modifiers::NONE, *k).then_some(*nav))
        });
    }
    if key == Some(TreeKey::Enter) {
        // To egui this is a click as well, and a group would open and close
        // at once.
        let click = egui::response::Flags::FAKE_PRIMARY_CLICKED;
        response.flags.remove(click);
    }
    TreeRow {
        response,
        rect,
        key,
    }
}

/// Commands extensions add to a menu, after the surface's own entries
/// (NF-022): their titles as the core registered
/// them, disabled where the surface's scene does not hold their context.
/// The id of the one clicked.
pub fn contributed_entries(
    ui: &mut egui::Ui,
    entries: &[ide_workbench::model::commands::Entry],
) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let mut clicked = None;
    for e in entries {
        if ui
            .add_enabled(e.enabled, egui::Button::new(&e.label))
            .clicked()
        {
            clicked = Some(e.id.clone());
            ui.close();
        }
    }
    clicked
}

/// The height of a list or tree row: the row size token, or the body text
/// with padding when that is taller.
pub fn row_height(ui: &egui::Ui) -> f32 {
    let t = style::tokens(ui.ctx());
    t.sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round())
}

/// Paint `texts` left to right in a row's rect, after `indent`, through
/// the editor view's text engine (any script); what does not fit is left
/// out.
pub fn paint_texts(
    ui: &egui::Ui,
    labels: &mut Labels,
    rect: egui::Rect,
    indent: f32,
    texts: &[(&str, egui::Color32)],
) {
    let t = style::tokens(ui.ctx());
    let mid = rect.center().y;
    let mut x = rect.left() + t.spacing.s + indent;
    for (text, color) in texts {
        let room = rect.right() - x - t.spacing.s;
        if room < t.spacing.m {
            break;
        }
        let l = labels.lay(ui.ctx(), text, *color, room);
        let s = Labels::size(ui.ctx(), &l);
        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
        x += s.x + t.spacing.m;
    }
}
