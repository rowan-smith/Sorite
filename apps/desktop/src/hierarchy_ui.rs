//! The Hierarchy tool window (P4-012): draws the toolkit-free model of
//! `ide_workbench::model::hierarchy` over the core's tree, and forwards
//! clicks and keys. Expanding a node asks the core for its next level.

use eframe::egui::{self, Key as EKey, Role, Sense, WidgetInfo};
use ide_core::semantics::HierarchyTree;
use ide_workbench::model::hierarchy::{Go, HierarchyView, Row};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::structure::Key;

use crate::icons;
use crate::labels::Labels;
use crate::style;

/// What the header asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Header {
    Reverse,
    /// Show what it found as a graph.
    Graph,
    Close,
}

/// Draw the window. Returns where to go and a header action.
pub fn show(
    ui: &mut egui::Ui,
    model: &mut HierarchyView,
    labels: &mut Labels,
    tree: Option<&HierarchyTree>,
    graph: bool,
) -> (Option<Go>, Option<Header>) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let Some(tree) = tree else {
        ui.weak(ide_workbench::model::hierarchy::Empty::NoTree.text());
        return (None, None);
    };
    model.sync(tree);
    let mut header = None;
    ui.horizontal(|ui| {
        ui.strong(tree.title());
        ui.weak(format!("from {}", tree.server));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::button(ui, Icon::Close, "Close Hierarchy").clicked() {
                header = Some(Header::Close);
            }
            let other = match tree.kind {
                ide_core::semantics::Hierarchy::IncomingCalls => "Show Callees",
                ide_core::semantics::Hierarchy::OutgoingCalls => "Show Callers",
                ide_core::semantics::Hierarchy::Supertypes => "Show Subtypes",
                ide_core::semantics::Hierarchy::Subtypes => "Show Supertypes",
            };
            if ui.button(other).clicked() {
                header = Some(Header::Reverse);
            }
            if graph && ui.button("Show as Graph").clicked() {
                header = Some(Header::Graph);
            }
        });
    });
    if let Some(note) = &tree.context {
        ui.weak(note);
    }
    if tree.full {
        ui.weak("The hierarchy reached its size limit: deeper levels are not kept.");
    }
    let rows = match model.rows(tree) {
        Ok(rows) => rows,
        Err(empty) => {
            ui.weak(empty.text());
            return (None, header);
        }
    };
    let selected = model
        .selected
        .and_then(|s| rows.iter().position(|r| r.node == s));
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let icon = t.sizes.icon;
    let mut toggle: Option<usize> = None;
    let mut open: Option<usize> = None;
    let mut key: Option<Key> = None;
    egui::ScrollArea::vertical()
        .id_salt("hierarchy")
        .auto_shrink(false)
        .show_rows(ui, row_h, rows.len(), |ui, range| {
            for i in range {
                let row: &Row = &rows[i];
                let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::hover());
                let id = egui::Id::unique(("sorite-hierarchy-row", row.node));
                let response = ui.interact(
                    rect,
                    id,
                    if tab_stop {
                        Sense::click() | Sense::FOCUSABLE
                    } else {
                        Sense::click()
                    },
                );
                let label = match &row.note {
                    Some(note) => format!("{}, {}, {note}", row.name, row.detail),
                    None => format!("{}, {}", row.name, row.detail),
                };
                response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &label));
                ui.ctx().accesskit_node_builder(response.id, |b| {
                    b.set_level(row.depth + 1);
                    if row.expandable {
                        b.set_expanded(row.expanded);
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
                if row.expandable {
                    let at = egui::Rect::from_min_size(
                        egui::pos2(x0, rect.center().y - icon / 2.0),
                        egui::vec2(icon, icon),
                    );
                    let glyph = if row.expanded {
                        Icon::Down
                    } else {
                        Icon::Chevron
                    };
                    icons::paint(ui.painter(), at, glyph, c.muted);
                    if ui.interact(at, id.with("fold"), Sense::click()).clicked() {
                        toggle = Some(row.node);
                    }
                }
                let mut x = x0 + icon + t.spacing.s;
                for (text, color) in [
                    (row.name.as_str(), c.text),
                    (row.detail.as_str(), c.muted),
                    (row.note.as_deref().unwrap_or(""), c.accent),
                ] {
                    let room = rect.right() - x - t.spacing.s;
                    if text.is_empty() || room < t.spacing.m {
                        continue;
                    }
                    let l = labels.lay(ui.ctx(), text, color, room);
                    let s = Labels::size(ui.ctx(), &l);
                    labels.paint(ui.painter(), egui::pos2(x, rect.center().y - s.y / 2.0), &l);
                    x += s.x + t.spacing.m;
                }
                if response.double_clicked() {
                    open = Some(row.node);
                } else if response.clicked() {
                    response.request_focus();
                    model.selected = Some(row.node);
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
    let mut go = None;
    if let Some(node) = toggle {
        go = model.toggle(tree, node);
    } else if let Some(node) = open {
        go = model.open(tree, node);
    }
    if let Some(k) = key {
        go = model.key(tree, &rows, k).or(go);
        ui.ctx().request_repaint();
        if let Some(node) = model.selected {
            ui.memory_mut(|m| m.request_focus(egui::Id::unique(("sorite-hierarchy-row", node))));
        }
    }
    (go, header)
}
