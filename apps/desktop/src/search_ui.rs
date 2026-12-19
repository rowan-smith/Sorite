//! The Search tool window (NF-015): draws `ide_workbench::model::search`
//! and forwards input. File names and previews (workspace content) are
//! laid out by the editor view's text engine; only visible rows are built.

use std::path::PathBuf;

use eframe::egui::{self, Key, Modifiers, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::search::SearchHit;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::search::{Open, Row, Search, SearchView, Status, Toggle, split_preview};

use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

/// What the person asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchAction {
    Run,
    Cancel,
    Toggle(Toggle),
    Open(Open),
    /// Review replacing every hit, or those of one file.
    Replace(Option<PathBuf>),
}

fn row_id(row: Row, view: &SearchView, hits: &[SearchHit]) -> egui::Id {
    egui::Id::unique((
        "sorite-search-row",
        ide_workbench::model::search::row_key(row, view, hits),
    ))
}

pub fn show(
    ui: &mut egui::Ui,
    model: &mut Search,
    labels: &mut Labels,
    ide: &Ide,
) -> Option<SearchAction> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut action = None;

    // The field and its options.
    let field = ui
        .horizontal(|ui| {
            // The replace row folds out from a chevron before the field.
            let glyph = if model.fields.show_replace {
                Icon::Down
            } else {
                Icon::Chevron
            };
            components::icon_toggle(ui, glyph, "Replace", &mut model.fields.show_replace);
            let width =
                ui.available_width() - 3.0 * (t.sizes.icon_button + ui.spacing().item_spacing.x);
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.fields.pattern)
                    .hint_text("Search")
                    .desired_width(width.max(t.sizes.field_narrow)),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search in files"));
            let f = &model.fields;
            for (text, name, on, toggle) in [
                ("Aa", "Match case", f.case_sensitive, Toggle::MatchCase),
                ("W", "Whole word", f.whole_word, Toggle::WholeWord),
                (".*", "Use regular expression", f.regex, Toggle::Regex),
            ] {
                let mut on = on;
                if components::text_toggle(ui, text, name, &mut on).changed() {
                    action = Some(SearchAction::Toggle(toggle));
                }
            }
            field
        })
        .inner;
    if std::mem::take(&mut model.focus) {
        field.request_focus();
    }
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        action = Some(SearchAction::Run);
    }
    let into_results =
        field.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));

    if model.fields.show_replace {
        // Indented under the search field, as wide as it.
        ui.horizontal(|ui| {
            ui.add_space(
                t.sizes
                    .icon_button
                    .min(ui.spacing().interact_size.y + t.spacing.s),
            );
            let width =
                ui.available_width() - 3.0 * (t.sizes.icon_button + ui.spacing().item_spacing.x);
            let r = ui.add(
                egui::TextEdit::singleline(&mut model.fields.replacement)
                    .hint_text("Replace")
                    .desired_width(width.max(t.sizes.field_narrow)),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Replace with"));
        });
    }
    ui.horizontal(|ui| {
        components::icon_toggle(
            ui,
            Icon::Filter,
            "Files to include or exclude",
            &mut model.fields.show_scope,
        );
        if ui.button("Search").clicked() {
            action = Some(SearchAction::Run);
        }
        if model.fields.show_replace {
            let done = matches!(ide.search_state(), ide_core::search::SearchState::Done(r) if !r.hits.is_empty());
            if ui
                .add_enabled(done, egui::Button::new("Replace All…"))
                .on_hover_text("Review replacing every match")
                .clicked()
            {
                action = Some(SearchAction::Replace(None));
            }
        }
    });
    if model.fields.show_scope {
        for (value, hint, name) in [
            (
                &mut model.fields.include,
                "Files to include (e.g. *.rs, src/**)",
                "Files to include",
            ),
            (
                &mut model.fields.exclude,
                "Files to exclude (e.g. tests, *.min.js)",
                "Files to exclude",
            ),
        ] {
            let r = ui.add(
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                action = Some(SearchAction::Run);
            }
        }
        let mut ignored = model.fields.include_ignored;
        if ui.checkbox(&mut ignored, "Search ignored files").changed() {
            action = Some(SearchAction::Toggle(Toggle::IncludeIgnored));
        }
    }

    let hits = Search::hits(ide);
    let view = model.view(ide, &hits);
    // Status.
    match &view.status {
        Status::Idle => {}
        Status::Running { .. } => {
            ui.horizontal(|ui| {
                ui.spinner();
                let text = view.status.text();
                let r = ui.label(&text);
                r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &text));
                if ui.small_button("Stop").clicked() {
                    action = Some(SearchAction::Cancel);
                }
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        Status::Done { .. } => {
            let text = view.status.text();
            let r = ui.label(egui::RichText::new(&text).color(c.muted));
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &text));
            if let Some(note) = &view.index_note {
                let r = ui.label(egui::RichText::new(note).small().color(c.muted));
                r.widget_info(|| WidgetInfo::labeled(Role::Label, true, note));
            }
        }
        Status::Failed(message) => {
            let r = ui.colored_label(c.error, message);
            r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, message));
        }
    }
    if view.stale {
        ui.horizontal(|ui| {
            ui.colored_label(c.warning, "Files changed since this search.");
            if ui.small_button("Search Again").clicked() {
                action = Some(SearchAction::Run);
            }
        });
    }
    if !view.disconnected.is_empty() {
        ui.colored_label(
            c.warning,
            format!(
                "Disconnected: {}. Their files may be missing.",
                view.disconnected.join(", ")
            ),
        );
    }

    // Results.
    let selected = model.selected_index(&view, &hits);
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let icon = t.sizes.icon;
    let mut key: Option<(Row, TreeKey)> = None;
    let mut click: Option<(Row, bool)> = None;
    let mut fold: Option<Row> = None;
    let replace_shown = model.fields.show_replace;
    egui::ScrollArea::vertical()
        .id_salt("search-results")
        .auto_shrink(false)
        .show_rows(ui, row_h, view.rows.len(), |ui, range| {
            for i in range {
                let row = view.rows[i];
                let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                let (name, level, expanded) = match row {
                    Row::File { group, expanded } => {
                        let g = &view.groups[group];
                        let n = g.hits.len();
                        (
                            format!(
                                "{} {n} {}",
                                g.shown,
                                if n == 1 { "match" } else { "matches" }
                            ),
                            1,
                            Some(expanded),
                        )
                    }
                    Row::Hit { hit, .. } => {
                        let h = &hits[hit];
                        (
                            format!("Line {}: {}", h.line + 1, h.preview.trim()),
                            2,
                            None,
                        )
                    }
                };
                let r = components::tree_row(
                    ui,
                    row_id(row, &view, &hits),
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
                        let x0 = r.rect.left() + t.spacing.s;
                        let at = egui::Rect::from_min_size(
                            egui::pos2(x0, mid - icon / 2.0),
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
                        let count = g.hits.len().to_string();
                        let count_l = labels.lay(ui.ctx(), &count, c.muted, row_h * 4.0);
                        let count_w = Labels::size(ui.ctx(), &count_l).x;
                        let room =
                            (r.rect.right() - x - count_w - t.spacing.m * 2.0).max(t.spacing.m);
                        let l = labels.lay(ui.ctx(), &g.shown, c.text, room);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x += s.x + t.spacing.m;
                        let cs = Labels::size(ui.ctx(), &count_l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - cs.y / 2.0), &count_l);
                        let path = g.path.clone();
                        if replace_shown {
                            components::context_menu(ui, &r.response, |ui| {
                                if ui.button("Replace in This File…").clicked() {
                                    action = Some(SearchAction::Replace(Some(path.clone())));
                                    ui.close();
                                }
                            });
                        }
                    }
                    Row::Hit { hit, .. } => {
                        let h = &hits[hit];
                        let mut x = r.rect.left() + t.spacing.s + icon + t.sizes.indent;
                        let line = format!("{}", h.line + 1);
                        let l = labels.lay(ui.ctx(), &line, c.muted, row_h * 4.0);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x += s.x + t.spacing.m;
                        let (before, matched, after) = split_preview(h);
                        // Keep the match in sight: drop the indentation
                        // and, for a long line, the start of the line.
                        let before = before.trim_start();
                        let before = match before.char_indices().rev().nth(40) {
                            Some((b, _)) => &before[b..],
                            None => before,
                        };
                        for (text, color, mark) in [
                            (before, c.text, false),
                            (matched, c.text, true),
                            (after, c.text, false),
                        ] {
                            let room = r.rect.right() - x - t.spacing.s;
                            if text.is_empty() || room < t.spacing.m {
                                continue;
                            }
                            let l = labels.lay(ui.ctx(), text, color, room);
                            let s = Labels::size(ui.ctx(), &l);
                            let at = egui::pos2(x, mid - s.y / 2.0);
                            if mark {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(at, s).expand(1.0),
                                    style::radius(t.shape.radius),
                                    c.accent.gamma_multiply(0.35),
                                );
                            }
                            labels.paint(ui.painter(), at, &l);
                            x += s.x;
                        }
                    }
                }
                if r.response.clicked() {
                    click = Some((row, r.response.double_clicked()));
                }
                if let Some(k) = r.key {
                    key = Some((row, k));
                }
            }
        });
    if into_results && !view.rows.is_empty() {
        model.move_selection(if selected.is_some() { 0 } else { 1 }, &view, &hits);
        if let Some(row) = model.selected_row(&view, &hits) {
            ui.memory_mut(|m| m.request_focus(row_id(row, &view, &hits)));
        }
    }
    if let Some(row) = fold {
        if let Row::File { group, .. } = row {
            model.toggle_file(&view.groups[group].path.clone());
        }
    } else if let Some((row, _)) = click {
        ui.ctx().request_repaint();
        match row {
            Row::Hit { .. } => {
                if let Some(open) = model.activate(row, &view, &hits) {
                    action = Some(SearchAction::Open(open));
                }
            }
            Row::File { .. } => model.select(row, &view, &hits),
        }
    }
    if let Some((row, k)) = key {
        // The focused row is where the keys start.
        if selected.is_none() {
            model.select(row, &view, &hits);
        }
        match k {
            TreeKey::Down => model.move_selection(1, &view, &hits),
            TreeKey::Up => model.move_selection(-1, &view, &hits),
            TreeKey::Left => model.expand_selected(false, &view, &hits),
            TreeKey::Right => model.expand_selected(true, &view, &hits),
            TreeKey::Enter => {
                if let Some(row) = model.selected_row(&view, &hits)
                    && let Some(open) = model.activate(row, &view, &hits)
                {
                    action = Some(SearchAction::Open(open));
                }
            }
        }
        if k != TreeKey::Enter || !matches!(action, Some(SearchAction::Open(_))) {
            ui.ctx().request_repaint();
            if let Some(row) = model.selected_row(&view, &hits) {
                ui.memory_mut(|m| m.request_focus(row_id(row, &view, &hits)));
            } else if let Some(&first) = view.rows.first() {
                ui.memory_mut(|m| m.request_focus(row_id(first, &view, &hits)));
            }
        }
    }
    action
}
