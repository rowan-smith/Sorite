//! The native Local History view (NF-012): copies of the active file
//! (opt-in per workspace folder), deleted files with copies and recent
//! file operations, as the WebView's `HistoryPanel.tsx` shows them. The
//! state and the core calls are `ide_workbench::model::history`; this
//! file only draws them and sends the choices back.

use std::time::SystemTime;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::vcs::diff::DiffSide;
use ide_workbench::model::files;
use ide_workbench::model::history::{self, Copies, Ready, Then};

use super::SoriteApp;

/// What a click in the view asks for (carried out after drawing).
enum Ask {
    Enable(ide_core::workspace::RootId, bool),
    Read(String, Then),
    ConfirmClear(bool),
    Clear(ide_core::workspace::RootId),
    Undo(ide_core::resources::ResourceTxnId),
}

impl SoriteApp {
    pub(super) fn history_view(&mut self, ui: &mut egui::Ui) {
        let now = SystemTime::now();
        let active = self.active();
        let state = history::file_state(&mut self.ide, active);
        let deleted = history::deleted(&mut self.ide);
        let operations = files::operations(&self.ide);
        let muted = crate::style::colors(ui.ctx()).muted;
        let mut ask = None;

        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match &state {
                    None => {
                        ui.weak("Open a file to see its history.");
                    }
                    Some(file) => {
                        let mut on = file.enabled;
                        let toggle = ui.checkbox(
                            &mut on,
                            format!("Keep local copies for {}", file.folder_label),
                        );
                        if toggle.changed() {
                            ask = Some(Ask::Enable(file.folder, on));
                        }
                        ui.weak("Copies stay on this computer, in a private folder, and are never uploaded.");
                        match &file.copies {
                            Copies::Off => {
                                ui.weak("Local history is off for this folder.");
                            }
                            Copies::Excluded(reason) => {
                                ui.weak(format!("No copies are kept of this file: {reason}."));
                            }
                            Copies::Loading => {
                                ui.weak("Loading…");
                            }
                            Copies::Ready(entries) if entries.is_empty() => {
                                ui.weak("No copies yet.");
                            }
                            Copies::Ready(entries) => {
                                let list = ui.scope(|ui| {
                                    for entry in entries {
                                        ui.horizontal(|ui| {
                                            self.labels.show(ui, &entry.label, ui.visuals().text_color());
                                            ui.label(
                                                egui::RichText::new(history::age(entry.time, now))
                                                    .color(muted),
                                            );
                                            let compare = ui.button("Compare");
                                            compare.widget_info(|| {
                                                WidgetInfo::labeled(
                                                    Role::Button,
                                                    true,
                                                    format!("Compare with the copy from {}", entry.label),
                                                )
                                            });
                                            if compare.clicked() {
                                                ask = Some(Ask::Read(entry.id.clone(), Then::Compare));
                                            }
                                            let restore = ui.button("Restore…");
                                            restore.widget_info(|| {
                                                WidgetInfo::labeled(
                                                    Role::Button,
                                                    true,
                                                    format!("Restore the copy from {}…", entry.label),
                                                )
                                            });
                                            if restore.clicked() {
                                                ask = Some(Ask::Read(
                                                    entry.id.clone(),
                                                    Then::Restore(file.file.clone()),
                                                ));
                                            }
                                        });
                                    }
                                });
                                let id = list.response.id;
                                ui.ctx().accesskit_node_builder(id, |b| {
                                    b.set_role(Role::List);
                                    b.set_label("Copies");
                                });
                            }
                        }
                        if self.history.confirm_clear {
                            ui.label("Remove every kept copy of this folder's files?");
                            ui.horizontal(|ui| {
                                if ui.button("Cancel").clicked() {
                                    ask = Some(Ask::ConfirmClear(false));
                                }
                                if ui.button("Remove copies").clicked() {
                                    ask = Some(Ask::Clear(file.folder));
                                }
                            });
                        } else if ui.button("Clear History…").clicked() {
                            ask = Some(Ask::ConfirmClear(true));
                        }
                    }
                }
                if self.history.waiting() {
                    ui.weak("Reading the copy…");
                }

                ui.separator();
                ui.strong("Deleted Files");
                match &deleted {
                    None => {
                        ui.weak("Loading…");
                    }
                    Some(files) if files.is_empty() => {
                        ui.weak("No deleted files with copies.");
                    }
                    Some(files) => {
                        for f in files {
                            ui.horizontal(|ui| {
                                self.labels.show(ui, &f.shown, ui.visuals().text_color());
                                ui.label(
                                    egui::RichText::new(history::age(f.entry.time, now))
                                        .color(muted),
                                );
                                let restore = ui.button("Restore…");
                                restore.widget_info(|| {
                                    WidgetInfo::labeled(
                                        Role::Button,
                                        true,
                                        format!("Restore {}…", f.shown),
                                    )
                                });
                                if restore.clicked() {
                                    ask = Some(Ask::Read(
                                        f.entry.id.clone(),
                                        Then::Restore(f.file.clone()),
                                    ));
                                }
                            });
                        }
                    }
                }

                ui.separator();
                ui.strong("File Operations");
                if operations.is_empty() {
                    ui.weak("None yet.");
                }
                for op in &operations {
                    ui.horizontal(|ui| {
                        self.labels
                            .show(ui, &op.title, ui.visuals().text_color())
                            .on_hover_text(op.steps.join("\n"));
                        ui.label(
                            egui::RichText::new(history::operation_status(op)).color(muted),
                        );
                        let undo = ui.add_enabled(op.undoable, egui::Button::new("Undo"));
                        undo.widget_info(|| {
                            WidgetInfo::labeled(
                                Role::Button,
                                op.undoable,
                                format!("Undo {}", op.title),
                            )
                        });
                        if undo.clicked() {
                            ask = Some(Ask::Undo(op.id));
                        }
                    });
                    if let Some(failed) = &op.failed {
                        ui.label(egui::RichText::new(failed).color(muted));
                    }
                }
            });

        match ask {
            None => {}
            Some(Ask::Enable(folder, on)) => {
                if let Err(err) = history::set_enabled(&mut self.ide, folder, on) {
                    self.notify(Notice::Error(format!(
                        "Could not change local history: {err}"
                    )));
                }
            }
            Some(Ask::Read(id, then)) => {
                // The core compares a copy with the editor (NF-028); the
                // copy's text is read for a side-by-side view only when it
                // can't.
                if matches!(then, Then::Compare)
                    && let Some(path) = self
                        .active()
                        .and_then(|d| self.ide.document(d))
                        .map(|d| d.path.clone())
                    && self.open_core_comparison(
                        path,
                        DiffSide::LocalCopy(id.clone()),
                        DiffSide::Buffer,
                        "local-copy",
                        "Copy ↔ editor",
                    )
                {
                    return;
                }
                if let Some(ready) = self.history.request(&mut self.ide, &id, then) {
                    self.history_ready(ready);
                }
            }
            Some(Ask::ConfirmClear(on)) => self.history.confirm_clear = on,
            Some(Ask::Clear(folder)) => {
                self.history.confirm_clear = false;
                history::clear(&mut self.ide, folder);
            }
            Some(Ask::Undo(id)) => {
                if let Err(err) = files::undo(&mut self.ide, id) {
                    self.notify(Notice::Error(format!("Could not undo: {err}")));
                }
            }
        }
    }

    /// Finish a waiting read of a copy, if the core has it.
    pub(super) fn poll_history(&mut self) {
        if let Some(ready) = self.history.poll(&self.ide) {
            self.history_ready(ready);
        }
    }

    fn history_ready(&mut self, ready: Ready) {
        match ready {
            Ready::Failed(err) => {
                self.notify(Notice::Error(format!("Could not read the copy: {err}")));
            }
            Ready::Text {
                then: Then::Compare,
                id,
                text,
            } => {
                let Some(doc) = self.active() else { return };
                let label = history::file_state(&mut self.ide, Some(doc))
                    .and_then(|s| match s.copies {
                        Copies::Ready(e) => e.into_iter().find(|e| e.id == id).map(|e| e.label),
                        _ => None,
                    })
                    .unwrap_or_else(|| "an earlier copy".into());
                let mine = self
                    .ide
                    .document(doc)
                    .map(|d| d.text.text())
                    .unwrap_or_default();
                self.dialog = Some(super::Dialog::Compare {
                    id: doc,
                    title: format!("Compare with the copy from {label}"),
                    left: format!("Copy from {label}"),
                    disk: text,
                    mine,
                });
            }
            Ready::Text {
                then: Then::Restore(file),
                id,
                ..
            } => {
                let Some(path) = file.to_local(&self.ide) else {
                    self.notify(Notice::Error(
                        "Could not restore: the folder is no longer in the workspace".into(),
                    ));
                    return;
                };
                match self.ide.propose_history_restore(&path, &id) {
                    Ok(proposal) => self.review(proposal),
                    Err(err) => self.notify(Notice::Error(format!("Could not restore: {err}"))),
                }
            }
        }
    }
}
