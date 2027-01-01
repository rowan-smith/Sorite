//! The TODO Explorer tool window (P4E-035): draws the rows of
//! `ide_workbench::model::markers` on the shared tree rows. The core reads
//! files only while this window is shown, because only this asks it to.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::contracts::decorations::Urgency;
use ide_core::markers::{Marker, MarkerChange, MarkersState};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::markers::{GroupBy, MarkersModel, Row};

use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

enum Act {
    Refresh,
    Open(usize),
    Change(usize, MarkerChange),
}

fn row_id(model: &MarkersModel, row: Row, markers: &[Marker]) -> egui::Id {
    match row {
        Row::Group { group, .. } => {
            let label = model.rows().groups[group].label.clone();
            egui::Id::unique(("sorite-marker-group", label))
        }
        Row::Item { item, .. } => {
            let m = &markers[item];
            egui::Id::unique(("sorite-marker", &m.path, m.line, m.column))
        }
    }
}

/// `TODO(sam)`.
fn words(m: &Marker) -> String {
    match &m.owner {
        Some(owner) => format!("{}({owner})", m.word),
        None => m.word.clone(),
    }
}

impl SoriteApp {
    /// Carry out the command that shows the window. Returns whether `id`
    /// was it.
    pub(super) fn run_markers_command(&mut self, id: &str) -> bool {
        if id != ide_core::markers::SHOW {
            return false;
        }
        self.show_view(ide_core::markers::VIEW);
        true
    }

    pub(super) fn markers_view(&mut self, ui: &mut egui::Ui) {
        if let Some(wait) = self.ide.follow_markers() {
            ui.ctx().request_repaint_after(wait);
        }
        let Some(act) = self.markers_rows(ui) else {
            return;
        };
        let marker = |app: &Self, i: usize| app.ide.markers().markers.get(i).cloned();
        match act {
            Act::Refresh => self.ide.refresh_markers(),
            Act::Open(i) => {
                let Some(m) = marker(self, i) else { return };
                match self.ide.open_file(&m.path) {
                    Ok(doc) => {
                        self.show_document(doc);
                        self.ide.go_to_line(doc, m.line + 1, Some(m.column + 1));
                        self.views.entry(doc).or_default().scroll_to_caret = true;
                    }
                    Err(err) => self.notify(Notice::Error(err.to_string())),
                }
            }
            Act::Change(i, change) => {
                let Some(m) = marker(self, i) else { return };
                match self.ide.marker_proposal(&m, &change) {
                    Ok(proposal) => self.review(proposal),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
        }
    }

    fn markers_rows(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            markers: model,
            labels,
            ..
        } = self;
        let ide = &*ide;
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let mut act = None;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.filter)
                    .hint_text("Filter by word, text, name or file")
                    .desired_width(t.sizes.field_narrow * 2.0),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter markers"));
            egui::ComboBox::from_id_salt("markers-by")
                .selected_text(model.by.label())
                .show_ui(ui, |ui| {
                    for by in GroupBy::ALL {
                        ui.selectable_value(&mut model.by, by, by.label());
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Group markers"));
            ui.checkbox(&mut model.comments_only, "Comments only")
                .on_hover_text("Leave out words in files where Sorite cannot tell a comment.");
            if icons::button(ui, Icon::Refresh, "Read All Files Again").clicked() {
                act = Some(Act::Refresh);
            }
            let list = ide.markers();
            if list.refreshing || list.state == MarkersState::Running {
                ui.spinner();
            }
        });
        model.view(ide);
        let list = ide.markers();
        let markers = &list.markers;
        let status = model.status(list);
        let r = ui.label(egui::RichText::new(&status).color(c.muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &status));
        for note in MarkersModel::notes(list) {
            let r = ui.colored_label(c.warning, &note);
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &note));
        }
        if model.rows().rows.is_empty() {
            return act;
        }

        let selected = model.selected_index(markers);
        let row_h = components::row_height(ui);
        let icon = t.sizes.icon;
        let other_words = ide.marker_words();
        let mut key: Option<(Row, TreeKey)> = None;
        let mut click: Option<Row> = None;
        let mut fold: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_salt("markers-rows")
            .auto_shrink(false)
            .show_rows(ui, row_h, model.rows().rows.len(), |ui, range| {
                for i in range {
                    let view = model.rows();
                    let row = view.rows[i];
                    let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                    let (name, level, expanded) = match row {
                        Row::Group { group, expanded } => {
                            let g = &view.groups[group];
                            let n = g.items.len();
                            let s = if n == 1 { "" } else { "s" };
                            (format!("{} {n} marker{s}", g.label), 1, Some(expanded))
                        }
                        Row::Item { item, .. } => {
                            let m = &markers[item];
                            let at = match (model.by, model.place(item)) {
                                (GroupBy::File, _) | (_, None) => String::new(),
                                (_, Some(place)) => format!(", {}", place.file),
                            };
                            let guess = if m.sure { "" } else { ", may not be a comment" };
                            let line = m.line + 1;
                            let name = format!("{} {}, line {line}{at}{guess}", words(m), m.text);
                            (name, 2, None)
                        }
                    };
                    let r = components::tree_row(
                        ui,
                        row_id(model, row, markers),
                        row_h,
                        &name,
                        level,
                        expanded,
                        Some(i) == selected,
                        tab_stop,
                    );
                    let mid = r.rect.center().y;
                    let paint = |labels: &mut Labels, x: f32, text: &str, colour, room: f32| {
                        let l = labels.lay(ui.ctx(), text, colour, room.max(t.spacing.m));
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x + s.x + t.spacing.m
                    };
                    match row {
                        Row::Group { group, expanded } => {
                            let g = &view.groups[group];
                            let at = egui::Rect::from_min_size(
                                egui::pos2(r.rect.left() + t.spacing.s, mid - icon / 2.0),
                                egui::vec2(icon, icon),
                            );
                            let sign = if expanded { Icon::Down } else { Icon::Chevron };
                            icons::paint(ui.painter(), at, sign, c.muted);
                            if ui
                                .interact(at, r.response.id.with("fold"), egui::Sense::CLICK)
                                .clicked()
                            {
                                fold = Some(group);
                            }
                            let x = at.right() + t.spacing.s;
                            let count_w = row_h * 3.0;
                            let room = r.rect.right() - x - count_w;
                            let x = paint(labels, x, &g.label, c.text, room);
                            paint(labels, x, &g.items.len().to_string(), c.muted, count_w);
                        }
                        Row::Item { item, .. } => {
                            let m = &markers[item];
                            let right = r.rect.right() - t.spacing.s;
                            let line = (m.line + 1).to_string();
                            let mut x = r.rect.left() + t.spacing.s + icon + t.sizes.indent;
                            if model.by == GroupBy::File {
                                x = paint(labels, x, &line, c.muted, row_h * 4.0);
                            }
                            let colour = match (m.sure, m.urgency) {
                                (false, _) | (_, Urgency::Low) => c.muted,
                                (_, Urgency::High) => c.error,
                                (_, Urgency::Normal) => c.warning,
                            };
                            x = paint(labels, x, &words(m), colour, right - x);
                            if !m.sure && right - x > row_h {
                                x = paint(labels, x, "(a guess)", c.muted, right - x);
                            }
                            if !m.text.is_empty() && right - x > row_h {
                                x = paint(labels, x, &m.text, c.text, right - x);
                            }
                            if model.by != GroupBy::File
                                && right - x > row_h
                                && let Some(place) = model.place(item)
                            {
                                let at = format!("{}:{line}", place.file);
                                paint(labels, x, &at, c.muted, right - x);
                            }
                            components::context_menu(ui, &r.response, |ui| {
                                if ui.button("Open").clicked() {
                                    act = Some(Act::Open(item));
                                    ui.close();
                                }
                                for word in other_words.iter().filter(|w| **w != m.word) {
                                    if ui.button(format!("Change to {word}…")).clicked() {
                                        let change = MarkerChange::Word(word.clone());
                                        act = Some(Act::Change(item, change));
                                        ui.close();
                                    }
                                }
                                let remove = egui::Button::new("Remove Comment…");
                                let remove = ui.add_enabled(m.is_removable(), remove);
                                if remove
                                    .on_disabled_hover_text(
                                        "This comment continues on other lines.",
                                    )
                                    .clicked()
                                {
                                    act = Some(Act::Change(item, MarkerChange::Remove));
                                    ui.close();
                                }
                            });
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
        if let Some(group) = fold {
            model.toggle(group);
        } else if let Some(row) = click {
            ui.ctx().request_repaint();
            model.select(row, markers);
            if let Row::Item { item, .. } = row {
                act = Some(Act::Open(item));
            }
        }
        if let Some((row, k)) = key {
            if selected.is_none() {
                model.select(row, markers);
            }
            match k {
                TreeKey::Down => model.move_selection(1, markers),
                TreeKey::Up => model.move_selection(-1, markers),
                TreeKey::Left => model.expand_selected(false, markers),
                TreeKey::Right => model.expand_selected(true, markers),
                TreeKey::Enter => {
                    if let Some(i) = model.selected_index(markers) {
                        match model.rows().rows[i] {
                            Row::Item { item, .. } => act = Some(Act::Open(item)),
                            Row::Group { group, .. } => model.toggle(group),
                        }
                    }
                }
            }
            ui.ctx().request_repaint();
            if k != TreeKey::Enter
                && let Some(i) = model.selected_index(markers)
            {
                let id = row_id(model, model.rows().rows[i], markers);
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        act
    }
}
