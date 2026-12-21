//! The References tool window (NF-019; it was an egui list): the core's
//! references grouped by file on the shared tree rows, every path and
//! line laid out by the editor view, keyboard selection, folding and
//! Enter to open. The model is `ide_workbench::model::references`.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::semantics::ResultClass;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::references::{References, ReferencesView, Row, row_key};

use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

/// What the window asks the app for.
pub enum ReferencesAction {
    /// Go to entry `index` of the core's list.
    Open(usize),
    Close,
}

fn row_id(row: Row, view: &ReferencesView) -> egui::Id {
    egui::Id::unique(("sorite-references-row", row_key(row, view)))
}

/// A path relative to its workspace folder.
fn shown(ide: &Ide, path: &std::path::Path) -> String {
    match ide.owner_root(path) {
        Some(w) => path
            .strip_prefix(w.root())
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned(),
        None => path.display().to_string(),
    }
}

/// A file row's words: the project first when the list spans several,
/// and the class when the results are not exact (they are kept apart).
fn group_label(g: &ide_workbench::model::references::Group, projects: usize) -> String {
    let mut text = match (&g.project, projects > 1) {
        (Some(project), true) => format!("{project} \u{b7} {}", g.shown),
        _ => g.shown.clone(),
    };
    if g.class != ResultClass::Exact {
        text.push_str(&format!(" ({})", g.class.label()));
    }
    if let Some(relation) = &g.relation {
        text.push_str(&format!(" \u{b7} cross-language: {relation}"));
    }
    text
}

pub fn show(
    ui: &mut egui::Ui,
    model: &mut References,
    labels: &mut Labels,
    ide: &Ide,
) -> Option<ReferencesAction> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let Some(list) = ide.locations().filter(|l| l.references) else {
        let text = "No references. Use Find References (Shift+F12) on a symbol.";
        let r = ui.label(egui::RichText::new(text).color(c.muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
        return None;
    };
    let view = model.view(list, |p| shown(ide, p));
    let mut action = None;

    // Header: what was looked for, how much was found, and Close.
    ui.horizontal(|ui| {
        let room = (ui.available_width() - t.sizes.icon_button * 2.0).max(t.spacing.m);
        let laid = labels.lay(ui.ctx(), &view.title, c.strong, room);
        let size = Labels::size(ui.ctx(), &laid);
        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
        labels.paint(ui.painter(), rect.min, &laid);
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &view.title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::button(ui, Icon::Close, "Close References").clicked() {
                action = Some(ReferencesAction::Close);
            }
        });
    });
    let summary = view.summary();
    let r = ui.label(egui::RichText::new(&summary).color(c.muted));
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &summary));
    // What the list is missing or does not follow, said beside it.
    for note in &view.notes {
        let r = ui.label(egui::RichText::new(note).color(c.muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, note));
    }
    if view.rows.is_empty() {
        return action;
    }

    let selected = model.selected_index(&view);
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let icon = t.sizes.icon;
    let mut key: Option<(Row, TreeKey)> = None;
    let mut click: Option<Row> = None;
    let mut fold: Option<Row> = None;
    egui::ScrollArea::vertical()
        .id_salt("references-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, view.rows.len(), |ui, range| {
            for i in range {
                let row = view.rows[i];
                let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                let (name, level, expanded) = match row {
                    Row::File { group, expanded } => {
                        let g = &view.groups[group];
                        let n = g.items.len();
                        (
                            format!(
                                "{} {n} {}",
                                group_label(g, view.projects),
                                if n == 1 { "reference" } else { "references" }
                            ),
                            1,
                            Some(expanded),
                        )
                    }
                    Row::Item { item, .. } => {
                        let it = &list.items[item];
                        (
                            format!(
                                "Line {}: {}",
                                it.position.line + 1,
                                it.preview.as_deref().unwrap_or("").trim()
                            ),
                            2,
                            None,
                        )
                    }
                };
                let r = components::tree_row(
                    ui,
                    row_id(row, &view),
                    row_h,
                    &name,
                    level,
                    expanded,
                    Some(i) == selected,
                    tab_stop,
                );
                let mid = r.rect.center().y;
                match row {
                    Row::File { group, expanded } => {
                        let g = &view.groups[group];
                        let at = egui::Rect::from_min_size(
                            egui::pos2(r.rect.left() + t.spacing.s, mid - icon / 2.0),
                            egui::vec2(icon, icon),
                        );
                        icons::paint(
                            ui.painter(),
                            at,
                            if expanded { Icon::Down } else { Icon::Chevron },
                            c.muted,
                        );
                        if ui
                            .interact(at, r.response.id.with("fold"), egui::Sense::CLICK)
                            .clicked()
                        {
                            fold = Some(row);
                        }
                        let mut x = at.right() + t.spacing.s;
                        let count = g.items.len().to_string();
                        let count_l = labels.lay(ui.ctx(), &count, c.muted, row_h * 4.0);
                        let count_w = Labels::size(ui.ctx(), &count_l).x;
                        let room =
                            (r.rect.right() - x - count_w - t.spacing.m * 2.0).max(t.spacing.m);
                        let text = group_label(g, view.projects);
                        let colour = if g.class == ResultClass::Exact {
                            c.text
                        } else {
                            c.muted
                        };
                        let l = labels.lay(ui.ctx(), &text, colour, room);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x += s.x + t.spacing.m;
                        let cs = Labels::size(ui.ctx(), &count_l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - cs.y / 2.0), &count_l);
                    }
                    Row::Item { item, .. } => {
                        let it = &list.items[item];
                        let mut x = r.rect.left() + t.spacing.s + icon + t.sizes.indent;
                        let line = format!("{}", it.position.line + 1);
                        let l = labels.lay(ui.ctx(), &line, c.muted, row_h * 4.0);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x += s.x + t.spacing.m;
                        let preview = it.preview.as_deref().unwrap_or("").trim();
                        let room = r.rect.right() - x - t.spacing.s;
                        if !preview.is_empty() && room > t.spacing.m {
                            let l = labels.lay(ui.ctx(), preview, c.text, room);
                            let s = Labels::size(ui.ctx(), &l);
                            labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        }
                    }
                }
                if r.response.clicked() {
                    click = Some(row);
                }
                if let Some(k) = r.key {
                    key = Some((row, k));
                }
            }
        });
    if let Some(Row::File { group, .. }) = fold {
        model.toggle_file(&view.groups[group].path.clone());
    } else if let Some(row) = click {
        ui.ctx().request_repaint();
        match row {
            Row::Item { .. } => {
                if let Some(i) = model.activate(row, &view) {
                    action = Some(ReferencesAction::Open(i));
                }
            }
            Row::File { .. } => model.select(row, &view),
        }
    }
    if let Some((row, k)) = key {
        if selected.is_none() {
            model.select(row, &view);
        }
        match k {
            TreeKey::Down => model.move_selection(1, &view),
            TreeKey::Up => model.move_selection(-1, &view),
            TreeKey::Left => model.expand_selected(false, &view),
            TreeKey::Right => model.expand_selected(true, &view),
            TreeKey::Enter => {
                if let Some(row) = model.selected_row(&view)
                    && let Some(i) = model.activate(row, &view)
                {
                    action = Some(ReferencesAction::Open(i));
                }
            }
        }
        if k != TreeKey::Enter {
            ui.ctx().request_repaint();
            let view = model.view(list, |p| shown(ide, p));
            if let Some(row) = model.selected_row(&view) {
                ui.memory_mut(|m| m.request_focus(row_id(row, &view)));
            }
        }
    }
    action
}
