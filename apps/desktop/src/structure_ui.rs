//! The Structure tool window (NF-014): draws the toolkit-free model of
//! `ide_workbench::model::structure` and forwards clicks and keys. Symbol
//! names are laid out by the editor view's text engine (they come from
//! the language server).

use eframe::egui::{self, Key as EKey, Sense};
use eframe::egui::{Role, WidgetInfo};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::semantics::Outline;
use ide_workbench::model::structure::{Go, Key, Row, Structure};

use crate::components;
use crate::icons;
use crate::labels::Labels;
use crate::style;

/// Draw the tool window: a filter, the follow-caret toggle, and the tree.
pub fn show(
    ui: &mut egui::Ui,
    model: &mut Structure,
    labels: &mut Labels,
    outline: Option<&Outline>,
    caret: Option<usize>,
) -> Option<Go> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let width = ui.available_width() - t.sizes.icon_button - ui.spacing().item_spacing.x;
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter symbols")
                .desired_width(width.max(t.sizes.field_narrow)),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter symbols"));
        components::icon_toggle(ui, Icon::Target, "Follow caret", &mut model.follow);
    });
    let rows = match model.rows(outline, caret) {
        Ok(rows) => rows,
        Err(empty) => {
            ui.weak(empty.text());
            return None;
        }
    };
    let outline = outline?;
    if outline.truncated {
        ui.weak("The outline is cut short: the file has too many symbols.");
    }
    let selected = model.selected(outline, &rows);
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let icon = t.sizes.icon;
    let mut go = None;
    let mut toggle: Option<Row> = None;
    let mut click: Option<Row> = None;
    let mut key: Option<Key> = None;
    egui::ScrollArea::vertical()
        .id_salt("structure")
        .auto_shrink(false)
        .show_rows(ui, row_h, rows.len(), |ui, range| {
            for i in range {
                let row = &rows[i];
                // One tab stop: the selected row, else the first.
                let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::hover());
                let id = egui::Id::unique(("sorite-structure-row", row.symbol, &row.name));
                let response = ui.interact(
                    rect,
                    id,
                    if tab_stop {
                        Sense::click() | Sense::FOCUSABLE
                    } else {
                        Sense::CLICK
                    },
                );
                let label = format!("{} {}", row.kind, row.name);
                response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &label));
                ui.ctx().accesskit_node_builder(response.id, |b| {
                    b.set_level(row.depth + 1);
                    if row.parent {
                        b.set_expanded(!row.folded);
                    }
                    b.set_selected(Some(i) == selected);
                });
                if Some(i) == selected {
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
                let x0 = rect.left() + t.spacing.s + row.depth as f32 * t.sizes.indent;
                if row.parent {
                    let at = egui::Rect::from_min_size(
                        egui::pos2(x0, rect.center().y - icon / 2.0),
                        egui::vec2(icon, icon),
                    );
                    let glyph = if row.folded {
                        Icon::Chevron
                    } else {
                        Icon::Down
                    };
                    icons::paint(ui.painter(), at, glyph, c.muted);
                    let hit = ui.interact(at, id.with("fold"), Sense::CLICK);
                    if hit.clicked() {
                        toggle = Some(row.clone());
                    }
                }
                let mut x = x0 + icon + t.spacing.s;
                let weak = c.muted;
                let room = (rect.right() - x - t.spacing.s).max(t.spacing.m);
                let color = if row.current { c.accent } else { c.text };
                let name = labels.lay(ui.ctx(), &row.name, color, room);
                let size = Labels::size(ui.ctx(), &name);
                labels.paint(
                    ui.painter(),
                    egui::pos2(x, rect.center().y - size.y / 2.0),
                    &name,
                );
                x += size.x + t.spacing.m;
                for note in [row.detail.as_deref().unwrap_or(""), row.kind] {
                    let room = rect.right() - x - t.spacing.s;
                    if note.is_empty() || room < t.spacing.m {
                        continue;
                    }
                    let l = labels.lay(ui.ctx(), note, weak, room);
                    let s = Labels::size(ui.ctx(), &l);
                    labels.paint(ui.painter(), egui::pos2(x, rect.center().y - s.y / 2.0), &l);
                    x += s.x + t.spacing.m;
                }
                if response.clicked() {
                    response.request_focus();
                    click = Some(row.clone());
                }
                if response.has_focus() {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            response.id,
                            egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                    let keys = [
                        (EKey::ArrowDown, Key::Down),
                        (EKey::ArrowUp, Key::Up),
                        (EKey::ArrowRight, Key::Right),
                        (EKey::ArrowLeft, Key::Left),
                        (EKey::Home, Key::Home),
                        (EKey::End, Key::End),
                        (EKey::Enter, Key::Enter),
                    ];
                    key = ui.input_mut(|input| {
                        keys.iter().find_map(|(k, nav)| {
                            input.consume_key(egui::Modifiers::NONE, *k).then_some(*nav)
                        })
                    });
                }
            }
        });
    if let Some(row) = toggle {
        model.toggle(outline, &row);
    } else if let Some(row) = click {
        model.follow = false;
        go = Some(model.click(outline, &row));
    }
    if let Some(k) = key {
        model.follow = false;
        go = model.key(outline, &rows, k).or(go);
        // The selection moved: keep the keyboard on the tree's tab stop.
        ui.ctx().request_repaint();
        let rows = model.rows(Some(outline), caret).unwrap_or_default();
        if let Some(i) = model.selected(outline, &rows) {
            let id = egui::Id::unique(("sorite-structure-row", rows[i].symbol, &rows[i].name));
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    go
}
