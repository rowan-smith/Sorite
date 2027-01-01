//! The Scratchpads tool window, its commands and dialogs (P4E-044): draws
//! the rows of `ide_workbench::model::scratchpads` on the shared tree rows.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::scratchpads::{self as core, Keep};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::scratchpads::Row;

use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;
use crate::workflows::{self, Picked, Picker};

enum Act {
    Open(PathBuf),
    Rename(PathBuf),
    Pin(PathBuf, bool),
    Delete(PathBuf),
    Restore(PathBuf),
    Forget(PathBuf),
    New,
    Look,
}

fn row_id(row: &Row) -> egui::Id {
    match row {
        Row::Group { label, .. } => egui::Id::unique(("sorite-scratch-group", label)),
        Row::Item(item) => egui::Id::unique(("sorite-scratch", &item.path)),
    }
}

/// Where a new scratch goes, as the dialog offers it.
const PLACES: [(Keep, &str, &str); 3] = [
    (
        Keep::Folder,
        "This Folder",
        "Listed while this folder is open. Not part of the project.",
    ),
    (
        Keep::Everywhere,
        "Every Folder",
        "Listed whatever folder is open.",
    ),
    (
        Keep::Not,
        "Not Kept",
        "No file and not listed: closing the tab asks, and then it is gone.",
    ),
];

impl SoriteApp {
    /// Carry out a command of Scratchpad. Returns whether `id` was one.
    pub(super) fn run_scratchpads_command(&mut self, id: &str) -> bool {
        match id {
            core::SHOW => self.show_view(core::VIEW),
            core::NEW => self.ask_scratch(),
            core::FROM_SELECTION => {
                let source = self.active().and_then(|d| self.ide.scratch_source(d));
                let Some((text, extension)) = source else {
                    self.notify(Notice::Info("Select some text first.".into()));
                    return true;
                };
                self.new_scratch(self.scratch_keep(), &extension, &text);
            }
            _ => return false,
        }
        true
    }

    /// Where scratches go without being asked: with the open folder.
    fn scratch_keep(&self) -> Keep {
        if self.ide.roots().is_empty() {
            Keep::Everywhere
        } else {
            Keep::Folder
        }
    }

    fn ask_scratch(&mut self) {
        self.dialog = Some(Dialog::NewScratch {
            keep: self.scratch_keep(),
            picker: Picker::default(),
        });
    }

    fn new_scratch(&mut self, keep: Keep, extension: &str, text: &str) {
        match self.ide.new_scratch(keep, extension, text) {
            Ok(doc) => {
                self.show_document(doc);
                self.views.entry(doc).or_default().request_focus = true;
            }
            Err(why) => self.notify(Notice::Error(why)),
        }
    }

    /// The list is read while its window is shown, and only then.
    pub(super) fn follow_scratchpads(&mut self) {
        let shown = self.shell_view_shown(core::VIEW);
        self.ide.show_scratches(shown);
    }

    /// Save every scratch before Sorite closes. What cannot be saved is
    /// then among the unsaved files that are asked about.
    pub(super) fn settle_scratches(&mut self) {
        for (_, why) in self.ide.settle_scratches() {
            self.notify(Notice::Warning(why.to_string()));
        }
    }

    pub(super) fn new_scratch_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut keep: Keep,
        mut picker: Picker,
    ) -> Option<Dialog> {
        let mut kinds = self.ide.scratch_kinds();
        kinds.retain(|k| {
            let fits = |s: &str| ide_core::search::fuzzy_score(&picker.query, s).is_some();
            picker.query.is_empty() || fits(&k.name) || fits(&k.extension)
        });
        let names: Vec<String> = kinds
            .iter()
            .map(|k| format!("{} (.{})", k.name, k.extension))
            .collect();
        let mut picked = Picked::Nothing;
        let folder = !self.ide.roots().is_empty();
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.strong("New Scratch");
            ui.horizontal(|ui| {
                for (place, name, _) in PLACES {
                    let on = place != Keep::Folder || folder;
                    ui.add_enabled_ui(on, |ui| ui.radio_value(&mut keep, place, name));
                }
            });
            let c = style::colors(ui.ctx());
            let (_, _, what) = PLACES.iter().find(|p| p.0 == keep).expect("one of them");
            super::regex_play_ui::said(ui, c.muted, what);
            picked = workflows::picker(ui, &mut picker, "Filter languages", &names);
        });
        match picked {
            Picked::Chosen(at) => {
                let extension = kinds[at].extension.clone();
                self.new_scratch(keep, &extension, "");
                None
            }
            Picked::Cancelled => None,
            Picked::Nothing => Some(Dialog::NewScratch { keep, picker }),
        }
    }

    pub(super) fn rename_scratch_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        path: PathBuf,
        mut input: String,
        mut problem: Option<String>,
    ) -> Option<Dialog> {
        let (mut submit, mut open) = (false, true);
        modal.show(ctx, |ui| {
            ui.heading("Rename Scratch");
            let width = style::sizes(ui.ctx()).field;
            let field = egui::TextEdit::singleline(&mut input).desired_width(width);
            let field = workflows::named(ui.add(field), "Name");
            field.request_focus();
            let c = style::colors(ui.ctx());
            let hint = "Another extension, such as .sql, gives it another language.";
            super::regex_play_ui::said(ui, c.muted, hint);
            if let Some(why) = &problem {
                super::regex_play_ui::said(ui, c.warning, why);
            }
            submit = ui.input(|i| i.key_pressed(Key::Enter));
            open = !ui.input(|i| i.key_pressed(Key::Escape));
            ui.horizontal(|ui| {
                submit |= ui.button("Rename").clicked();
                open &= !ui.button("Cancel").clicked();
            });
        });
        if submit {
            match self.ide.rename_scratch(&path, &input) {
                Ok(new) => {
                    self.shell.navigation.renamed(&path, &new);
                    return None;
                }
                Err(why) => problem = Some(why),
            }
        }
        open.then_some(Dialog::RenameScratch {
            path,
            input,
            problem,
        })
    }

    fn delete_scratch(&mut self, path: &Path) {
        let doc = self.ide.documents().find(|d| d.path == path).map(|d| d.id);
        match self.ide.delete_scratch(path) {
            Ok(()) => {
                // Its tabs go with it, in every group.
                for group in 0..self.shell.groups.groups.len() {
                    if let Some(doc) = doc {
                        self.shell.close_tab(group, doc, None);
                        self.views.remove(&doc);
                    }
                }
            }
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    pub(super) fn scratchpads_view(&mut self, ui: &mut egui::Ui) {
        self.scratchpads.view(&self.ide, SystemTime::now());
        let mut act = self.scratchpads_bar(ui);
        let c = style::colors(ui.ctx());
        let status = self.scratchpads.status(self.ide.scratches().len());
        super::regex_play_ui::said(ui, c.muted, &status);
        if let Some(why) = self.ide.scratches_problem() {
            super::regex_play_ui::said(ui, c.warning, why);
        }
        act = self.scratchpads_rows(ui).or(act);
        let done = match act {
            None => return,
            Some(Act::Open(path)) => return self.open_file(&path),
            Some(Act::Rename(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.dialog = Some(Dialog::RenameScratch {
                    input: name.into_owned(),
                    path,
                    problem: None,
                });
                return;
            }
            Some(Act::New) => return self.ask_scratch(),
            Some(Act::Look) => return self.ide.look_for_scratches(),
            Some(Act::Delete(path)) => return self.delete_scratch(&path),
            Some(Act::Pin(path, pinned)) => self.ide.pin_scratch(&path, pinned),
            Some(Act::Restore(path)) => self.ide.restore_scratch(&path).map(|_| ()),
            Some(Act::Forget(path)) => self.ide.forget_scratch(&path),
        };
        if let Err(why) = done {
            self.notify(Notice::Warning(why));
        }
    }

    fn scratchpads_bar(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let mut act = None;
        let filter = &mut self.scratchpads.filter;
        let narrow = style::sizes(ui.ctx()).field_narrow;
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("Filter by name or text")
                    .desired_width(narrow),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter scratches"));
            if ui.button("New Scratch…").clicked() {
                act = Some(Act::New);
            }
            if icons::button(ui, Icon::Refresh, "Look for Scratches Again").clicked() {
                act = Some(Act::Look);
            }
        });
        act
    }

    fn scratchpads_rows(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            scratchpads: model,
            labels,
            ..
        } = self;
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let selected = model.selected_index();
        let row_h = components::row_height(ui);
        let icon = t.sizes.icon;
        let (mut act, mut key, mut click, mut fold) = (None, None, None, None);
        egui::ScrollArea::vertical()
            .id_salt("scratchpads-rows")
            .auto_shrink(false)
            .show_rows(ui, row_h, model.rows().len(), |ui, range| {
                for i in range {
                    let row = &model.rows()[i];
                    let tab_stop = Some(i) == selected || (selected.is_none() && i == 0);
                    let (name, level, expanded) = match row {
                        Row::Group {
                            label,
                            count,
                            expanded,
                        } => (format!("{label} {count}"), 1, Some(*expanded)),
                        Row::Item(item) => (item.says(), 2, None),
                    };
                    let chosen = Some(i) == selected;
                    let id = row_id(row);
                    let r = components::tree_row(
                        ui, id, row_h, &name, level, expanded, chosen, tab_stop,
                    );
                    let mid = r.rect.center().y;
                    let right = r.rect.right() - t.spacing.s;
                    let paint = |labels: &mut Labels, x: f32, text: &str, colour| {
                        if text.is_empty() || right - x < row_h {
                            return x;
                        }
                        let l = labels.lay(ui.ctx(), text, colour, right - x);
                        let s = Labels::size(ui.ctx(), &l);
                        labels.paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x + s.x + t.spacing.m
                    };
                    let sign = |x: f32| {
                        let size = egui::vec2(icon, icon);
                        egui::Rect::from_min_size(egui::pos2(x, mid - icon / 2.0), size)
                    };
                    let at = sign(r.rect.left() + t.spacing.s);
                    match row {
                        Row::Group {
                            label,
                            count,
                            expanded,
                        } => {
                            let way = if *expanded { Icon::Down } else { Icon::Chevron };
                            icons::paint(ui.painter(), at, way, c.muted);
                            let id = r.response.id.with("fold");
                            if ui.interact(at, id, egui::Sense::CLICK).clicked() {
                                fold = Some(label.clone());
                            }
                            let x = paint(labels, at.right() + t.spacing.s, label, c.text);
                            paint(labels, x, &count.to_string(), c.muted);
                        }
                        Row::Item(item) => {
                            let at = sign(at.right() + t.sizes.indent);
                            let (mark, colour) = match (item.pinned, item.deleted) {
                                (true, _) => (Icon::Bookmark, c.accent),
                                (_, true) => (Icon::File, c.muted),
                                _ => (Icon::File, c.accent),
                            };
                            icons::paint(ui.painter(), at, mark, colour);
                            let title = if item.deleted { c.muted } else { c.text };
                            let x = paint(labels, at.right() + t.spacing.s, &item.name, title);
                            let x = paint(labels, x, &item.when, c.muted);
                            paint(labels, x, &item.preview, c.muted);
                            let path = || item.path.clone();
                            let pin = if item.pinned { "Unpin" } else { "Pin" };
                            let menu = if item.deleted {
                                vec![
                                    ("Bring Back", Act::Restore(path())),
                                    ("Delete for Good", Act::Forget(path())),
                                ]
                            } else {
                                vec![
                                    ("Open", Act::Open(path())),
                                    ("Rename…", Act::Rename(path())),
                                    (pin, Act::Pin(path(), !item.pinned)),
                                    ("Delete", Act::Delete(path())),
                                ]
                            };
                            components::context_menu(ui, &r.response, |ui| {
                                for (text, what) in menu {
                                    if ui.button(text).clicked() {
                                        act = Some(what);
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                    if r.response.clicked() {
                        click = Some(i);
                    }
                    if let Some(k) = r.key {
                        key = Some((i, k));
                    }
                }
            });
        // A deleted one is brought back from its menu, not by a click.
        let open = |row: &Row| match row {
            Row::Item(item) if !item.deleted => Some(Act::Open(item.path.clone())),
            _ => None,
        };
        if let Some(label) = fold {
            model.toggle(&label);
            ui.ctx().request_repaint();
        } else if let Some(i) = click {
            model.select(i);
            act = open(&model.rows()[i]).or(act);
            ui.ctx().request_repaint();
        }
        if let Some((i, k)) = key {
            if selected.is_none() {
                model.select(i);
            }
            match k {
                TreeKey::Down => model.move_selection(1),
                TreeKey::Up => model.move_selection(-1),
                TreeKey::Left => model.expand_selected(false),
                TreeKey::Right => model.expand_selected(true),
                TreeKey::Enter => match model.selected_index().map(|i| model.rows()[i].clone()) {
                    Some(Row::Group { label, .. }) => model.toggle(&label),
                    Some(row) => act = open(&row).or(act),
                    None => {}
                },
            }
            ui.ctx().request_repaint();
            if k != TreeKey::Enter
                && let Some(i) = model.selected_index()
            {
                let id = row_id(&model.rows()[i]);
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        act
    }
}
