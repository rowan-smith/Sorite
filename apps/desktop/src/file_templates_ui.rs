//! The dialogs of Project and File Templates (P4E-039): New From Template
//! with every file as it will be, keeping a template as one's own, and the
//! list of those. What they hold and say is
//! `ide_workbench::model::file_templates`'.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::file_templates as core;
use ide_workbench::model::file_templates::{
    self as model, Blueprint, NewFromTemplate, Parameter, ParameterKind, Questions, Tone,
};

use super::regex_play_ui::said;
use super::{Dialog, Notice, SoriteApp};
use crate::components::hinted;
use crate::style;

/// A template that is about to be one of the person's own.
pub(crate) struct Keep {
    title: &'static str,
    text: String,
    read: Blueprint,
}

/// Lines of a template or a file that are shown, not edited.
fn lines(ui: &mut egui::Ui, name: &str, text: &str, height: f32) {
    egui::ScrollArea::both()
        .id_salt(name)
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let text = egui::RichText::new(text).monospace();
            let r = ui.add(egui::Label::new(text).extend().selectable(true));
            r.widget_info(|| WidgetInfo::labeled(Role::Document, true, name));
        });
}

fn note(ui: &mut egui::Ui, (tone, text): &(Tone, String)) {
    let c = style::colors(ui.ctx());
    let colour = match tone {
        Tone::Plain => c.muted,
        Tone::Warning => c.warning,
    };
    said(ui, colour, text);
}

/// The questions of a template. Returns whether an answer changed.
pub(super) fn questions(ui: &mut egui::Ui, q: &mut Questions) -> bool {
    let mut changed = false;
    let all: Vec<Parameter> = q.blueprint.parameters.clone();
    for p in &all {
        let mut answer = q.answer(&p.id).to_owned();
        let before = answer.clone();
        match p.kind {
            ParameterKind::Switch => {
                let mut on = answer == "true";
                ui.checkbox(&mut on, &p.label);
                answer = on.to_string();
            }
            ParameterKind::Choice => {
                ui.horizontal(|ui| {
                    ui.label(&p.label);
                    let name = format!("{}: {answer}", p.label);
                    egui::ComboBox::from_id_salt(("template-question", &p.id))
                        .selected_text(&before)
                        .show_ui(ui, |ui| {
                            for c in &p.choices {
                                ui.selectable_value(&mut answer, c.clone(), c);
                            }
                        })
                        .response
                        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
                });
            }
            _ => {
                let hint = if p.optional { "May be empty" } else { "" };
                let r = hinted(ui, &p.label, &mut answer, hint);
                if p.id == "name" && std::mem::take(&mut q.fresh) {
                    r.request_focus();
                }
            }
        }
        if answer != before
            && !(p.kind == ParameterKind::Switch && before.is_empty() && answer == "false")
        {
            q.set(&p.id, answer);
            changed = true;
        }
        if let Some(text) = q.note(p) {
            note(ui, &text);
        }
    }
    changed
}

impl SoriteApp {
    /// Carry out a command of Project and File Templates. Returns whether
    /// `id` was one.
    pub(super) fn run_file_templates_command(&mut self, id: &str) -> bool {
        match id {
            core::NEW => {
                // Beside the open file.
                let open = self.active().and_then(|d| self.ide.document(d));
                let folder = open.and_then(|d| d.path.parent().map(Path::to_path_buf));
                self.new_from_template(folder.as_deref());
            }
            core::FROM_FILE => {
                let Some(doc) = self.active() else {
                    return true;
                };
                match self.ide.template_from_document(doc) {
                    Ok(text) => self.keep_template("New Template From This File", text),
                    Err(why) => self.notify(Notice::Warning(why)),
                }
            }
            core::IMPORT => {
                let picker = rfd::FileDialog::new().add_filter("Template", &["toml"]);
                if let Some(file) = picker.pick_file() {
                    self.import_template(&file);
                }
            }
            core::OWN_LIST => {
                self.ide.read_own_templates();
                self.dialog = Some(Dialog::OwnTemplates);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn new_from_template(&mut self, folder: Option<&Path>) {
        let form = NewFromTemplate::new(&mut self.ide, folder);
        self.dialog = Some(Dialog::NewFromTemplate(Box::new(form)));
    }

    pub(crate) fn import_template(&mut self, file: &Path) {
        match self.ide.look_at_template(file) {
            Ok((_, text)) => self.keep_template("Import Template", text),
            Err(why) => {
                let text = format!("{} is no template: {why}.", file.display());
                self.notify(Notice::Warning(text));
            }
        }
    }

    fn keep_template(&mut self, title: &'static str, text: String) {
        match ide_core::file_templates::parse(&text) {
            Ok(read) => {
                self.dialog = Some(Dialog::KeepTemplate(Box::new(Keep { title, text, read })))
            }
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    pub(super) fn keep_template_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        keep: Box<Keep>,
    ) -> Option<Dialog> {
        let (mut save, mut open) = (false, true);
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog_wide);
            ui.heading(keep.title);
            ui.strong(&keep.read.name);
            let c = style::colors(ui.ctx());
            let about = model::about(&keep.read);
            if !about.is_empty() {
                said(ui, c.text, &about);
            }
            let text = "A template is text with questions in it. It runs nothing. Sorite keeps it \
                        in a file of your own, which opens for you to change.";
            said(ui, c.muted, text);
            lines(ui, "The template", &keep.text, style::sizes(ui.ctx()).list);
            ui.horizontal(|ui| {
                save = ui.button("Save").clicked();
                open &= !ui.button("Cancel").clicked();
            });
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if save {
            match self.ide.save_own_template(&keep.text) {
                Ok(path) => self.open_file(&path),
                Err(why) => self.notify(Notice::Warning(why)),
            }
            return None;
        }
        open.then_some(Dialog::KeepTemplate(keep))
    }

    pub(super) fn own_templates_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
    ) -> Option<Dialog> {
        let mut open = true;
        let mut edit: Option<PathBuf> = None;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.heading("Your Templates");
            let c = style::colors(ui.ctx());
            let folder = self.ide.own_templates_folder();
            said(
                ui,
                c.muted,
                &format!("The TOML files in {}.", folder.display()),
            );
            let all = self.ide.own_templates();
            if all.is_empty() {
                let text = "There are none yet. New Template From This File makes one from the \
                            file that is open.";
                said(ui, c.text, text);
            }
            egui::ScrollArea::vertical()
                .id_salt("own-templates")
                .max_height(style::sizes(ui.ctx()).list)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for own in all {
                        let file = own.file.file_name().unwrap_or_default().to_string_lossy();
                        ui.horizontal_wrapped(|ui| {
                            let r = ui.button("Edit");
                            r.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, format!("Edit {file}"))
                            });
                            if r.clicked() {
                                edit = Some(own.file.clone());
                            }
                            match &own.read {
                                Ok(b) => {
                                    ui.strong(&b.name);
                                    ui.colored_label(c.muted, &*file);
                                }
                                Err(why) => {
                                    ui.strong(&*file);
                                    ui.colored_label(c.warning, format!("Not read: {why}."));
                                }
                            }
                        });
                    }
                });
            open &= !ui.button("Close").clicked();
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if let Some(file) = edit {
            self.open_file(&file);
            return None;
        }
        open.then_some(Dialog::OwnTemplates)
    }

    pub(super) fn new_from_template_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut form: Box<NewFromTemplate>,
    ) -> Option<Dialog> {
        let (mut create, mut copy, mut open) = (false, false, true);
        modal.show(ctx, |ui| {
            let sizes = style::sizes(ui.ctx());
            ui.set_width(sizes.dialog_wide);
            ui.heading("New From Template");
            let mut changed = false;
            let names: Vec<String> = form.roots.iter().map(|r| r.display().to_string()).collect();
            changed |= super::ignore_files_ui::one_of(ui, "Project", &names, &mut form.root);
            changed |= hinted(ui, "Folder", &mut form.below, "The project's own").changed();
            if changed {
                form.refresh(&self.ide);
            }
            let mut pick = None;
            ui.columns(2, |ui| {
                let (left, right) = ui.split_at_mut(1);
                pick = catalogue(&mut left[0], &mut form, sizes.list);
                self.answers(&mut right[0], &mut form, sizes.list);
            });
            if let Some(id) = pick {
                form.choose(&self.ide, &id);
            }
            ui.separator();
            preview(ui, &mut form, sizes.list_short);
            if let Some(why) = &form.failed {
                said(ui, style::colors(ui.ctx()).warning, why);
            }
            let can = form.draft().is_some_and(core::Draft::is_free);
            ui.horizontal(|ui| {
                create = ui.add_enabled(can, egui::Button::new("Create")).clicked();
                let some = form.chosen().is_some();
                copy = ui
                    .add_enabled(some, egui::Button::new("Copy to Your Templates\u{2026}"))
                    .clicked();
                open &= !ui.button("Cancel").clicked();
            });
            // Enter in a field makes it; on a button it is the button's.
            let typing = ui.ctx().text_edit_focused();
            create |= can && typing && ui.input(|i| i.key_pressed(Key::Enter));
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if copy && let Some(t) = form.chosen() {
            match self.ide.template_as_file(&t.id) {
                Ok(text) => self.keep_template("Copy to Your Templates", text),
                Err(why) => self.notify(Notice::Warning(why)),
            }
            return self.dialog.take();
        }
        if create && let Some(draft) = form.draft().cloned() {
            match self.ide.create_from_draft(&draft) {
                Ok(doc) => {
                    if let Some(path) = doc
                        .and_then(|d| self.ide.document(d))
                        .map(|d| d.path.clone())
                    {
                        self.open_file(&path);
                    }
                    return None;
                }
                Err(why) => form.failed = Some(why),
            }
        }
        open.then_some(Dialog::NewFromTemplate(form))
    }

    fn answers(&self, ui: &mut egui::Ui, form: &mut NewFromTemplate, height: f32) {
        let Some(q) = &mut form.questions else {
            return;
        };
        let changed = egui::ScrollArea::vertical()
            .id_salt("template-questions")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let c = style::colors(ui.ctx());
                let changed = questions(ui, q);
                said(ui, c.muted, &model::about(&q.blueprint));
                changed
            });
        if changed.inner {
            form.refresh(&self.ide);
        }
    }
}

/// The templates, those of the folder's languages first. Returns the one
/// that was picked.
fn catalogue(ui: &mut egui::Ui, form: &mut NewFromTemplate, height: f32) -> Option<String> {
    let c = style::colors(ui.ctx());
    let search = egui::TextEdit::singleline(&mut form.search)
        .hint_text("Search templates")
        .desired_width(f32::INFINITY);
    let search = crate::workflows::named(ui.add(search), "Search templates");
    if form.questions.is_none() && ui.memory(|m| m.focused()).is_none() {
        search.request_focus();
    }
    let mut pick = None;
    egui::ScrollArea::vertical()
        .id_salt("template-list")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let mut group = None;
            for (t, here) in form.listed() {
                if group != Some(here) {
                    if here {
                        ui.colored_label(c.muted, "For this folder");
                    } else if group.is_some() {
                        ui.colored_label(c.muted, "Others");
                    }
                    group = Some(here);
                }
                let on = form.chosen().is_some_and(|chosen| chosen.id == t.id);
                let r = ui.radio(on, &t.blueprint.name);
                if r.on_hover_text(&t.blueprint.description).clicked() {
                    pick = Some(t.id.clone());
                }
            }
            if group.is_none() {
                said(ui, c.muted, "No template has these words.");
            }
        });
    pick
}

/// What is made: the files, and the text of one.
fn preview(ui: &mut egui::Ui, form: &mut NewFromTemplate, height: f32) {
    let c = style::colors(ui.ctx());
    if let Some(why) = form.blocker() {
        note(ui, &why);
    }
    let Some(draft) = form.draft() else {
        return;
    };
    if draft.is_free() {
        said(ui, c.text, &model::makes(draft));
    }
    let mut shown = form.shown.min(draft.files.len().saturating_sub(1));
    ui.horizontal_wrapped(|ui| {
        for (n, file) in draft.files.iter().enumerate() {
            ui.selectable_value(&mut shown, n, &file.label);
        }
    });
    if let Some(file) = draft.files.get(shown) {
        if file.text.is_empty() {
            said(ui, c.muted, "The file is empty.");
        } else {
            lines(ui, "The file's text", &file.text, height);
        }
    }
    said(
        ui,
        c.muted,
        "The files open unsaved. Undo Last Multi-File Change takes everything back.",
    );
    form.shown = shown;
}
