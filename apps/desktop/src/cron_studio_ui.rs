//! The Cron Studio window (P4E-062): draws
//! `ide_workbench::model::cron_studio`. Runs are worked out only while it
//! is shown.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::schedules as core;
use ide_core::schedules::cron::Dialect;
use ide_workbench::model::cron_studio::{Answer, Row, zoned};

use super::data_tools_ui::line;
use super::regex_play_ui::{field, said};
use super::{Notice, SoriteApp};
use crate::{components, style};

enum Act {
    PutBack,
    GoToSource,
    /// A schedule of the file in the editor.
    Choose(usize),
}

impl SoriteApp {
    /// Carry out a command of Cron Studio. Returns whether `id` was one.
    pub(super) fn run_cron_studio_command(&mut self, id: &str) -> bool {
        match id {
            core::SHOW => self.show_view(core::VIEW),
            core::OPEN => {
                let taken = match self.active() {
                    Some(doc) => self.ide.take_schedule(doc),
                    None => Err("There is no open file.".into()),
                };
                if let Err(why) = taken {
                    self.notify(Notice::Info(why));
                }
            }
            _ => return false,
        }
        true
    }

    /// Show a schedule that was taken from a file.
    pub(super) fn follow_cron_studio(&mut self) {
        if self.cron_studio.adopt(&self.ide) {
            self.show_view(core::VIEW);
        }
    }

    pub(super) fn cron_studio_view(&mut self, ui: &mut egui::Ui) {
        // "In 5 min" is true for a minute.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(60));
        let act = egui::ScrollArea::vertical()
            .id_salt("cron-studio")
            .auto_shrink(false)
            .show(ui, |ui| self.cron_studio_draw(ui))
            .inner;
        match act {
            Some(Act::PutBack) => {
                let model = &self.cron_studio;
                match self.ide.schedule_proposal(&model.text, model.dialect) {
                    Ok(proposal) => self.review(proposal),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            Some(Act::GoToSource) => {
                let place = self.ide.schedule_source().map(|s| (s.doc, s.found.line));
                if let Some((doc, line)) = place {
                    self.show_document(doc);
                    self.ide.go_to_line(doc, line + 1, None);
                    self.views.entry(doc).or_default().scroll_to_caret = true;
                }
            }
            Some(Act::Choose(index)) => {
                if let Some(doc) = self.active() {
                    self.ide.choose_schedule(doc, index);
                }
            }
            None => {}
        }
    }

    fn cron_studio_draw(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let active = self.active();
        let Self {
            ide,
            cron_studio: model,
            ..
        } = self;
        let c = style::colors(ui.ctx());
        let mut act = None;
        let source = ide.schedule_source();
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("cron-dialect")
                .selected_text(model.dialect.name())
                .show_ui(ui, |ui| {
                    for dialect in Dialect::ALL {
                        ui.selectable_value(&mut model.dialect, dialect, dialect.name());
                    }
                })
                .response
                .on_hover_text("Whose rules the schedule follows.")
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Scheduler"));
            let Some(source) = source else { return };
            let name = ide.document(source.doc).map_or_else(
                || "a closed file".into(),
                |d| {
                    let name = d.path.file_name().unwrap_or_default();
                    name.to_string_lossy().into_owned()
                },
            );
            let place = format!("{name}:{}", source.found.line + 1);
            let r = ui.link(&place).on_hover_text("Go to this schedule.");
            if r.clicked() {
                act = Some(Act::GoToSource);
            }
            let changed = model.text.trim() != source.found.text;
            if ui
                .add_enabled(changed, egui::Button::new("Put Back…"))
                .on_hover_text("Review the change that writes this schedule into the file.")
                .clicked()
            {
                act = Some(Act::PutBack);
            }
        });
        let answer = model.answer();
        let problem = answer.as_ref().and_then(|a| a.problem.as_ref());
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let wrong: Vec<_> = problem
            .filter(|p| !p.range.is_empty())
            .map(|p| (p.range.clone(), egui::TextFormat::simple(font, c.error)))
            .into_iter()
            .collect();
        let r = field(ui, "Schedule", "30 4 * * 1-5", 1, &mut model.text, &wrong);
        if r.changed() {
            // A schedule is one line.
            model.text = model.text.replace(['\r', '\n'], " ");
        }
        said(ui, c.muted, &model.dialect.fields().join(" · "));
        if let Some(problem) = problem {
            said(ui, c.error, &problem.what);
        } else if let Some(answer) = &answer {
            said(ui, c.strong, &answer.explanation);
            for note in &answer.notes {
                said(ui, c.warning, note);
            }
            let zone = source.and_then(|s| s.found.zone.as_deref());
            runs(ui, model, answer, zone);
        }
        said(
            ui,
            c.muted,
            &format!("Rules of {}.", model.dialect.source()),
        );
        let here = active.and_then(|doc| ide.schedules(doc));
        if let Some(found) = here.filter(|found| !found.is_empty()) {
            ui.separator();
            ui.strong("In This File");
            for (index, one) in found.iter().enumerate() {
                let says = match one.read() {
                    Some(Ok(schedule)) => schedule.explain(),
                    Some(Err(problem)) => problem.what,
                    None => continue,
                };
                let wrong = matches!(one.read(), Some(Err(_)));
                let colour = if wrong { c.error } else { c.muted };
                let parts = [(&*one.text, c.text), ("  ", c.text), (&*one.job, c.muted)];
                let r = two_lines(ui, index, &parts, &[(&says, colour)]);
                let name = format!("{}: {says}", one.text);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.on_hover_text(says).clicked() {
                    act = Some(Act::Choose(index));
                }
            }
        }
        act
    }
}

/// A button of two lines, each cut at its end.
fn two_lines(
    ui: &mut egui::Ui,
    id: usize,
    first: &[(&str, egui::Color32)],
    second: &[(&str, egui::Color32)],
) -> egui::Response {
    let height = components::row_height(ui);
    let size = egui::vec2(ui.available_width(), 2.0 * height);
    let button = egui::Button::selectable(false, "").min_size(size);
    let r = ui.push_id(("schedule", id), |ui| ui.add(button)).inner;
    let inside = r.rect.shrink2(ui.spacing().button_padding);
    let (top, bottom) = inside.split_top_bottom_at_fraction(0.5);
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    line(ui, top, &mono, first);
    let body = egui::TextStyle::Body.resolve(ui.style());
    line(ui, bottom, &body, second);
    r
}

fn runs(
    ui: &mut egui::Ui,
    model: &mut ide_workbench::model::cron_studio::CronModel,
    answer: &Answer,
    zone: Option<&str>,
) {
    let c = style::colors(ui.ctx());
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Next Runs");
        ui.label("from");
        let r = ui
            .add(
                egui::TextEdit::singleline(&mut model.from)
                    .id_salt("cron-from")
                    .desired_width(style::sizes(ui.ctx()).field)
                    .hint_text("now"),
            )
            .on_hover_text("A date in UTC, such as 2027-03-28 or 2027-03-28 01:00.");
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "From"));
    });
    if let Err(why) = model.start() {
        said(ui, c.error, why);
    }
    list(ui, &answer.next);
    if let Some(why) = &answer.silence {
        said(ui, c.muted, why);
    }
    if answer.next.is_empty() && answer.earlier.is_empty() {
        return;
    }
    said(ui, c.muted, &zoned(model.dialect, zone));
    if !answer.earlier.is_empty() {
        ui.checkbox(&mut model.earlier, "Earlier times");
        if model.earlier {
            list(ui, &answer.earlier);
            said(
                ui,
                c.muted,
                "It was due then. Sorite does not know whether it ran.",
            );
        }
    }
}

fn list(ui: &mut egui::Ui, rows: &[Row]) {
    let c = style::colors(ui.ctx());
    for row in rows {
        ui.horizontal_wrapped(|ui| {
            ui.monospace(&row.when);
            ui.colored_label(c.muted, &row.away);
            if let Some(shift) = row.shift {
                ui.colored_label(c.warning, shift);
            }
        });
    }
}
