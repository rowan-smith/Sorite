//! The window of Sorite Documentation (P4E-008): draws
//! `ide_workbench::model::documentation_checks`. Files and their history are
//! read when the person asks for it. Nothing of them is run.

use eframe::egui::{self, Key};
use ide_core::documentation_checks::{CHANGELOG, CHECK, Doing, NEW_RECORD, REPORT, VIEW};
use ide_workbench::model::documentation_checks::{self as model, List, NewRecord};

use super::code_health_ui::{Pressed, rows, status, tiles};
use super::{Dialog, Notice, SoriteApp};
use crate::{components, style};

enum Act {
    Check,
    Cancel,
    List(List),
    NewRecord,
    Row(Pressed),
}

const UNSAVED: &str = "Nothing is written until you save it.";

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_documentation_checks_command(&mut self, id: &str) -> bool {
        match id {
            CHECK => {
                self.show_view(VIEW);
                self.check_documentation();
            }
            REPORT => self.documentation_report(),
            NEW_RECORD => {
                let new = NewRecord::new(&self.ide);
                self.dialog = Some(Dialog::NewRecord(Box::new(new)));
            }
            CHANGELOG => self.latest_changes(),
            _ => return false,
        }
        true
    }

    fn check_documentation(&mut self) {
        if let Err(why) = self.ide.check_documentation() {
            self.notify(Notice::Warning(why));
        }
    }

    fn documentation_text(&mut self, text: &str) {
        let doc = self.ide.documentation_document(text);
        self.show_document(doc);
        self.notify(Notice::Info(UNSAVED.into()));
    }

    fn documentation_report(&mut self) {
        let Some((checked, past, _)) = self.ide.documentation_check() else {
            self.notify(Notice::Info("Check the documentation first.".into()));
            return;
        };
        let text = (self.documentation_checks).markdown(checked, past.map(|p| &**p));
        self.documentation_text(&text);
    }

    fn latest_changes(&mut self) {
        let past = self.ide.documentation_check().and_then(|(_, p, _)| p);
        let releases = past.and_then(|p| p.releases.first());
        let Some(latest) = releases.and_then(|r| r.releases.first()) else {
            self.documentation_checks.list = List::Releases;
            self.show_view(VIEW);
            let text = "Check the documentation first. The history is read then.";
            self.notify(Notice::Info(text.into()));
            return;
        };
        let text = model::changelog(latest);
        self.documentation_text(&text);
    }

    /// Each frame: let go of everything when the extension is off.
    pub(super) fn follow_documentation_checks(&mut self) {
        if self.ide.documentation_check().is_none() {
            self.documentation_checks.view(&self.ide);
        }
        if !self.ide.documentation_checks_on() && matches!(self.dialog, Some(Dialog::NewRecord(_)))
        {
            self.dialog = None;
        }
    }

    pub(super) fn documentation_checks_view(&mut self, ui: &mut egui::Ui) {
        match self.documentation_contents(ui) {
            None => {}
            Some(Act::Check) => self.check_documentation(),
            Some(Act::Cancel) => self.ide.cancel_documentation_check(),
            Some(Act::List(list)) => self.documentation_checks.list = list,
            Some(Act::NewRecord) => {
                self.run_documentation_checks_command(NEW_RECORD);
            }
            Some(Act::Row(Pressed::Toggle(line))) => self.documentation_checks.toggle(&line),
            Some(Act::Row(Pressed::Open(path, line))) => {
                self.open_at(&path, Some(line as usize));
            }
            Some(Act::Row(Pressed::Other(line))) => {
                let past = self.ide.documentation_check().and_then(|(_, p, _)| p);
                let text = past.and_then(|p| self.documentation_checks.document(&line.key, p));
                if let Some(text) = text {
                    self.documentation_text(&text);
                }
            }
        }
    }

    fn documentation_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let (ide, model) = (&self.ide, &mut self.documentation_checks);
        let found = ide.documentation_check();
        let doing = ide.checking_documentation();
        ui.horizontal_wrapped(|ui| {
            let text = if found.is_some() {
                "Check Again"
            } else {
                "Check"
            };
            if doing == Doing::Nothing {
                if ui.button(text).clicked() {
                    act = Some(Act::Check);
                }
            } else {
                let text = match doing {
                    Doing::Past { done, all } if all > 0 => {
                        format!("Comparing with the history, {done} of {all} files…")
                    }
                    Doing::Past { .. } => "Reading the history…".into(),
                    _ => "Checking…".into(),
                };
                status(ui, c.muted, &text);
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            }
            if ui.button("New Decision Record\u{2026}").clicked() {
                act = Some(Act::NewRecord);
            }
        });
        if let Some(why) = ide.documentation_check_failure() {
            status(ui, c.warning, why);
        }
        let Some((checked, past, _)) = found else {
            status(
                ui,
                c.muted,
                "Finds links that lead nowhere, public code without documentation, and \
                 signatures that changed after their documentation. The files are only read, and \
                 no web page is opened.",
            );
            return act;
        };
        let past = past.map(|p| &**p);
        let figures = model.figures(ide, checked, past);
        if let Some(n) = tiles(ui, &figures, |f| f.go == model.list) {
            act = Some(Act::List(figures[n].go));
        }
        status(ui, c.muted, &model::summary(checked));
        for note in model::notes(checked, past) {
            status(ui, c.warning, &note);
        }
        if let Some(text) = model::about(model.list, checked, past) {
            status(ui, c.muted, &text);
        }
        components::hinted(ui, "Filter", &mut model.filter, "Filter by path or name");
        model.view(ide);
        if model.lines().is_empty() {
            let waits = matches!(model.list, List::Outdated | List::Releases) && past.is_none();
            let text = match (model.filter.trim().is_empty(), waits) {
                (_, true) => "The history was not read yet.",
                (false, _) => "Nothing here has such a path or name.",
                (true, _) => model::nothing(model.list),
            };
            status(ui, c.muted, text);
            return act;
        }
        rows(ui, "documentation-rows", model.lines())
            .map(Act::Row)
            .or(act)
    }

    pub(super) fn new_record_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut form: Box<NewRecord>,
    ) -> Option<Dialog> {
        let (mut create, mut open) = (false, true);
        modal.show(ctx, |ui| {
            let sizes = style::sizes(ui.ctx());
            let c = style::colors(ui.ctx());
            ui.set_width(sizes.dialog);
            ui.heading("New Decision Record");
            let title = components::hinted(ui, "Title", &mut form.title, "What was decided");
            if form.title.is_empty() && ui.memory(|m| m.focused().is_none()) {
                title.request_focus();
            }
            let mut changed = title.changed();
            let (names, instead) = (form.names.clone(), form.instead.clone());
            if names.len() > 1 {
                ui.horizontal(|ui| {
                    ui.label("Folder");
                    let of = &mut form.folder;
                    changed |= super::ignore_files_ui::one_of(ui, "Folder", &names, of);
                });
            }
            if instead.len() > 1 {
                ui.horizontal(|ui| {
                    ui.label("Supersedes");
                    let of = &mut form.instead_of;
                    changed |= super::ignore_files_ui::one_of(ui, "Supersedes", &instead, of);
                });
            }
            if changed {
                form.refresh(&self.ide);
            }
            if let Some(text) = form.said() {
                status(ui, c.muted, &text);
            }
            if let Some(draft) = form.draft() {
                egui::ScrollArea::vertical()
                    .id_salt("new-record")
                    .max_height(sizes.list_short)
                    .auto_shrink([false, true])
                    .show(ui, |ui| ui.monospace(&draft.text));
            }
            if let Some(why) = &form.why {
                status(ui, c.warning, why);
            }
            let can = form.draft().is_some();
            ui.horizontal(|ui| {
                create = ui.add_enabled(can, egui::Button::new("Create")).clicked();
                open &= !ui.button("Cancel").clicked();
            });
            let typing = ui.ctx().text_edit_focused();
            create |= can && typing && ui.input(|i| i.key_pressed(Key::Enter));
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if create && let Some(draft) = form.draft().cloned() {
            match self.ide.create_record(&draft) {
                Ok(doc) => {
                    if let Some(doc) = doc {
                        self.show_document(doc);
                    }
                    self.notify(Notice::Info(UNSAVED.into()));
                    return None;
                }
                Err(why) => form.why = Some(why),
            }
        }
        open.then_some(Dialog::NewRecord(form))
    }
}
