//! The Build Detective window (P4E-054): draws
//! `ide_workbench::model::build_reports`. A report is read when the person
//! opens one or asks for a build with one.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::build_reports::{BUILD, Kept, OPEN, VIEW};
use ide_core::tasks::TaskId;
use ide_workbench::model::build_reports::{self as model, BuildReportsModel, Place, Row};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Build(TaskId),
    Open,
    Cancel,
    Close(u64),
    Go(Place),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_build_reports_command(&mut self, id: &str) -> bool {
        match id {
            OPEN => {
                let input = String::new();
                self.dialog = Some(Dialog::OpenBuildReport { input });
            }
            BUILD => {
                self.show_view(VIEW);
                match self.ide.builds_with_report().as_slice() {
                    [(task, _)] => {
                        let task = task.clone();
                        self.build_with_report(&task);
                    }
                    _ => self.notify(Notice::Info(
                        "Choose the build in the Build Detective window.".into(),
                    )),
                }
            }
            _ => return false,
        }
        true
    }

    /// Read a report file and show it.
    pub(super) fn open_build_report(&mut self, path: &Path) {
        match self.ide.open_build_report(path) {
            Ok(()) => {
                // The one that is read is the last one.
                self.build_reports.shown = None;
                self.show_view(VIEW);
            }
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    fn build_with_report(&mut self, task: &TaskId) {
        match self.ide.build_with_report(task) {
            Ok(_) => self.build_reports.shown = None,
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    pub(super) fn build_report_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut input: String,
    ) -> Option<Dialog> {
        let (mut open, mut keep) = (None, true);
        modal.show(ctx, |ui| {
            ui.heading("Open a Build Report");
            let label = ui.label("A report in an open folder (.binlog, or cargo-timing.html):");
            let field = egui::TextEdit::singleline(&mut input);
            let response = ui
                .add(field.desired_width(style::sizes(ui.ctx()).field_wide))
                .labelled_by(label.id);
            response.request_focus();
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button("Open").clicked() || enter {
                    open = Some(super::expand_home(input.trim()));
                }
                if ui.button("Browse…").clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    open = Some(file);
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        match open {
            Some(path) => {
                self.open_build_report(&path);
                None
            }
            None => keep.then_some(Dialog::OpenBuildReport { input }),
        }
    }

    pub(super) fn build_reports_view(&mut self, ui: &mut egui::Ui) {
        // What can be built is known from the project files alone.
        if !self.ide.roots().is_empty()
            && let Err(err) = self.ide.request_projects()
        {
            log::debug!("project discovery deferred: {err}");
        }
        match self.build_report_contents(ui) {
            None => {}
            Some(Act::Build(task)) => self.build_with_report(&task),
            Some(Act::Open) => {
                let input = String::new();
                self.dialog = Some(Dialog::OpenBuildReport { input });
            }
            Some(Act::Cancel) => self.ide.cancel_build_report(),
            Some(Act::Close(id)) => self.ide.close_build_report(id),
            Some(Act::Go(place)) => self.go_to_build_place(&place),
        }
    }

    fn go_to_build_place(&mut self, place: &Place) {
        let shown = (self.build_reports.pick(self.ide.build_reports())).map(|(s, _)| Arc::clone(s));
        let Some(shown) = shown else {
            return;
        };
        let file = self
            .ide
            .build_report_file(&shown, &place.file, place.near.as_deref());
        match file {
            Some(file) => {
                let line = usize::try_from(place.line).ok().filter(|l| *l > 0);
                self.open_at(&file, line);
            }
            None => self.notify(Notice::Info(format!(
                "{} is not in an open folder.",
                place.file
            ))),
        }
    }

    fn build_report_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let Self {
            ide,
            build_reports: model,
            ..
        } = self;
        let ide = &*ide;
        let mut act = None;
        let building = ide.build_report_run().is_some();
        let all = ide.build_reports();
        ui.horizontal_wrapped(|ui| {
            if building || ide.reading_build_report() {
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else {
                match ide.builds_with_report().as_slice() {
                    [] => {}
                    [(task, label)] => {
                        let button = ui.button("Build and Report");
                        if button.on_hover_text(label).clicked() {
                            act = Some(Act::Build(task.clone()));
                        }
                    }
                    several => {
                        ui.menu_button("Build and Report", |ui| {
                            for (task, label) in several {
                                if ui.button(label).clicked() {
                                    act = Some(Act::Build(task.clone()));
                                    ui.close();
                                }
                            }
                        });
                    }
                }
            }
            if ui.button("Open Report…").clicked() {
                act = Some(Act::Open);
            }
        });
        if building {
            status(ui, c.muted, "Building. Its output is in the Tasks window.");
        } else if ide.reading_build_report() {
            status(ui, c.muted, "Reading the report…");
        }
        if let Some(why) = ide.build_report_failure() {
            status(ui, c.error, why);
        }
        let Some((shown, with)) = model.pick(all) else {
            if !building && !ide.reading_build_report() {
                status(
                    ui,
                    c.muted,
                    "Build with a report, or open one that is there, to see what took long and \
                     why it was built again. Cargo's timings and MSBuild's binary logs are read.",
                );
            }
            return act;
        };
        let now = SystemTime::now();
        if all.len() > 1 {
            choices(ui, model, all, shown, with, now);
        }
        ui.horizontal(|ui| {
            ui.strong(&shown.report.title);
            if icons::button(ui, Icon::Close, "Close the Report").clicked() {
                act = Some(Act::Close(shown.id));
            }
        });
        if all.len() == 1 {
            status(ui, c.muted, &model::name(shown, now));
        }
        let ink = match shown.report.ok {
            Some(false) => c.error,
            _ => c.text,
        };
        status(ui, ink, &model::summary(&shown.report));
        if let Some(text) = model::freshness(&shown.report) {
            status(ui, c.text, &text);
        }
        status(ui, c.muted, &model::kind(&shown.report));
        model.view(shown, with.map(|w| &**w));
        if !model.unlike().is_empty() {
            status(ui, c.warning, "These builds are not alike:");
            for text in model.unlike() {
                status(ui, c.text, text);
            }
        }
        for note in &shown.report.notes {
            status(ui, c.muted, note);
        }
        ui.horizontal_wrapped(|ui| {
            let level = model.level(&shown.report);
            for one in shown.report.tool.levels() {
                if ui.selectable_label(*one == level, one.label()).clicked() {
                    model.by = Some(*one);
                }
            }
        });
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter by name or file")
                .desired_width(f32::INFINITY),
        );
        let label = "Filter by name or file";
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        rows(ui, model).or(act)
    }
}

/// Which report is shown, and which one it is compared with.
fn choices(
    ui: &mut egui::Ui,
    model: &mut BuildReportsModel,
    all: &[Arc<Kept>],
    shown: &Kept,
    with: Option<&Arc<Kept>>,
    now: SystemTime,
) {
    let named =
        |ui: &mut egui::Ui, name: &str, text: String, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.label(name);
            egui::ComboBox::from_id_salt(name)
                .selected_text(text)
                .width(ui.available_width())
                .truncate()
                .show_ui(ui, |ui| add(ui))
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
        };
    ui.horizontal(|ui| {
        named(ui, "Report", model::name(shown, now), &mut |ui| {
            for one in all {
                let text = model::name(one, now);
                if ui.selectable_label(one.id == shown.id, text).clicked() {
                    model.shown = Some(one.id);
                }
            }
        });
    });
    ui.horizontal(|ui| {
        let text = with.map_or_else(|| "Nothing".to_owned(), |w| model::name(w, now));
        named(ui, "Compare with", text, &mut |ui| {
            if ui.selectable_label(with.is_none(), "Nothing").clicked() {
                model.with = None;
            }
            for one in all.iter().filter(|k| k.id != shown.id) {
                let on = with.is_some_and(|w| w.id == one.id);
                if ui.selectable_label(on, model::name(one, now)).clicked() {
                    model.with = Some(one.id);
                }
            }
        });
    });
}

fn rows(ui: &mut egui::Ui, model: &mut BuildReportsModel) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut click, mut key): (Option<Row>, _) = (None, None);
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt("build-report-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("build-report", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let colour = match (row.failed, row.longer) {
                    (true, _) => c.error,
                    (_, Some(true)) => c.warning,
                    (_, Some(false)) => c.success,
                    (_, None) => c.accent,
                };
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                // A bar under the words, so that it never hides one.
                if let Some(share) = row.share {
                    let high = t.shape.focus_ring;
                    let left = rect.left() + t.sizes.indent * row.level as f32;
                    let wide = (rect.right() - left).max(0.0) * share;
                    let at = egui::pos2(left, rect.bottom() - high);
                    let bar = egui::Rect::from_min_size(at, egui::vec2(wide, high));
                    ui.painter().rect_filled(bar, 0.0, colour);
                }
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (row.level - 1) as f32;
                let at = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                if let Some(expanded) = row.expanded {
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                } else if row.failed {
                    icons::paint(ui.painter(), at, Icon::Alert, c.error);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let time = match row.time.is_empty() {
                    true => String::new(),
                    false => format!("{}  ", row.time),
                };
                let more = match row.more.is_empty() {
                    true => String::new(),
                    false => format!("  {}", row.more),
                };
                // The time first: a long name must not push it out.
                let ink = if row.longer.is_some() {
                    c.text
                } else {
                    c.muted
                };
                line(
                    ui,
                    rect,
                    &font,
                    &[(&time, ink), (&row.text, c.text), (&more, c.muted)],
                );
                let more = match &row.path {
                    Some(path) => format!("{}\n{path}", row.said()),
                    None => row.said(),
                };
                let response = r.response.clone().on_hover_text(more);
                components::context_menu(ui, &response, |ui| {
                    if let Some(place) = &row.place
                        && ui.button("Open File").clicked()
                    {
                        act = Some(Act::Go(place.clone()));
                        ui.close();
                    }
                    if ui.button("Copy Name").clicked() {
                        ui.ctx().copy_text(row.text.clone());
                        ui.close();
                    }
                });
                if r.response.double_clicked()
                    && let Some(place) = &row.place
                {
                    act = Some(Act::Go(place.clone()));
                } else if r.response.clicked() {
                    click = Some(row.clone());
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some(row) = click {
        model.choose(&row);
        model.toggle(&row);
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => model.step(1),
            (TreeKey::Up, _) => model.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => model.toggle(&row),
            (TreeKey::Left, _) => model.up(),
            (TreeKey::Right, _) => model.step(1),
            (TreeKey::Enter, _) => match row.place {
                Some(place) => act = Some(Act::Go(place)),
                None => model.toggle(&row),
            },
        }
        ui.ctx().request_repaint();
    }
    act
}
