//! The Search tool window (NF-015): draws `ide_workbench::model::search`
//! and forwards input. File names and previews (workspace content) are
//! laid out by the editor view's text engine; only visible rows are built.

use std::path::PathBuf;

use eframe::egui::{self, Key, Modifiers, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::search::SearchHit;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::search::{
    Open, Row, ScopeChoice, Search, SearchView, Status, Toggle, split_preview,
};
use ide_workbench::model::structural::{SaveKind, Structural, describe};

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
    /// Re-read the files that changed since the results (P4-018).
    Refresh,
    /// Fill the fields from a history entry (by index).
    UseHistory(usize),
    ClearHistory,
    /// Fill include and exclude from a saved set (by index).
    UseSet(usize),
    /// Save include and exclude under the typed name.
    SaveSet,
    DeleteSet(String),
    /// Switch between text and structural search (P4-019).
    Mode(bool),
    StructuralRun,
    StructuralCancel,
    /// Review the structural replace.
    StructuralReplace,
    /// Run a saved query (by index).
    UseQuery(usize),
    SaveQuery(SaveKind),
    DeleteQuery(String),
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

    // Text or structural search.
    ui.horizontal(|ui| {
        for (on, text, hint) in [
            (false, "Text", "Search text in files"),
            (
                true,
                "Structural",
                "Search code by its shape, with $placeholders",
            ),
        ] {
            let r = ui
                .selectable_label(model.structural.on == on, text)
                .on_hover_text(hint);
            r.widget_info(|| {
                WidgetInfo::selected(Role::Tab, true, model.structural.on == on, text)
            });
            if r.clicked() && model.structural.on != on {
                action = Some(SearchAction::Mode(on));
            }
        }
    });
    if model.structural.on {
        return show_structural(ui, model, ide).or(action);
    }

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
        let before = model.fields.scope;
        egui::ComboBox::from_id_salt("search-scope")
            .selected_text(model.fields.scope.label())
            .show_ui(ui, |ui| {
                for choice in ScopeChoice::ALL {
                    ui.selectable_value(&mut model.fields.scope, choice, choice.label());
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Search scope"));
        if model.fields.scope != before
            && !matches!(ide.search_state(), ide_core::search::SearchState::Idle)
            && !model.fields.pattern.is_empty()
        {
            action = Some(SearchAction::Run);
        }
        if let Some((history, _)) = &model.memory {
            ui.menu_button("History", |ui| {
                if history.is_empty() {
                    ui.weak("No searches yet");
                }
                for (i, entry) in history.iter().enumerate().take(20) {
                    let text = format!("{}  ({})", entry.pattern, entry.target.label());
                    if ui.button(text).clicked() {
                        action = Some(SearchAction::UseHistory(i));
                        ui.close();
                    }
                }
                if !history.is_empty() {
                    ui.separator();
                    if ui.button("Clear History").clicked() {
                        action = Some(SearchAction::ClearHistory);
                        ui.close();
                    }
                }
            });
        }
        if ui.button("Search").clicked() {
            action = Some(SearchAction::Run);
        }
        if model.fields.show_replace {
            let done = matches!(ide.search_state(), ide_core::search::SearchState::Done(r) if !r.hits.is_empty());
            let left_out = model.excluded_count();
            let label = if left_out == 0 {
                "Replace All…".to_owned()
            } else {
                format!("Replace ({left_out} left out)…")
            };
            if ui
                .add_enabled(done, egui::Button::new(label))
                .on_hover_text("Review replacing every ticked match")
                .clicked()
            {
                action = Some(SearchAction::Replace(None));
            }
            ui.checkbox(&mut model.fields.preserve_case, "Preserve case")
                .on_hover_text("Replacements take the case of the text they replace");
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
        // Saved include and exclude sets.
        ui.horizontal(|ui| {
            if let Some((_, sets)) = &model.memory {
                ui.menu_button("Saved Sets", |ui| {
                    if sets.is_empty() {
                        ui.weak("No saved sets");
                    }
                    for (i, set) in sets.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button(&set.name).clicked() {
                                action = Some(SearchAction::UseSet(i));
                                ui.close();
                            }
                            if ui.small_button("Delete").clicked() {
                                action = Some(SearchAction::DeleteSet(set.name.clone()));
                                ui.close();
                            }
                        });
                    }
                });
            }
            let r = ui.add(
                egui::TextEdit::singleline(&mut model.set_name)
                    .hint_text("Set name")
                    .desired_width(t.sizes.field_narrow),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Set name"));
            if ui
                .add_enabled(
                    !model.set_name.trim().is_empty(),
                    egui::Button::new("Save Set"),
                )
                .on_hover_text("Save these include and exclude patterns under the name")
                .clicked()
            {
                action = Some(SearchAction::SaveSet);
            }
        });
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
    if ide.search_refreshing() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Updating changed files…");
        });
    } else if view.stale {
        ui.horizontal(|ui| match ide.search_freshness() {
            ide_core::search::SearchFreshness::Changed(n) => {
                ui.colored_label(
                    c.warning,
                    format!(
                        "{n} {} changed since this search.",
                        if n == 1 { "file" } else { "files" }
                    ),
                );
                if ui.small_button("Update").clicked() {
                    action = Some(SearchAction::Refresh);
                }
            }
            _ => {
                ui.colored_label(c.warning, "Many files changed since this search.");
                if ui.small_button("Search Again").clicked() {
                    action = Some(SearchAction::Run);
                }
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
                        if replace_shown {
                            // Tick to take part in a replace.
                            let at = egui::Rect::from_min_size(
                                egui::pos2(x - icon - t.spacing.s, mid - icon / 2.0),
                                egui::vec2(icon, icon),
                            );
                            let included = model.is_included(h);
                            ui.painter().rect_stroke(
                                at.shrink(2.0),
                                style::radius(t.shape.radius),
                                egui::Stroke::new(1.0, c.muted),
                                egui::StrokeKind::Inside,
                            );
                            if included {
                                ui.painter().rect_filled(at.shrink(4.0), 1.0, c.accent);
                            }
                            let tick =
                                ui.interact(at, r.response.id.with("tick"), egui::Sense::CLICK);
                            tick.widget_info(|| {
                                WidgetInfo::selected(
                                    Role::CheckBox,
                                    true,
                                    included,
                                    "Include in replace",
                                )
                            });
                            if tick.clicked() {
                                model.toggle_hit(h);
                            }
                        }
                        let context: Vec<&str> = [
                            h.before.as_deref(),
                            Some(h.preview.as_str()),
                            h.after.as_deref(),
                        ]
                        .into_iter()
                        .flatten()
                        .collect();
                        r.response.clone().on_hover_text(context.join("\n"));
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

/// The Structural mode (P4-019).
fn show_structural(ui: &mut egui::Ui, model: &mut Search, ide: &Ide) -> Option<SearchAction> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut action = None;
    let s = &mut model.structural;
    ui.horizontal(|ui| {
        components::icon_toggle(
            ui,
            if s.show_replace {
                Icon::Down
            } else {
                Icon::Chevron
            },
            "Replace",
            &mut s.show_replace,
        );
        egui::ComboBox::from_id_salt("structural-language")
            .selected_text(s.language.clone())
            .show_ui(ui, |ui| {
                for name in Structural::languages() {
                    ui.selectable_value(&mut s.language, name.to_owned(), name);
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Pattern language"));
    });
    let field = ui.add(
        egui::TextEdit::singleline(&mut s.pattern)
            .hint_text("Pattern, e.g. $e.unwrap()")
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Structural pattern"));
    if std::mem::take(&mut model.focus) {
        field.request_focus();
    }
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        action = Some(SearchAction::StructuralRun);
    }
    if s.show_replace {
        let r = ui.add(
            egui::TextEdit::singleline(&mut s.replacement)
                .hint_text("Replacement, e.g. $e.expect(\"why\")")
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Structural replacement"));
    }
    ui.horizontal(|ui| {
        if !s.use_server {
            egui::ComboBox::from_id_salt("structural-scope")
                .selected_text(model.fields.scope.label())
                .show_ui(ui, |ui| {
                    for choice in ScopeChoice::ALL {
                        ui.selectable_value(&mut model.fields.scope, choice, choice.label());
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Search scope"));
        }
        let r = ui
            .add_enabled(
                s.server_offered,
                egui::Checkbox::new(&mut s.use_server, "Use language server"),
            )
            .on_hover_text("Match by meaning with the active file's language server")
            .on_disabled_hover_text(
                "The active file's language server does not offer structural search",
            );
        r.widget_info(|| {
            WidgetInfo::selected(
                Role::CheckBox,
                s.server_offered,
                s.use_server,
                "Use language server",
            )
        });
        if !s.server_offered {
            s.use_server = false;
        }
        if ui.button("Search").clicked() {
            action = Some(SearchAction::StructuralRun);
        }
        if s.show_replace
            && ui
                .add_enabled(
                    Structural::can_replace(ide),
                    egui::Button::new("Replace All…"),
                )
                .on_hover_text("Review replacing every match")
                .clicked()
        {
            action = Some(SearchAction::StructuralReplace);
        }
    });
    // Saved queries.
    ui.horizontal(|ui| {
        if let Some(saved) = &s.saved {
            ui.menu_button("Saved Queries", |ui| {
                if saved.is_empty() {
                    ui.weak("No saved queries");
                }
                for (i, q) in saved.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.button(&q.name).on_hover_text(describe(q)).clicked() {
                            action = Some(SearchAction::UseQuery(i));
                            ui.close();
                        }
                        if ui.small_button("Delete").clicked() {
                            action = Some(SearchAction::DeleteQuery(q.name.clone()));
                            ui.close();
                        }
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s.symbol_query)
                            .hint_text("Symbol name")
                            .desired_width(t.sizes.field_narrow),
                    );
                    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Symbol name"));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s.symbol_kinds)
                            .hint_text("Kinds, e.g. interface, class")
                            .desired_width(t.sizes.field_narrow),
                    );
                    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Symbol kinds"));
                });
                for (text, kind) in [
                    ("Save the Pattern", SaveKind::Pattern),
                    (
                        "Save Implementations of the Symbol at the Caret",
                        SaveKind::Implementations,
                    ),
                    ("Save Callers of the Symbol at the Caret", SaveKind::Callers),
                    ("Save the Symbol Query", SaveKind::Symbols),
                ] {
                    if ui
                        .add_enabled(!s.query_name.trim().is_empty(), egui::Button::new(text))
                        .clicked()
                    {
                        action = Some(SearchAction::SaveQuery(kind));
                        ui.close();
                    }
                }
            });
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut s.query_name)
                .hint_text("Query name")
                .desired_width(t.sizes.field_narrow),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Query name"));
    });
    // Status and results.
    let status = s.status(ide);
    let running = !s.showing_symbols
        && ide
            .structural_results()
            .is_some_and(|r| r.state == ide_core::structural_search::StructuralState::Running);
    if !status.is_empty() {
        ui.horizontal(|ui| {
            if running {
                ui.spinner();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            let failed = !s.showing_symbols
                && ide.structural_results().is_some_and(|r| {
                    matches!(
                        r.state,
                        ide_core::structural_search::StructuralState::Failed(_)
                    )
                });
            let r = ui.label(egui::RichText::new(&status).color(if failed {
                c.error
            } else {
                c.muted
            }));
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &status));
            if running && ui.small_button("Stop").clicked() {
                action = Some(SearchAction::StructuralCancel);
            }
        });
    }
    let root = ide.workspace().map(|w| w.root().to_path_buf());
    let rows = s.rows(ide, |p| {
        root.as_ref()
            .and_then(|r| p.strip_prefix(r).ok())
            .unwrap_or(p)
            .to_string_lossy()
            .into_owned()
    });
    egui::ScrollArea::vertical()
        .id_salt("structural-results")
        .show_rows(ui, t.sizes.row, rows.len(), |ui, range| {
            for row in &rows[range] {
                let text = match &row.replacement {
                    Some(new) => format!("{}  {}  ->  {}", row.place, row.text, new),
                    None => format!("{}  {}", row.place, row.text),
                };
                let r = ui.add(egui::Button::selectable(false, &text).truncate());
                r.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &text));
                if r.clicked() {
                    action = Some(SearchAction::Open(row.open.clone()));
                }
            }
        });
    action
}
