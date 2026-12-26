//! The Problems tool window (NF-015): draws `ide_workbench::model::problems`
//! and forwards input. Messages and paths (workspace and server content)
//! are laid out by the editor view's text engine; only visible rows are
//! built.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::commands::ids;
use ide_core::documents::Severity;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::problems::{
    self as model, Grouping, InspectionAction, InspectionsView, Open, Problems, ProblemsTab,
    ProblemsView, Row,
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
    /// A command of the Inspections tab (analyze, analyze changed, stop).
    Command(&'static str),
    ExportProfile,
    ImportProfile,
    /// Stop the unreferenced-declaration scan (P4-017).
    CancelUnusedScan,
    /// Plan removing an unused dependency, for review in Dependencies.
    PlanRemoval(
        String,
        Box<ide_core::languages::packages::DependencyFinding>,
    ),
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
    ui.horizontal(|ui| {
        for (tab, label, name) in [
            (ProblemsTab::Problems, "Problems", "Problems tab"),
            (ProblemsTab::Inspections, "Inspections", "Inspections tab"),
        ] {
            let mut on = model.tab == tab;
            if components::text_toggle(ui, label, name, &mut on).clicked() {
                model.tab = tab;
            }
        }
    });
    if model.tab == ProblemsTab::Inspections {
        return inspections(ui, model, labels, ide);
    }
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
                        let mut whole = p.message.trim_end() == message;
                        for (text, color) in
                            [(message.as_str(), c.text), (detail.as_str(), c.muted)]
                        {
                            let room = r.rect.right() - x - t.spacing.s;
                            if room < t.spacing.m {
                                whole = false;
                                break;
                            }
                            let l = labels.lay(ui.ctx(), text, color, room);
                            whole &= !l.truncated;
                            let s = Labels::size(ui.ctx(), &l);
                            labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                            x += s.x + t.spacing.m;
                        }
                        if !whole {
                            r.response
                                .clone()
                                .on_hover_text(full_text(&p.message, &detail));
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
                            // Only while the menu is open (it asks the
                            // language modules).
                            if let Some(choice) = &model::source_suppression(ide, file, p) {
                                ui.separator();
                                if ui.button(&choice.label).clicked() {
                                    action =
                                        Some(ProblemsAction::Inspection(choice.action.clone()));
                                    ui.close();
                                }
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

/// What a row that does not fit says when it is pointed at.
fn full_text(message: &str, detail: &str) -> String {
    format!("{}\n{detail}", message.trim_end())
}

/// A finding on one line that can be opened. A long one ends in an
/// ellipsis; its name for screen readers is whole.
pub(super) fn finding_row(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    message: &str,
    detail: &str,
    all: &str,
) -> egui::Response {
    let row = finding_text_line(ui, labels, message, detail, all, egui::Sense::click());
    row.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{message} {detail}")));
    row
}

/// `message` and `detail` in the room there is. The detail says where the
/// finding is, so it keeps up to two fifths of the line. What was cut, and
/// the further lines of `all`, show when it is pointed at.
fn finding_text_line(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    message: &str,
    detail: &str,
    all: &str,
    sense: egui::Sense,
) -> egui::Response {
    let c = crate::style::colors(ui.ctx());
    let gap = crate::style::tokens(ui.ctx()).spacing.m;
    let room = (ui.available_width() - gap).max(0.0);
    let one = labels.lay(ui.ctx(), message, c.text, room);
    let wanted = Labels::size(ui.ctx(), &one).x;
    // not a size: a share of the line
    let place = labels.lay(ui.ctx(), detail, c.muted, (room - wanted).max(room * 0.4));
    let place_size = Labels::size(ui.ctx(), &place);
    let one = labels.lay(ui.ctx(), message, c.text, room - place_size.x);
    let size = Labels::size(ui.ctx(), &one);
    let (at, row) = ui.allocate_exact_size(
        egui::vec2(size.x + gap + place_size.x, size.y.max(place_size.y)),
        sense,
    );
    labels.paint(ui.painter(), at.min, &one);
    labels.paint(ui.painter(), at.min + egui::vec2(size.x + gap, 0.0), &place);
    if one.truncated || place.truncated || all.trim_end() != message {
        row.on_hover_text(full_text(all, detail))
    } else {
        row
    }
}

/// The Inspections tab (P4-016, U14): the explicit workspace analysis and
/// the rules Sorite knows, with their level and documentation. Built only
/// while drawn; rows are bounded by the model.
fn inspections(
    ui: &mut egui::Ui,
    model: &mut Problems,
    labels: &mut Labels,
    ide: &Ide,
) -> Option<ProblemsAction> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut action = None;
    let view = InspectionsView::of(ide, model.page);
    ui.horizontal(|ui| {
        let trusted = ide.roots().iter().all(|r| r.trust().is_trusted());
        let can_start = trusted && !view.running && !ide.roots().is_empty();
        if ui
            .add_enabled(can_start, egui::Button::new("Analyze Workspace"))
            .on_disabled_hover_text("Runs project tasks: needs a trusted folder")
            .clicked()
        {
            action = Some(ProblemsAction::Command(ids::ANALYZE_WORKSPACE));
        }
        if ui
            .add_enabled(
                can_start && !view.units.is_empty(),
                egui::Button::new("Analyze Changed"),
            )
            .clicked()
        {
            action = Some(ProblemsAction::Command(ids::ANALYZE_CHANGED));
        }
        if ui
            .add_enabled(view.running, egui::Button::new("Stop"))
            .clicked()
        {
            action = Some(ProblemsAction::Command(ids::CANCEL_ANALYSIS));
        }
        ui.separator();
        let scanning = view
            .unused
            .as_ref()
            .is_some_and(|s| s.state == ide_core::unused_code::ScanState::Running);
        if scanning {
            if ui.button("Stop Scan").clicked() {
                action = Some(ProblemsAction::CancelUnusedScan);
            }
        } else if ui
            .add_enabled(
                !ide.roots().is_empty(),
                egui::Button::new("Find Unused Declarations"),
            )
            .on_hover_text("Reads the files only; every result is heuristic")
            .clicked()
        {
            action = Some(ProblemsAction::Command(ids::FIND_UNUSED_DECLARATIONS));
        }
        if ui
            .add_enabled(
                !ide.roots().is_empty(),
                egui::Button::new("Find Unused Dependencies"),
            )
            .on_hover_text(
                "Plans each project's analysis tool; review and run the plans in Dependencies",
            )
            .clicked()
        {
            action = Some(ProblemsAction::Command(ids::PACKAGES_UNUSED));
        }
        ui.separator();
        if ui.button("Export Profile…").clicked() {
            action = Some(ProblemsAction::ExportProfile);
        }
        if ui.button("Import Profile…").clicked() {
            action = Some(ProblemsAction::ImportProfile);
        }
    });
    let summary = view.summary();
    ui.weak(&summary)
        .widget_info(|| WidgetInfo::labeled(Role::Status, true, &summary));
    for u in view
        .units
        .iter()
        .filter(|u| matches!(u.state, ide_core::workspace_analysis::UnitState::Failed(_)))
    {
        if let ide_core::workspace_analysis::UnitState::Failed(why) = &u.state {
            ui.colored_label(c.warning, format!("{}: {why}", u.label));
        }
    }
    egui::ScrollArea::vertical()
        .id_salt("inspections-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if !view.findings.findings.is_empty() {
                ui.strong("Findings");
                for f in &view.findings.findings {
                    let (glyph, color) = look(ui.ctx(), f.severity);
                    let (message, detail) = model::finding_text(f);
                    let open = model::finding_open(f);
                    let row = ui
                        .horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(t.sizes.icon, t.sizes.icon),
                                egui::Sense::hover(),
                            );
                            icons::paint(ui.painter(), rect, glyph, color);
                            finding_row(ui, labels, &message, &detail, &f.message)
                        })
                        .inner;
                    if row.clicked()
                        && let Some(open) = open
                    {
                        action = Some(ProblemsAction::Open(open));
                    }
                }
                let pages = view.findings.total.div_ceil(model::INSPECTIONS_SHOWN);
                if pages > 1 {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(model.page > 0, egui::Button::new("Previous"))
                            .clicked()
                        {
                            model.page -= 1;
                        }
                        ui.weak(format!("Page {} of {pages}", model.page + 1));
                        if ui
                            .add_enabled(model.page + 1 < pages, egui::Button::new("Next"))
                            .clicked()
                        {
                            model.page += 1;
                        }
                    });
                }
                ui.separator();
            }
            if let Some(scan) = &view.unused {
                ui.strong("Unused declarations");
                let summary = model::unused_scan_summary(scan);
                ui.weak(&summary)
                    .widget_info(|| WidgetInfo::labeled(Role::Status, true, &summary));
                for d in scan.findings.iter().take(model::INSPECTIONS_SHOWN) {
                    let (message, detail, open) = model::unused_declaration_row(d);
                    if finding_row(ui, labels, &message, &detail, &message).clicked() {
                        action = Some(ProblemsAction::Open(open));
                    }
                }
                if scan.findings.len() > model::INSPECTIONS_SHOWN {
                    ui.weak(format!(
                        "{} more not shown",
                        scan.findings.len() - model::INSPECTIONS_SHOWN
                    ));
                }
                ui.separator();
            }
            for report in &view.dependencies {
                ui.strong(format!("Dependencies of {}", report.project));
                ui.weak(&report.report.tool);
                if report.report.findings.is_empty() {
                    ui.weak("No unused or undeclared dependency reported.");
                }
                for f in report.report.findings.iter().take(model::INSPECTIONS_SHOWN) {
                    let (message, detail) = model::dependency_row(&report.project, f);
                    // The button keeps its room; the text takes the rest.
                    let line = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                    ui.allocate_ui_with_layout(
                        line,
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if f.issue == ide_core::languages::packages::DependencyIssue::Unused
                                && ui
                                    .button("Plan Removal")
                                    .on_hover_text("Plans the package manager's removal; review and run it in Dependencies")
                                    .clicked()
                            {
                                action = Some(ProblemsAction::PlanRemoval(
                                    report.project.clone(),
                                    Box::new(f.clone()),
                                ));
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                finding_text_line(ui, labels, &message, &detail, &message, egui::Sense::hover());
                            });
                        },
                    );
                }
                for limit in &report.report.limits {
                    ui.weak(format!("Limit: {limit}"));
                }
                ui.separator();
            }
            ui.strong("Rules");
            if view.rules.is_empty() {
                ui.weak("No rules have reported findings or been configured.");
            }
            egui::Grid::new("inspection-rules")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for r in &view.rules {
                        ui.label(&r.info.id);
                        ui.weak(r.info.category.as_deref().unwrap_or("Unknown tool"));
                        ui.weak(match r.info.certainty {
                            Some(c) => c.label(),
                            None => "Not described",
                        });
                        ui.weak(match r.level {
                            Some(l) => l.label(),
                            None => "Tool's severity",
                        });
                        ui.horizontal(|ui| {
                            ui.weak(format!("{} found", r.findings));
                            if let Some(url) = &r.info.docs
                                && ui.link("Docs").clicked()
                            {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            }
                        });
                        if let Some(text) = &r.info.explanation {
                            ui.end_row();
                            ui.label("");
                            ui.weak(text);
                        }
                        ui.end_row();
                    }
                });
        });
    action
}
