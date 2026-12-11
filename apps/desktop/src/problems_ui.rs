//! The Problems tool window (NF-015): draws `ide_workbench::model::problems`
//! and forwards input. Messages and paths (workspace and server content)
//! are laid out by the editor view's text engine; only visible rows are
//! built.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::documents::Severity;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::problems::{
    self as model, Grouping, InspectionAction, Open, Problems, ProblemsView, Row,
};

use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemsAction {
    Open(Open),
    /// Open the problem and ask for its quick fixes.
    QuickFix(Open),
    Inspection(InspectionAction),
    Profile(String),
}

fn row_id(row: Row, view: &ProblemsView) -> egui::Id {
    egui::Id::unique(("sorite-problems-row", Problems::row_key(row, view)))
}

fn look(ctx: &egui::Context, s: Severity) -> (Icon, egui::Color32) {
    let c = style::colors(ctx);
    match s {
        Severity::Error => (Icon::Alert, c.error),
        Severity::Warning => (Icon::Alert, c.warning),
        Severity::Information | Severity::Hint => (Icon::Info, c.muted),
    }
}

pub fn show(
    ui: &mut egui::Ui,
    model: &mut Problems,
    labels: &mut Labels,
    ide: &Ide,
) -> Option<ProblemsAction> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut action = None;
    let view = model.view(ide);
    let (profiles, profile) = model::profiles(ide);

    ui.horizontal(|ui| {
        components::text_toggle(
            ui,
            &format!("Errors {}", view.all.errors),
            "Show errors",
            &mut model.filter.errors,
        );
        components::text_toggle(
            ui,
            &format!("Warnings {}", view.all.warnings),
            "Show warnings",
            &mut model.filter.warnings,
        );
        components::text_toggle(
            ui,
            &format!("Other {}", view.all.other),
            "Show information and hints",
            &mut model.filter.other,
        );
        egui::ComboBox::from_id_salt("problems-group")
            .selected_text(match model.grouping {
                Grouping::File => "Group by File",
                Grouping::Project => "Group by Project",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut model.grouping, Grouping::File, "Group by File");
                ui.selectable_value(&mut model.grouping, Grouping::Project, "Group by Project");
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Group problems"));
        if !profiles.is_empty() {
            let shown = if profile.is_empty() {
                "No profile"
            } else {
                profile.as_str()
            };
            egui::ComboBox::from_id_salt("problems-profile")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(profile.is_empty(), "No profile")
                        .clicked()
                    {
                        action = Some(ProblemsAction::Profile(String::new()));
                    }
                    for p in &profiles {
                        if ui.selectable_label(*p == profile, p).clicked() {
                            action = Some(ProblemsAction::Profile(p.clone()));
                        }
                    }
                })
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Inspection profile"));
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter.text)
                .hint_text("Filter")
                .desired_width(ui.available_width().max(t.sizes.field_narrow)),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter problems"));
    });

    if view.all.total() == 0 {
        let trusted = ide.roots().iter().all(|r| r.trust().is_trusted());
        let text = if trusted {
            "No problems have been reported."
        } else {
            "No problems. Language servers run only in a trusted folder."
        };
        let r = ui.weak(text);
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
        return action;
    }
    let summary = if view.visible == view.all {
        view.all.text()
    } else {
        format!(
            "Showing {} of {} problems",
            view.visible.total(),
            view.all.total()
        )
    };
    let r = ui.label(egui::RichText::new(&summary).color(c.muted));
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, &summary));
    if view.dropped > 0 {
        ui.weak("Not every problem is listed (limit reached).");
    }

    let selected = model.selected_index(&view);
    let row_h = t
        .sizes
        .row
        .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
    let icon = t.sizes.icon;
    let mut key: Option<(Row, TreeKey)> = None;
    let mut click: Option<Row> = None;
    egui::ScrollArea::vertical()
        .id_salt("problems")
        .auto_shrink(false)
        .show_rows(ui, row_h, view.rows.len(), |ui, range| {
            for i in range {
                let row = view.rows[i];
                let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                let mid_name = match row {
                    Row::Group { group, .. } => {
                        let g = &view.groups[group];
                        let n = g.items.len();
                        format!(
                            "{} {n} {}",
                            g.label,
                            if n == 1 { "problem" } else { "problems" }
                        )
                    }
                    Row::Problem { item, .. } => {
                        let p = &view.files[item.file].problems[item.problem];
                        let (message, detail) = model::row_text(p);
                        format!("{} {message} {detail}", model::severity_label(p.severity))
                    }
                };
                let (level, expanded) = match row {
                    Row::Group { expanded, .. } => (1, Some(expanded)),
                    Row::Problem { .. } => (2, None),
                };
                let r = components::tree_row(
                    ui,
                    row_id(row, &view),
                    row_h,
                    &mid_name,
                    level,
                    expanded,
                    Some(i) == selected,
                    tab_stop,
                );
                let mid = r.rect.center().y;
                let mut x = r.rect.left() + t.spacing.s;
                match row {
                    Row::Group { group, expanded } => {
                        let g = &view.groups[group];
                        let at = egui::Rect::from_min_size(
                            egui::pos2(x, mid - icon / 2.0),
                            egui::vec2(icon, icon),
                        );
                        icons::paint(
                            ui.painter(),
                            at,
                            if expanded { Icon::Down } else { Icon::Chevron },
                            c.muted,
                        );
                        x = at.right() + t.spacing.s;
                        for (text, color) in [
                            (g.label.as_str(), c.text),
                            (&*g.items.len().to_string(), c.muted),
                        ] {
                            let room = r.rect.right() - x - t.spacing.s;
                            if room < t.spacing.m {
                                break;
                            }
                            let l = labels.lay(ui.ctx(), text, color, room);
                            let s = Labels::size(ui.ctx(), &l);
                            labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                            x += s.x + t.spacing.m;
                        }
                    }
                    Row::Problem { item, .. } => {
                        let file = &view.files[item.file];
                        let p = &file.problems[item.problem];
                        x += icon + t.sizes.indent;
                        let (glyph, color) = look(ui.ctx(), p.severity);
                        let at = egui::Rect::from_min_size(
                            egui::pos2(x, mid - icon / 2.0),
                            egui::vec2(icon, icon),
                        );
                        icons::paint(ui.painter(), at, glyph, color);
                        x = at.right() + t.spacing.s;
                        let (message, mut detail) = model::row_text(p);
                        if model.grouping == Grouping::Project {
                            detail = format!("{} {detail}", view.info[item.file].shown);
                        }
                        for (text, color) in
                            [(message.as_str(), c.text), (detail.as_str(), c.muted)]
                        {
                            let room = r.rect.right() - x - t.spacing.s;
                            if room < t.spacing.m {
                                break;
                            }
                            let l = labels.lay(ui.ctx(), text, color, room);
                            let s = Labels::size(ui.ctx(), &l);
                            labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                            x += s.x + t.spacing.m;
                        }
                        let open = Open {
                            path: file.path.clone(),
                            position: p.position,
                        };
                        let rel = view.info[item.file].relative.clone();
                        let choices =
                            model::inspection_choices(p.source.as_deref(), p.code.as_deref(), &rel);
                        components::context_menu(ui, &r.response, |ui| {
                            if ui.button("Show Quick Fixes").clicked() {
                                action = Some(ProblemsAction::QuickFix(open.clone()));
                                ui.close();
                            }
                            if ui.button("Go to Problem").clicked() {
                                action = Some(ProblemsAction::Open(open.clone()));
                                ui.close();
                            }
                            for (i, choice) in choices.iter().enumerate() {
                                if i == 0 || i == 2 {
                                    ui.separator();
                                }
                                if ui.button(&choice.label).clicked() {
                                    action =
                                        Some(ProblemsAction::Inspection(choice.action.clone()));
                                    ui.close();
                                }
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
    if click.is_some() {
        ui.ctx().request_repaint();
    }
    if let Some(row) = click {
        match row {
            Row::Problem { .. } => {
                if let Some(open) = model.activate(row, &view) {
                    action = Some(ProblemsAction::Open(open));
                }
            }
            Row::Group { .. } => {
                model.activate(row, &view);
            }
        }
    }
    if let Some((row, k)) = key {
        // The focused row is where the keys start.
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
                    && let Some(open) = model.activate(row, &view)
                {
                    action = Some(ProblemsAction::Open(open));
                }
            }
        }
        if !matches!(action, Some(ProblemsAction::Open(_))) {
            ui.ctx().request_repaint();
            if let Some(row) = model.selected_row(&view) {
                ui.memory_mut(|m| m.request_focus(row_id(row, &view)));
            }
        }
    }
    action
}
