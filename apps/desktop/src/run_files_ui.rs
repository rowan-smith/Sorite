//! Project files of an agent run (AW-015): the picker, the review before
//! anything is sent, and the review of a file that changed during a run.
//! First-party dialogs; nothing the files say reaches their controls.

use std::path::PathBuf;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::ai::run::RunId;
use ide_core::ai_workbench;
use ide_core::conversation_store::ConversationId;
use ide_core::guidance::{GuidanceView, ReviewedFile, RunReview};
use ide_workbench::model::run_files as model;

use super::{Dialog, SoriteApp};
use crate::style;

/// The conversation a run is started from; `None`: the new one.
pub(super) type Target = Option<ConversationId>;

/// A file's facts, what to look at, and its text as it is sent.
fn reviewed(ui: &mut egui::Ui, file: &ReviewedFile) {
    let c = style::colors(ui.ctx());
    let r = ui.strong(&file.name);
    let name = file.name.clone();
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &name));
    for line in model::facts(file) {
        ui.add(egui::Label::new(egui::RichText::new(line).color(c.muted)).wrap());
    }
    for finding in &file.findings {
        ui.add(egui::Label::new(egui::RichText::new(finding).color(c.warning)).wrap());
    }
    text(ui, &file.shown);
    ui.add_space(style::spacing(ui.ctx()).s);
}

/// Text that is sent, wrapped, so that no line's end is out of sight.
fn text(ui: &mut egui::Ui, text: &str) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
    });
}

/// The height of a review's scrolling part: the rest of the dialog, with
/// its buttons, always stays on the screen.
fn room(ctx: &egui::Context) -> f32 {
    ctx.content_rect().height() * 0.55
}

impl SoriteApp {
    /// Open the picker: the list of files is read now, not before.
    pub(super) fn pick_run_files(&mut self, target: Target) {
        if let Err(err) = self.ide.open_guidance() {
            self.notify(Notice::Info(err));
            return;
        }
        let ticked = self.composer(&target).files.clone();
        self.dialog = Some(Dialog::RunFiles { target, ticked });
    }

    fn composer(&mut self, target: &Target) -> &mut ide_workbench::model::conversation::Composer {
        match target {
            Some(id) => &mut self.conversations.tab(id).composer,
            None => &mut self.conversations.draft,
        }
    }

    /// The picker closed: the core stops reading unless Agents & Skills
    /// still shows the list.
    pub(super) fn run_files_closed(&mut self) {
        let shown = self
            .contributed_tabs
            .open_tabs()
            .any(|t| self.contributed_tabs.type_of(t) == Some(ai_workbench::GUIDANCE_TAB));
        if !shown {
            self.ide.close_guidance();
        }
    }

    pub(super) fn run_files_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        target: Target,
        mut ticked: Vec<PathBuf>,
    ) -> Option<Dialog> {
        let view = self.ide.guidance();
        let choices = self.ide.guidance_choices();
        let mut done = false;
        let mut cancel = false;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            let c = style::colors(ui.ctx());
            ui.heading("Project files for this run");
            ui.add(egui::Label::new(model::pick_note()).wrap());
            match &view {
                GuidanceView::Closed => {
                    ui.weak("AI was turned off.");
                }
                GuidanceView::Reading => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Looking for instructions, skills and agent definitions…");
                    });
                }
                GuidanceView::Ready { catalogue, .. } => {
                    let rows = model::pick_rows(catalogue, &choices, &ticked);
                    if rows.is_empty() {
                        ui.weak(
                            "No instructions, skills or agent definitions in the open folders.",
                        );
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("run-files")
                        .max_height(style::sizes(ui.ctx()).list_max)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for row in &rows {
                                let mut on = ticked.contains(&row.path);
                                ui.horizontal(|ui| {
                                    let r = ui.add_enabled(
                                        row.refused.is_none(),
                                        egui::Checkbox::new(&mut on, &row.place),
                                    );
                                    let (spoken, open) = (row.spoken(), row.refused.is_none());
                                    r.widget_info(|| {
                                        WidgetInfo::selected(Role::CheckBox, open, on, &spoken)
                                    });
                                    let mut note = row.kind.to_owned();
                                    if row.in_conversations {
                                        note.push_str(", used in conversations");
                                    }
                                    if let Some(why) = &row.refused {
                                        note.push_str(", ");
                                        note.push_str(why);
                                    }
                                    ui.label(egui::RichText::new(note).color(c.muted));
                                });
                                ticked.retain(|p| *p != row.path);
                                if on && row.refused.is_none() {
                                    ticked.push(row.path.clone());
                                }
                            }
                        });
                    for notice in &catalogue.notices {
                        ui.colored_label(c.warning, notice);
                    }
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Use These Files").clicked() {
                    done = true;
                }
                if crate::components::safe_button(ui, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if done {
            self.composer(&target).files.clone_from(&ticked);
        }
        if done || cancel {
            self.run_files_closed();
            return None;
        }
        Some(Dialog::RunFiles { target, ticked })
    }

    /// The review: only its Start button sends, and only this request.
    pub(super) fn run_review_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        target: Target,
        review: Box<RunReview>,
        again: bool,
    ) -> Option<Dialog> {
        let mut start = false;
        let mut cancel = false;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            let c = style::colors(ui.ctx());
            ui.heading("Review what this run sends");
            if again {
                ui.colored_label(
                    c.warning,
                    "Something changed since you last looked. This is the request as it is now.",
                );
            }
            ui.add(egui::Label::new(format!("Nothing has been sent. It goes to {}.", review.destination)).wrap());
            ui.add(egui::Label::new(model::cost_line(&review)).wrap());
            egui::ScrollArea::vertical()
                .id_salt("run-review")
                .max_height(room(ctx))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for file in &review.files {
                        reviewed(ui, file);
                    }
                    ui.strong("The whole first request, exactly as it is sent");
                    text(ui, &review.request);
                });
            ui.add(egui::Label::new(egui::RichText::new(
                "Every later request carries the same files again. They cannot give the agent tools or permissions. You can take a file out while the run works; what was already sent cannot be taken back.",
            ).color(c.muted)).wrap());
            ui.horizontal(|ui| {
                if crate::components::granting_button(ui, "Start Run", true).1 {
                    start = true;
                }
                if crate::components::safe_button(ui, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if start {
            self.start_reviewed(&target, review.approval);
            // A request that changed meanwhile opened its own review.
            return self.dialog.take();
        }
        (!cancel).then_some(Dialog::RunReview {
            target,
            review,
            again,
        })
    }

    /// Open the review of a run's file that changed.
    pub(super) fn review_run_file(&mut self, run: RunId, path: &std::path::Path) {
        match self.ide.review_run_file(path) {
            Ok(file) => {
                self.dialog = Some(Dialog::RunFileChange {
                    run,
                    file: Box::new(file),
                });
            }
            Err(err) => self.notify(Notice::Info(err)),
        }
    }

    pub(super) fn run_file_change_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        run: RunId,
        file: Box<ReviewedFile>,
    ) -> Option<Dialog> {
        let mut answer = None;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.heading("Review the changed file");
            ui.label("The run still sends the text you reviewed before. If you use this one, it goes with the next request.");
            egui::ScrollArea::vertical()
                .id_salt("run-file-change")
                .max_height(room(ctx))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    reviewed(ui, &file);
                });
            ui.horizontal(|ui| {
                if crate::components::granting_button(ui, "Use New Text", true).1 {
                    answer = Some(true);
                }
                if crate::components::safe_button(ui, "Keep Reviewed Text").clicked() {
                    answer = Some(false);
                }
            });
        });
        match answer {
            None => Some(Dialog::RunFileChange { run, file }),
            Some(false) => None,
            Some(true) => {
                let used = self
                    .ide
                    .with_ai(|ai, ide| ai.agent_update_file(ide, run, &file.path, &file.digest));
                if let Err(err) = used {
                    self.notify(Notice::Info(err));
                    // It changed again: show what it is now.
                    self.review_run_file(run, &file.path);
                }
                self.dialog.take()
            }
        }
    }
}
