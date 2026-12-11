//! The Explorer drawn from `ide_workbench::model::explorer` (NF-012).
//!
//! The model owns expansion, focus and the flattened rows; this draws the
//! rows in view (virtualised), lays names out with the editor view's
//! layout, and forwards clicks and keys. Rows are a tree for assistive
//! technology: tree items with their level and expanded state, and one
//! focusable row (the focused one), as a roving tab stop.

use eframe::egui::{self, Color32, Key as EKey, Role, Sense, WidgetInfo};
use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_workbench::model::explorer::{Explorer, Key, Nav, Row, Run};

use crate::labels::Labels;

pub enum ExplorerAction {
    Open(Key),
    NewFile(Key),
    NewFolder(Key),
    Rename(Key),
    Delete(Key),
    Duplicate(Key),
    Transfer(Key, bool),
    CopyPath(Key),
    /// A workspace folder's own menu (multi-root): trust, sharing, order,
    /// removal.
    Root(ide_workbench::model::roots::RootAction<ide_core::workspace::RootId>),
}

const INDENT: f32 = 14.0;

/// The menu of a row (`Explorer.tsx` entry menu): where new entries go is
/// the folder itself, or a file's folder.
fn row_menu(ui: &mut egui::Ui, ide: &Ide, row: &Row, actions: &mut Vec<ExplorerAction>) {
    let dir = if row.folder {
        row.key.clone()
    } else {
        row.key.parent().unwrap_or_else(|| row.key.clone())
    };
    if ui.button("New File…").clicked() {
        actions.push(ExplorerAction::NewFile(dir.clone()));
        ui.close();
    }
    if ui.button("New Folder…").clicked() {
        actions.push(ExplorerAction::NewFolder(dir));
        ui.close();
    }
    if row.key.rel.is_empty() {
        // A folder of a multi-root workspace: its own state and order.
        let roots = ide_workbench::model::explorer::root_rows(ide);
        if let Some(me) = roots.iter().find(|r| r.id == row.key.root) {
            ui.separator();
            for (label, enabled, action) in ide_workbench::model::roots::root_menu(&roots, me) {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    actions.push(ExplorerAction::Root(action));
                    ui.close();
                }
            }
        }
        return;
    }
    ui.separator();
    if ui.button("Rename…").clicked() {
        actions.push(ExplorerAction::Rename(row.key.clone()));
        ui.close();
    }
    if ui.button("Duplicate").clicked() {
        actions.push(ExplorerAction::Duplicate(row.key.clone()));
        ui.close();
    }
    if ui.button("Move To…").clicked() {
        actions.push(ExplorerAction::Transfer(row.key.clone(), false));
        ui.close();
    }
    if ui.button("Copy To…").clicked() {
        actions.push(ExplorerAction::Transfer(row.key.clone(), true));
        ui.close();
    }
    if ui.button("Delete…").clicked() {
        actions.push(ExplorerAction::Delete(row.key.clone()));
        ui.close();
    }
    ui.separator();
    if ui.button("Copy Path").clicked() {
        actions.push(ExplorerAction::CopyPath(row.key.clone()));
        ui.close();
    }
}

fn row_id(key: &Key) -> egui::Id {
    egui::Id::unique(("sorite-explorer-row", key.root.0, &key.rel))
}

/// Draw the tree. The host has called `model.refresh` this frame.
pub fn show(
    ui: &mut egui::Ui,
    ide: &Ide,
    model: &mut Explorer,
    labels: &mut Labels,
    active: Option<DocumentId>,
    vcs_colors: &dyn Fn(&str) -> Color32,
) -> Vec<ExplorerAction> {
    let mut actions = Vec::new();
    let row_h = (ui.text_style_height(&egui::TextStyle::Body) + 6.0).round();
    let focus_index = model.focus_index(ide);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("explorer")
        .auto_shrink(false);
    // Keep a row that keys moved to in view.
    let scroll_id = ui.make_persistent_id(egui::IdSalt::new("explorer"));
    if model.focus_requested
        && let Some(i) = focus_index
    {
        let state = egui::scroll_area::State::load(ui.ctx(), scroll_id);
        let height = ui.available_height().max(row_h);
        let top = i as f32 * row_h;
        let offset = state.map_or(0.0, |s| s.clamped_offset().y);
        if top < offset {
            scroll = scroll.vertical_scroll_offset(top);
        } else if top + row_h > offset + height {
            scroll = scroll.vertical_scroll_offset(top + row_h - height);
        }
    }
    let mut toggles = Vec::new();
    let mut focus_to = None;
    let want_focus = std::mem::take(&mut model.focus_requested);
    let tree_rect = ui.available_rect_before_wrap();
    scroll.show_rows(ui, row_h, model.len(), |ui, range| {
        for i in range {
            let Some(row) = model.row(ide, i, active) else {
                continue;
            };
            // One row is a tab stop: the focused one, else the first.
            let tab_stop =
                row.focused || (focus_index.is_none() && i == 0) || Some(i) == focus_index;
            let sense = if tab_stop {
                Sense::click()
            } else {
                Sense::CLICK
            };
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::hover());
            let response = ui.interact(rect, row_id(&row.key), sense);
            if want_focus && row.focused {
                response.request_focus();
            }
            let visuals = ui.visuals();
            if row.active {
                ui.painter()
                    .rect_filled(rect, 0.0, visuals.selection.bg_fill.gamma_multiply(0.6));
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(1.0),
                    0.0,
                    visuals.selection.stroke,
                    egui::StrokeKind::Inside,
                );
            }
            let text_color = if row.ignored {
                visuals.weak_text_color()
            } else {
                visuals.text_color()
            };
            let x0 = rect.left() + 6.0 + row.depth as f32 * INDENT;
            // Twisty: a painted triangle (no glyph needed).
            if row.folder {
                let c = egui::pos2(x0 + 5.0, rect.center().y);
                let points = if row.expanded {
                    vec![
                        c + egui::vec2(-4.0, -2.0),
                        c + egui::vec2(4.0, -2.0),
                        c + egui::vec2(0.0, 3.0),
                    ]
                } else {
                    vec![
                        c + egui::vec2(-2.0, -4.0),
                        c + egui::vec2(3.0, 0.0),
                        c + egui::vec2(-2.0, 4.0),
                    ]
                };
                ui.painter().add(egui::Shape::convex_polygon(
                    points,
                    visuals.weak_text_color(),
                    egui::Stroke::NONE,
                ));
            }
            let mut x = x0 + 14.0;
            let room = (rect.right() - x - 24.0).max(8.0);
            let name = labels.lay(ui.ctx(), &row.name, text_color, room);
            let size = Labels::size(ui.ctx(), &name);
            labels.paint(
                ui.painter(),
                egui::pos2(x, rect.center().y - size.y / 2.0),
                &name,
            );
            x += size.x + 6.0;
            let mut note = |text: &str, color: Color32, x: &mut f32| {
                let room = (rect.right() - *x - 4.0).max(0.0);
                if room < 8.0 {
                    return;
                }
                let l = labels.lay(ui.ctx(), text, color, room);
                let s = Labels::size(ui.ctx(), &l);
                labels.paint(
                    ui.painter(),
                    egui::pos2(*x, rect.center().y - s.y / 2.0),
                    &l,
                );
                *x += s.x + 6.0;
            };
            let weak = visuals.weak_text_color();
            if row.symlink {
                note("(link)", weak, &mut x);
            }
            if !row.root_badge.is_empty() {
                note(&format!("({})", row.root_badge), weak, &mut x);
            }
            if row.dirty {
                note("•", text_color, &mut x);
            }
            if row.loading {
                note("Loading…", weak, &mut x);
            } else if let Some(error) = &row.error {
                note(error, visuals.warn_fg_color, &mut x);
            } else if row.expanded && row.omitted > 0 {
                note(&format!("{} more not shown", row.omitted), weak, &mut x);
            }
            if let Some(badge) = &row.vcs {
                let l = labels.lay(ui.ctx(), badge.mark, vcs_colors(badge.change), 24.0);
                let s = Labels::size(ui.ctx(), &l);
                labels.paint(
                    ui.painter(),
                    egui::pos2(rect.right() - s.x - 8.0, rect.center().y - s.y / 2.0),
                    &l,
                );
            }
            let accessible = row.accessible_name();
            response.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &accessible));
            ui.ctx().accesskit_node_builder(response.id, |b| {
                b.set_level(row.depth + 1);
                if row.folder {
                    b.set_expanded(row.expanded);
                }
                b.set_selected(row.active);
            });
            let label = ide
                .roots()
                .iter()
                .find(|r| r.id() == row.key.root)
                .filter(|_| ide.roots().len() > 1)
                .map(|r| r.label().to_string());
            let response = response.on_hover_ui(|ui| {
                labels.show(
                    ui,
                    &row.tooltip(label.as_deref()),
                    ui.visuals().text_color(),
                );
            });
            if response.clicked() {
                // A click puts keyboard focus on the row, as in the WebView.
                response.request_focus();
                focus_to = Some(row.key.clone());
                if row.folder {
                    toggles.push(row.key.clone());
                } else {
                    actions.push(ExplorerAction::Open(row.key.clone()));
                }
            }
            response.context_menu(|ui| row_menu(ui, ide, &row, &mut actions));
            // Keys on the focused row.
            if response.has_focus() {
                // Arrows belong to the tree, not to egui's focus movement.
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
                let page = ((tree_rect.height() / row_h) as usize).max(1);
                let keys = [
                    (EKey::ArrowDown, Nav::Down),
                    (EKey::ArrowUp, Nav::Up),
                    (EKey::ArrowRight, Nav::Right),
                    (EKey::ArrowLeft, Nav::Left),
                    (EKey::Home, Nav::Home),
                    (EKey::End, Nav::End),
                    (EKey::PageDown, Nav::PageDown(page)),
                    (EKey::PageUp, Nav::PageUp(page)),
                    (EKey::Enter, Nav::Enter),
                ];
                let pressed = ui.input_mut(|input| {
                    keys.iter().find_map(|(k, nav)| {
                        input.consume_key(egui::Modifiers::NONE, *k).then_some(*nav)
                    })
                });
                let menu_key =
                    ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, EKey::F10));
                if let Some(nav) = pressed.or(menu_key.then_some(Nav::Menu)) {
                    model.set_focus(ide, row.key.clone());
                    match model.nav(ide, nav) {
                        Run::Open(key) => actions.push(ExplorerAction::Open(key)),
                        Run::Menu(_) => {
                            egui::Popup::open_id(
                                ui.ctx(),
                                egui::Popup::default_response_id(&response),
                            );
                        }
                        Run::Moved | Run::Nothing => {}
                    }
                }
            }
        }
    });
    if let Some(key) = focus_to {
        model.set_focus(ide, key);
    }
    for key in toggles {
        model.toggle(&key, None);
    }
    actions
}
