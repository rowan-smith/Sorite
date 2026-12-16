//! A read-only text view drawn by the editor view (NF-016): task output
//! and other tool output. Selection, copy, scrolling, Ctrl+click on links
//! and the screen-reader text tree; the text comes from a `Source`.

use eframe::egui::{self, Event, Pos2, Sense, Vec2};
use ide_editor_view::{A11yLimits, Action, Source, View};
use ide_workbench::model::terminal::{LinkTarget, links};

use crate::editor_host::Host;
use crate::present::Target;

/// A new read-only view: no line numbers, no current-line tint.
pub fn new_view() -> View {
    let mut view = View::new();
    view.set_line_numbers(false);
    view.set_current_line(false);
    view.set_mark_columns(0);
    view.set_sticky(false);
    view.set_wrap(false);
    view
}

/// Draw `src` in the rest of `ui`. `follow` keeps the end in view while
/// nothing is selected and the person has not scrolled up. Returns the
/// link the person Ctrl+clicked (web links open in the browser here).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    host: &mut Host,
    view: &mut View,
    src: &dyn Source,
    line_text: &dyn Fn(usize) -> String,
    label: &str,
    slot: usize,
    follow: &mut bool,
) -> Option<LinkTarget> {
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let widget_id = response.id;
    let origin = Pos2::new((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
    let size = Vec2::new((rect.width() * ppp).floor(), (rect.height() * ppp).floor());
    let to_view = |p: Pos2| (p.x * ppp - origin.x, p.y * ppp - origin.y);
    view.set_size(size.x, size.y);
    let shared = host.shared.as_mut()?;
    let mut opened = None;

    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    let modifiers = ui.input(|i| i.modifiers);
    if let Some(p) = response.interact_pointer_pos() {
        let (x, y) = to_view(p);
        if response.drag_started() || response.clicked() {
            let link = modifiers
                .command
                .then(|| {
                    let pos = view.pos_at(shared, src, x, y)?;
                    links(&line_text(pos.line))
                        .into_iter()
                        .find(|l| l.bytes.contains(&pos.byte))
                        .map(|l| l.target)
                })
                .flatten();
            match link {
                Some(target) if response.clicked() => match target {
                    LinkTarget::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                    file => opened = Some(file),
                },
                Some(_) => {}
                None => {
                    *follow = false;
                    let clicks = if response.double_clicked() { 2 } else { 1 };
                    view.act(
                        shared,
                        src,
                        Action::Press {
                            x,
                            y,
                            extend: modifiers.shift,
                            add: false,
                            clicks,
                        },
                    );
                }
            }
        } else if response.dragged() {
            view.act(shared, src, Action::Drag { x, y });
        }
    }
    if response.drag_stopped() {
        view.act(shared, src, Action::Release { copy: false });
    }
    if response.hovered() && modifiers.command {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.contains_pointer() {
        let scroll = ui.input(|i| i.smooth_scroll_delta);
        if scroll != Vec2::ZERO {
            if scroll.y > 0.0 {
                *follow = false;
            }
            view.act(
                shared,
                src,
                Action::Scroll {
                    dx: -scroll.x * ppp,
                    dy: -scroll.y * ppp,
                },
            );
        }
    }
    if response.has_focus() {
        let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
        if copy {
            let (clip, _) = view.copy(src);
            ctx.copy_text(clip.text);
        }
        if ui.input(|i| i.key_pressed(egui::Key::A) && i.modifiers.command) {
            view.act(shared, src, Action::SelectAll);
        }
    }
    let lines = src.len_lines();
    if view.visible_lines().end >= lines {
        // Scrolled to the end: follow new output again.
        *follow = true;
    }
    if *follow {
        let rows = (size.y / shared.style.row_h).floor().max(1.0) as usize;
        view.scroll_to_line(lines.saturating_sub(rows));
    }

    let painter = ui.painter_at(rect);
    host.draw(
        &painter,
        view,
        src,
        Target {
            origin,
            size: [size.x as u32, size.y as u32],
            ppp,
            slot,
        },
        false,
    );
    let shared = host.shared.as_mut()?;
    let tree = ctx
        .accesskit_node_builder(widget_id, |_| ())
        .map(|()| view.a11y_tree(shared, src, &A11yLimits::default()));
    match &tree {
        Some(tree) => {
            crate::editor_host::publish_text(ui, widget_id, rect, origin, ppp, tree, label)
        }
        None => {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, label)
            });
        }
    }
    opened
}
