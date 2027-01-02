//! The Phase 3 035 commands a frontend carries out: the core's registry
//! lists them in its context menus (tabs, Explorer entries, recent
//! projects), the palette and the status bar; the native shell runs them
//! on the entry a menu was opened on, or on the active editor, through
//! the core's own setters (`ide_workbench::model::frontend_commands`).

use std::path::{Path, PathBuf};

use eframe::egui;
use ide_core::Notice;
use ide_core::commands::{MenuLocation, ids};
use ide_core::documents::DocumentId;
use ide_core::recent_projects::RecentProject;
use ide_workbench::model::commands::{self as wb_commands, Scene};
use ide_workbench::model::explorer::Key as TreeKey;
use ide_workbench::model::frontend_commands as fc;
use ide_workbench::model::shell::TabKey;
use ide_workbench::model::toolbar::Slot;

use super::shell_ui::TabAction;
use super::{Dialog, NameKind, SoriteApp};
use crate::workflows::{self, Picked, Picker};

/// A dialog of these commands.
pub(super) enum MenuDialog {
    /// A status bar picker on a document.
    Choose(Choice, DocumentId, Picker),
    /// A recent project's label.
    RecentLabel { id: String, input: String },
    /// Each folder's trust and sharing.
    Trust,
    /// The language services of a document.
    LanguageStatus(DocumentId),
    /// The welcome page over an open workspace.
    Welcome,
    /// Pick the coverage result to compare the newest one with.
    CompareCoverage(Picker),
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    LineEndings,
    Language,
    Indentation,
    /// The build configuration or variant the project's language server
    /// follows (P4-022).
    BuildContext,
}

/// Separates a project setting's key from its value in a
/// [`Choice::BuildContext`] choice; nothing after it clears the setting.
const KEY_VALUE: char = '\u{1f}';

impl SoriteApp {
    /// The core registry's menu at `location`, in its groups, without the
    /// entries the surface draws itself.
    pub(super) fn registry_entries(
        &self,
        location: MenuLocation,
        scene: &Scene,
    ) -> Vec<Vec<wb_commands::Entry>> {
        wb_commands::registry_entries(&self.ide, location, scene, &[])
    }

    pub(super) fn is_extension_command(&self, id: &str) -> bool {
        wb_commands::is_extension(&self.ide, id)
    }

    /// Run one of the frontend's 035 commands on the active editor (the
    /// palette, the application menu, a status item). False when `id` is
    /// not one of them.
    pub(super) fn run_frontend_command(&mut self, id: &str, ctx: &egui::Context) -> bool {
        match id {
            ids::CLOSE_OTHERS
            | ids::CLOSE_TO_THE_RIGHT
            | ids::CLOSE_SAVED
            | ids::CLOSE_ALL
            | ids::PIN_TAB
            | ids::SPLIT_RIGHT => {
                let group = self.shell.groups.active;
                match self.shell.groups.groups.get(group).and_then(|g| g.active) {
                    Some(key) => self.run_on_tab(id, group, key, ctx),
                    None => self.notify(Notice::Info("No editor is open".into())),
                }
            }
            ids::REOPEN_CLOSED => self.run_command("view.reopenClosedEditor", ctx),
            ids::COPY_PATH | ids::COPY_RELATIVE_PATH | ids::FIND_IN_FOLDER => {
                match self.active_file() {
                    Some(path) => self.run_on_path(id, &path, false, ctx),
                    None => self.notify(Notice::Info("Open a file first".into())),
                }
            }
            ids::OPEN_IN_TERMINAL => {
                let folder = self
                    .active_path()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
                    .or_else(|| self.ide.workspace().map(|w| w.root().to_path_buf()));
                match folder {
                    Some(folder) => self.run_on_path(id, &folder, true, ctx),
                    None => self.notify(Notice::Info("Open a folder first".into())),
                }
            }
            ids::NEW_FOLDER => {
                let folder = self
                    .active_path()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
                    .or_else(|| self.ide.workspace().map(|w| w.root().to_path_buf()));
                if let Some(folder) = folder {
                    self.ask_name(NameKind::NewFolder, folder);
                }
            }
            ids::DUPLICATE_FILE => {
                if let Some(key) = self
                    .active_path()
                    .and_then(|p| TreeKey::from_local(&self.ide, &p))
                {
                    self.duplicate_entry(&key);
                }
            }
            ids::REVEAL_IN_OS => match self.active_file() {
                Some(path) => self.run_on_path(id, &path, false, ctx),
                None => self.notify(Notice::Info("Open a file first".into())),
            },
            ids::SETTINGS_IMPORT => self.import_settings(),
            ids::TEST_IMPORT_COVERAGE => {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("Import Coverage Report")
                    .pick_file()
                {
                    match self.ide.import_coverage(&file) {
                        Ok(_) => self.show_view("tests"),
                        Err(err) => self.notify(Notice::Error(err)),
                    }
                }
            }
            ids::TEST_COMPARE_COVERAGE => {
                let runs = ide_workbench::model::tests_view::comparable_runs(&self.ide);
                if runs.len() < 2 {
                    self.notify(Notice::Info(
                        "Comparing needs two finished coverage results".into(),
                    ));
                } else {
                    self.dialog =
                        Some(Dialog::Menu(MenuDialog::CompareCoverage(Picker::default())));
                }
            }
            ids::TEST_CLEAR_COVERAGE => {
                self.tests.comparison = None;
                return false;
            }
            ids::NEW_WINDOW => self.start_window(None),
            ids::SHOW_WELCOME => {
                if self.ide.workspace().is_some() {
                    self.dialog = Some(Dialog::Menu(MenuDialog::Welcome));
                }
            }
            ids::SETTINGS_EXPORT => self.export_settings(),
            ids::CHANGE_LINE_ENDINGS
            | ids::CHANGE_LANGUAGE
            | ids::CHANGE_INDENTATION
            | ids::SELECT_BUILD_CONTEXT => {
                let choice = match id {
                    ids::CHANGE_LINE_ENDINGS => Choice::LineEndings,
                    ids::CHANGE_LANGUAGE => Choice::Language,
                    ids::SELECT_BUILD_CONTEXT => Choice::BuildContext,
                    _ => Choice::Indentation,
                };
                let declared = |app: &Self, doc: DocumentId| {
                    app.ide
                        .document(doc)
                        .and_then(|d| app.ide.build_context_choices(&d.path))
                        .is_some()
                };
                match self.active() {
                    Some(doc) if matches!(choice, Choice::BuildContext) && !declared(self, doc) => {
                        self.notify(Notice::Info(
                            "This file's project declares no build configurations or variants"
                                .into(),
                        ));
                    }
                    Some(doc) => {
                        self.dialog = Some(Dialog::Menu(MenuDialog::Choose(
                            choice,
                            doc,
                            Picker::default(),
                        )));
                    }
                    None => self.notify(Notice::Info("Open a file first".into())),
                }
            }
            ids::SWITCH_BRANCH => self.toolbar_open = Some(Slot::Branch),
            ids::SHOW_TRUST => self.dialog = Some(Dialog::Menu(MenuDialog::Trust)),
            ids::LANGUAGE_STATUS => {
                if let Some(doc) = self.active() {
                    self.dialog = Some(Dialog::Menu(MenuDialog::LanguageStatus(doc)));
                }
            }
            ids::SHOW_ACTIVITY => self.show_view("notifications"),
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    fn active_file(&self) -> Option<PathBuf> {
        let d = self.ide.document(self.active()?)?;
        (!d.untitled).then(|| d.path.clone())
    }

    /// A tab menu's built-in command, on that tab.
    pub(super) fn run_on_tab(&mut self, id: &str, group: usize, key: TabKey, ctx: &egui::Context) {
        match id {
            ids::CLOSE => self.tab_action(TabAction::Close(group, key), ctx),
            ids::CLOSE_OTHERS | ids::CLOSE_TO_THE_RIGHT | ids::CLOSE_SAVED | ids::CLOSE_ALL => {
                let Some(g) = self.shell.groups.groups.get(group) else {
                    return;
                };
                let at = g.tabs.iter().position(|k| *k == key).unwrap_or(0);
                let ide = &self.ide;
                let contributed = &self.contributed_tabs;
                let (close, kept) = fc::tabs_to_close(
                    id,
                    &g.tabs,
                    at,
                    |k| g.pinned.contains(k),
                    |k| match k {
                        TabKey::Document(d) => ide.document(*d).is_some_and(|d| d.is_dirty()),
                        TabKey::Contributed(t) => {
                            contributed.label(ide, *t).is_some_and(|l| l.dirty)
                        }
                        _ => false,
                    },
                );
                for k in close {
                    self.tab_action(TabAction::Close(group, k), ctx);
                }
                if !kept.is_empty() {
                    self.notify(Notice::Info(format!(
                        "{} with unsaved changes stayed open",
                        if kept.len() == 1 {
                            "1 tab".to_owned()
                        } else {
                            format!("{} tabs", kept.len())
                        }
                    )));
                }
            }
            ids::PIN_TAB => {
                let pinned = self
                    .shell
                    .groups
                    .groups
                    .get(group)
                    .is_some_and(|g| g.pinned.contains(&key));
                self.tab_action(TabAction::Pin(group, key, !pinned), ctx);
            }
            ids::SPLIT_RIGHT => self.tab_action(TabAction::Split(key), ctx),
            ids::REOPEN_CLOSED => self.run_command("view.reopenClosedEditor", ctx),
            ids::COPY_PATH | ids::COPY_RELATIVE_PATH | ids::REVEAL_IN_OS => {
                let path = match key {
                    TabKey::Document(d) | TabKey::Preview(d) => self
                        .ide
                        .document(d)
                        .filter(|d| !d.untitled)
                        .map(|d| d.path.clone()),
                    TabKey::Bytes(id) => self.ide.bytes(id).map(|b| b.path.clone()),
                    _ => None,
                };
                match path {
                    Some(path) => self.run_on_path(id, &path, false, ctx),
                    None => self.notify(Notice::Info("This tab has no file".into())),
                }
            }
            ids::SAVE => {
                if let TabKey::Document(d) = key {
                    self.save(d);
                }
            }
            _ => self.run_command(id, ctx),
        }
    }

    /// An Explorer entry's built-in command (the registry's entries the
    /// Explorer does not draw itself).
    pub(super) fn run_on_entry(
        &mut self,
        id: &str,
        key: &TreeKey,
        folder: bool,
        ctx: &egui::Context,
    ) {
        match key.to_local(&self.ide) {
            Some(path) => self.run_on_path(id, &path, folder, ctx),
            None => self.notify(Notice::Info("This entry is not a local file".into())),
        }
    }

    /// A path command on `path` (a folder when `folder`).
    fn run_on_path(&mut self, id: &str, path: &Path, folder: bool, ctx: &egui::Context) {
        match id {
            ids::MOVE_WITH_REFERENCES => match self.ide.file_move_availability(path) {
                Ok(()) => self.ask_name(super::NameKind::MoveWithReferences, path.to_path_buf()),
                Err(why) => self.notify(Notice::Info(why)),
            },
            ids::COPY_PATH | ids::RECENT_COPY_PATH => ctx.copy_text(path.display().to_string()),
            ids::COPY_RELATIVE_PATH => match fc::relative_text(&self.ide, path) {
                Some(text) => ctx.copy_text(text),
                None => self.notify(Notice::Info(
                    "The file is outside the workspace folders".into(),
                )),
            },
            ids::FIND_IN_FOLDER => {
                let folder = if folder {
                    Some(path.to_path_buf())
                } else {
                    path.parent().map(Path::to_path_buf)
                };
                let rel = folder.and_then(|f| fc::relative_text(&self.ide, &f));
                self.search.fields.include = match rel {
                    Some(rel) if !rel.is_empty() => format!("{rel}/**"),
                    _ => String::new(),
                };
                self.search.fields.show_scope = true;
                self.run_command(ids::FIND_IN_FILES, ctx);
            }
            ids::REVEAL_IN_OS | ids::RECENT_REVEAL => {
                if let Err(err) = self.ide.reveal_in_os(path) {
                    self.notify(Notice::Warning(err));
                }
            }
            ids::OPEN_IN_TERMINAL => {
                let at = if folder {
                    path.to_path_buf()
                } else {
                    path.parent()
                        .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
                };
                self.show_view("terminal");
                match self.ide.open_terminal_at(&at, 24, 80) {
                    Ok(t) => {
                        self.terminal.model.active = Some(t);
                        self.terminal.model.error = None;
                    }
                    Err(err) => {
                        self.terminal.model.error = Some(err.clone());
                        self.notify(Notice::Warning(err));
                    }
                }
            }
            ids::NEW_FOLDER => {
                let folder = if folder {
                    path.to_path_buf()
                } else {
                    path.parent()
                        .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
                };
                self.ask_name(NameKind::NewFolder, folder);
            }
            _ => self.run_command(id, ctx),
        }
    }

    /// A recent project's menu entry, on that project.
    pub(super) fn run_on_recent(&mut self, id: &str, p: &RecentProject, ctx: &egui::Context) {
        let result = match id {
            ids::RECENT_OPEN => {
                self.open_recent(&p.entry.path, p.entry.kind);
                Ok(())
            }
            ids::RECENT_OPEN_NEW_WINDOW => {
                self.start_window(Some(p.entry.path.clone()));
                Ok(())
            }
            ids::RECENT_PIN => self.ide.pin_recent_project(&p.entry.id, !p.entry.pinned),
            ids::RECENT_LABEL => {
                self.dialog = Some(Dialog::Menu(MenuDialog::RecentLabel {
                    id: p.entry.id.clone(),
                    input: p.entry.label.clone().unwrap_or_default(),
                }));
                Ok(())
            }
            ids::RECENT_RELOCATE => match rfd::FileDialog::new().pick_folder() {
                Some(folder) => self.ide.relocate_recent_project(&p.entry.id, &folder),
                None => Ok(()),
            },
            ids::RECENT_REMOVE => self.ide.remove_recent_project(&p.entry.id),
            ids::RECENT_COPY_PATH => {
                ctx.copy_text(p.entry.path.display().to_string());
                Ok(())
            }
            ids::RECENT_REVEAL => self.ide.reveal_in_os(&p.entry.path),
            _ => {
                self.run_command(id, ctx);
                Ok(())
            }
        };
        if let Err(e) = result {
            self.notify(Notice::Warning(e));
        }
        self.welcome.stale();
    }

    fn duplicate_entry(&mut self, key: &TreeKey) {
        use ide_workbench::model::files::{self, Preview};
        let ran = files::duplicate(&self.ide, key).and_then(|plan| {
            files::run(&mut self.ide, &plan)
                .map(|_| ())
                .map_err(|p| match p {
                    Preview::Refused(why) => why.join("; "),
                    Preview::Unsaved(name) => format!("{name} has unsaved changes"),
                    Preview::Steps(_) => String::new(),
                })
        });
        if let Err(err) = ran
            && !err.is_empty()
        {
            self.notify(Notice::Error(err));
        }
    }

    /// Another window of this program, on `path` or on what the startup
    /// plan opens. Tests record the request instead.
    fn start_window(&mut self, path: Option<PathBuf>) {
        #[cfg(test)]
        {
            self.windows_started.push(path);
        }
        #[cfg(not(test))]
        if let Err(err) = crate::start_again(path.as_deref()) {
            self.notify(Notice::Error(format!("Could not open a new window: {err}")));
        }
    }

    fn export_settings(&mut self) {
        let Some(file) = rfd::FileDialog::new()
            .set_file_name("sorite-settings.toml")
            .save_file()
        else {
            return;
        };
        match self.ide.export_settings_to(&file) {
            Ok(_) => self.notify(Notice::Info(format!(
                "Settings exported to {} (secrets are never exported)",
                file.display()
            ))),
            Err(err) => self.notify(Notice::Error(err)),
        }
    }

    fn import_settings(&mut self) {
        let Some(file) = rfd::FileDialog::new()
            .add_filter("Settings", &["toml"])
            .pick_file()
        else {
            return;
        };
        match self.ide.import_settings_from(&file) {
            Ok(report) => {
                let mut text = format!(
                    "Imported {} settings ({} already set)",
                    report.applied.len(),
                    report.unchanged
                );
                if !report.skipped.is_empty() {
                    let skipped: Vec<String> = report
                        .skipped
                        .iter()
                        .take(5)
                        .map(|(key, why)| format!("{key}: {why}"))
                        .collect();
                    text.push_str(&format!(
                        "; {} skipped: {}",
                        report.skipped.len(),
                        skipped.join("; ")
                    ));
                }
                if report.restart_needed {
                    text.push_str(". Some take effect after a restart");
                }
                self.notify(Notice::Info(text));
            }
            Err(err) => self.notify(Notice::Error(err)),
        }
    }

    /// One frame of a dialog of these commands; `None` closes it.
    pub(super) fn menu_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        dialog: MenuDialog,
        escape: bool,
    ) -> Option<MenuDialog> {
        if escape {
            return None;
        }
        match dialog {
            MenuDialog::Choose(choice, doc, mut picker) => {
                let path = self.ide.document(doc)?.path.clone();
                let (title, items) = self.choices(choice, doc);
                let shown: Vec<String> = items.iter().map(|(label, _)| label.clone()).collect();
                let filtered: Vec<usize> = (0..shown.len())
                    .filter(|&i| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, &shown[i]).is_some()
                    })
                    .collect();
                let list: Vec<String> = filtered.iter().map(|&i| shown[i].clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(title);
                    picked = workflows::picker(ui, &mut picker, "Filter", &list);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let value = items[filtered[i]].1.clone();
                        self.apply_choice(choice, doc, &path, &value);
                        None
                    }
                    Picked::Cancelled => None,
                    Picked::Nothing => Some(MenuDialog::Choose(choice, doc, picker)),
                }
            }
            MenuDialog::RecentLabel { id, mut input } => {
                let mut done = None;
                modal.show(ctx, |ui| {
                    ui.heading("Set Label");
                    let label = ui.label("Label (empty to remove):");
                    let r = ui
                        .add(egui::TextEdit::singleline(&mut input))
                        .labelled_by(label.id);
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Set").clicked() || enter {
                            done = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            done = Some(false);
                        }
                    });
                });
                match done {
                    Some(true) => {
                        let text = input.trim();
                        let label = (!text.is_empty()).then_some(text);
                        if let Err(e) = self.ide.label_recent_project(&id, label) {
                            self.notify(Notice::Warning(e));
                        }
                        self.welcome.stale();
                        None
                    }
                    Some(false) => None,
                    None => Some(MenuDialog::RecentLabel { id, input }),
                }
            }
            MenuDialog::Trust => {
                let roots = ide_workbench::model::explorer::root_rows(&self.ide);
                let mut action = None;
                let mut close = false;
                modal.show(ctx, |ui| {
                    ui.heading("Workspace Trust");
                    ui.label(
                        "Trusted folders may run their code: builds, tasks, language servers, terminals. Sharing lets AI and other external services read the folder.",
                    );
                    for r in &roots {
                        ui.separator();
                        ui.strong(&r.label);
                        ui.horizontal(|ui| {
                            ui.label(if r.trusted { "Trusted" } else { "Restricted" });
                            let t = if r.trusted { "Restrict" } else { "Trust…" };
                            if ui.button(t).clicked() {
                                action = Some(
                                    ide_workbench::model::roots::RootAction::SetTrust(
                                        r.id, !r.trusted,
                                    ),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(if r.sharing { "Sharing on" } else { "Sharing off" });
                            let s = if r.sharing { "Turn Off" } else { "Allow…" };
                            if ui.button(s).clicked() {
                                action = Some(
                                    ide_workbench::model::roots::RootAction::SetSharing(
                                        r.id, !r.sharing,
                                    ),
                                );
                            }
                        });
                    }
                    ui.separator();
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                if let Some(action) = action {
                    // A grant asks for confirmation in its own dialog.
                    self.root_action(action);
                    if self.dialog.is_some() {
                        return None;
                    }
                }
                (!close).then_some(MenuDialog::Trust)
            }
            MenuDialog::LanguageStatus(doc) => {
                let d = self.ide.document(doc)?;
                let name = d
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let s = self.ide.language_status(doc);
                let mut lines = vec![format!("Language: {}", s.language)];
                lines.push(match s.grammar {
                    Some(g) => format!("Syntax: Tree-sitter ({})", g.name()),
                    None if s.syntax_too_large => "Syntax: off (file over 1 MiB)".into(),
                    None => "Syntax: none".into(),
                });
                lines.push(
                    match ide_workbench::model::status::language_badge(&s.semantic) {
                        Some((text, tooltip, _)) => format!("Language server: {text}. {tooltip}"),
                        None => "Language server: none for this file".into(),
                    },
                );
                if let Some(who) = &s.third_party {
                    lines.push(format!("Third-party server, from {who}"));
                }
                let mut close = false;
                let mut change = false;
                modal.show(ctx, |ui| {
                    ui.heading(format!("Language Services: {name}"));
                    for l in &lines {
                        ui.label(l);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Change Language Mode…").clicked() {
                            change = true;
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                if change {
                    return Some(MenuDialog::Choose(Choice::Language, doc, Picker::default()));
                }
                (!close).then_some(MenuDialog::LanguageStatus(doc))
            }
            MenuDialog::CompareCoverage(mut picker) => {
                let runs = ide_workbench::model::tests_view::comparable_runs(&self.ide);
                let (newest, older) = runs.split_first()?;
                let shown: Vec<String> = older
                    .iter()
                    .map(ide_workbench::model::tests_view::coverage_text)
                    .collect();
                let filtered: Vec<usize> = (0..shown.len())
                    .filter(|&j| {
                        picker.query.is_empty()
                            || ide_core::search::fuzzy_score(&picker.query, &shown[j]).is_some()
                    })
                    .collect();
                let list: Vec<String> = filtered.iter().map(|&j| shown[j].clone()).collect();
                let mut picked = Picked::Nothing;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog);
                    ui.strong(format!("Compare {} with…", newest.label));
                    picked = workflows::picker(ui, &mut picker, "Filter results", &list);
                });
                match picked {
                    Picked::Chosen(i) => {
                        let before = older[filtered[i]].id;
                        match self.ide.compare_coverage(before, newest.id) {
                            Ok(c) => {
                                self.tests.comparison = Some(c);
                                self.show_view("tests");
                            }
                            Err(err) => self.notify(Notice::Error(err)),
                        }
                        None
                    }
                    Picked::Cancelled => None,
                    Picked::Nothing => Some(MenuDialog::CompareCoverage(picker)),
                }
            }
            MenuDialog::Welcome => {
                let mut close = false;
                modal.show(ctx, |ui| {
                    ui.set_width(crate::style::sizes(ui.ctx()).dialog_wide);
                    ui.set_max_height(ctx.content_rect().height() * 0.8);
                    self.welcome.follow(&self.ide, true);
                    self.welcome_page(ui);
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                (!close && self.dialog.is_none()).then_some(MenuDialog::Welcome)
            }
        }
    }

    /// A picker's title and its choices (label, value).
    fn choices(&self, choice: Choice, doc: DocumentId) -> (&'static str, Vec<(String, String)>) {
        match choice {
            Choice::LineEndings => {
                let current = self
                    .ide
                    .document(doc)
                    .map(|d| d.text.line_ending())
                    .unwrap_or_default();
                let items = fc::line_ending_choices(current)
                    .into_iter()
                    .map(|(label, e)| (label, e.label().to_owned()))
                    .collect();
                ("Line Endings (applied when saved)", items)
            }
            Choice::Language => {
                let items = fc::language_choices(&self.ide)
                    .into_iter()
                    .map(|(id, name)| (format!("{name} ({id})"), id))
                    .collect();
                ("Language for Files Like This One", items)
            }
            Choice::Indentation => {
                let items = fc::indentation_choices()
                    .into_iter()
                    .map(|(label, _)| (label.clone(), label))
                    .collect();
                ("Indentation for This Language", items)
            }
            Choice::BuildContext => {
                let path = self.ide.document(doc).map(|d| d.path.clone());
                let items = path
                    .and_then(|p| self.ide.build_context_choices(&p))
                    .map(|(_, choices)| {
                        choices
                            .into_iter()
                            .map(|(key, value, current)| {
                                let what = match key {
                                    "project.configuration" => "Configuration",
                                    _ => "Variant",
                                };
                                let shown = value.as_deref().unwrap_or("server default");
                                let mark = if current { "  (current)" } else { "" };
                                (
                                    format!("{what}: {shown}{mark}"),
                                    format!("{key}{KEY_VALUE}{}", value.unwrap_or_default()),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                ("Build Configuration for This Project", items)
            }
        }
    }

    fn apply_choice(&mut self, choice: Choice, doc: DocumentId, path: &Path, value: &str) {
        let result = match choice {
            Choice::LineEndings => {
                let ending = fc::line_ending_choices(Default::default())
                    .into_iter()
                    .map(|(_, e)| e)
                    .find(|e| e.label() == value);
                match ending {
                    Some(e) => self.ide.set_document_line_ending(doc, e),
                    None => Ok(()),
                }
            }
            Choice::Language => match fc::association_glob(path) {
                Some(glob) => self
                    .ide
                    .set_setting_entry("files.associations", &glob, Some(value))
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                None => Err("this file has no name to associate".into()),
            },
            Choice::Indentation => {
                let language = self
                    .ide
                    .document(doc)
                    .map(|d| d.language.as_str().to_owned());
                let chosen = fc::indentation_choices()
                    .into_iter()
                    .find(|(label, _)| label == value)
                    .map(|(_, c)| c);
                match (language, chosen) {
                    (Some(l), Some(c)) => fc::set_indentation(&mut self.ide, &l, c),
                    _ => Ok(()),
                }
            }
            Choice::BuildContext => match (
                self.ide.build_context_choices(path),
                value.split_once(KEY_VALUE),
            ) {
                (Some((project, _)), Some((key, value))) => self
                    .ide
                    .set_project_setting(&project, key, (!value.is_empty()).then_some(value))
                    .map(|()| {
                        // How far the choice reached the language server:
                        // requested, applied at its launch, or not at all.
                        let name = self
                            .ide
                            .project(&project)
                            .and_then(|p| p.root.file_name())
                            .map_or_else(|| project.clone(), |n| n.to_string_lossy().into_owned());
                        if let Some(text) = self.ide.semantic_context(&project).describe(&name) {
                            self.notify(Notice::Info(text));
                        }
                    }),
                _ => Ok(()),
            },
        };
        if let Err(e) = result {
            self.notify(Notice::Error(e));
        }
    }
}
