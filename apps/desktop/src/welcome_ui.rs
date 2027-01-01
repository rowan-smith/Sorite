//! The welcome page (Phase 3 035): the editor area with no folder open.
//! New Project, Clone, Open Folder, Open Workspace, and the recent
//! projects shared by every window, over
//! `ide_workbench::model::welcome`. Making or cloning a project opens,
//! trusts and starts nothing.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::commands::ids;
use ide_core::recent_projects::{Availability, RecentKind};
use ide_workbench::model::welcome::{self as model, NewProject, Step};

use super::{Dialog, Notice, SoriteApp};
use crate::style;

enum Act {
    Command(&'static str),
    NewProject,
    Clone,
    Open(PathBuf, RecentKind),
    Pin(String, bool),
    Remove(String),
    Locate(String),
    Search(String),
    /// A recent project's menu entry (the core registry's), on entry `n`.
    Menu(String, usize),
}

impl SoriteApp {
    pub(super) fn follow_welcome(&mut self) {
        let shown = self.ide.workspace().is_none();
        self.welcome.follow(&self.ide, shown);
    }

    /// The editor area with no folder open.
    pub(super) fn welcome_page(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let c = style::colors(ui.ctx());
        let s = style::spacing(ui.ctx());
        let width = style::sizes(ui.ctx()).dialog_wide;
        egui::ScrollArea::vertical()
            .id_salt("welcome")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(s.xl * 2.0);
                    let side = style::sizes(ui.ctx()).toolbar;
                    let (mark, _) =
                        ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
                    crate::icons::paint_mark(ui.painter(), mark);
                    ui.heading("Sorite");
                    ui.label(egui::RichText::new(ide_workbench::model::icons::TAGLINE).weak());
                    ui.add_space(s.l);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button("New Project…")
                            .on_hover_text("Make a project from a template")
                            .clicked()
                        {
                            acts.push(Act::NewProject);
                        }
                        if ui
                            .button("Clone…")
                            .on_hover_text("Clone a repository into a folder you pick")
                            .clicked()
                        {
                            acts.push(Act::Clone);
                        }
                        if ui.button("Open Folder…").clicked() {
                            acts.push(Act::Command(ids::OPEN_FOLDER));
                        }
                        if ui.button("Open Workspace…").clicked() {
                            acts.push(Act::Command("workspace.openFile"));
                        }
                    });
                    ui.add_space(s.l);
                });
                let menu = self.registry_entries(
                    ide_core::commands::MenuLocation::RecentProjectContext,
                    &self.command_scene(),
                );
                ui.vertical_centered(|ui| {
                    ui.set_max_width(width);
                    recent(ui, &self.welcome, &mut self.labels, &mut acts, &c, &menu);
                });
            });
        for act in acts {
            self.welcome_act(ui.ctx(), act);
        }
    }

    fn welcome_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Command(id) => self.run_command(id, ctx),
            Act::NewProject => self.open_new_project(),
            Act::Clone => self.clone_into_picked_folder(),
            Act::Open(path, kind) => self.open_recent(&path, kind),
            Act::Pin(id, on) => {
                let r = self.ide.pin_recent_project(&id, on);
                self.recent_change(r);
            }
            Act::Remove(id) => {
                let r = self.ide.remove_recent_project(&id);
                self.recent_change(r);
            }
            Act::Locate(id) => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    let r = self.ide.relocate_recent_project(&id, &folder);
                    self.recent_change(r);
                }
            }
            Act::Search(q) => self.welcome.search(&self.ide, q),
            Act::Menu(id, n) => {
                if let Some(p) = self.welcome.recent.get(n).cloned() {
                    self.run_on_recent(&id, &p, ctx);
                }
            }
        }
        ctx.request_repaint();
    }

    fn recent_change(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.notify(Notice::Warning(e));
        }
        self.welcome.stale();
    }

    /// Open a recent project: a folder, or a saved workspace file.
    pub(super) fn open_recent(&mut self, path: &Path, kind: RecentKind) {
        match kind {
            RecentKind::Folder => self.open_path(path),
            RecentKind::Workspace => {
                if let Err(err) = self.ide.open_workspace_definition(path) {
                    self.notify(Notice::Error(err.to_string()));
                }
            }
        }
    }

    pub(super) fn open_new_project(&mut self) {
        // The folder the last project lives in is the likely place.
        let parent = self
            .ide
            .recent_projects()
            .first()
            .and_then(|p| p.entry.path.parent().map(Path::to_path_buf));
        self.dialog = Some(Dialog::NewProject(Box::new(NewProject::new(
            &mut self.ide,
            parent.as_deref(),
        ))));
    }

    /// Clone: the person picks the folder the clone goes in; each version
    /// control provider's new-folder operation (Git's clone) is offered
    /// there and reviewed as usual.
    pub(super) fn clone_into_picked_folder(&mut self) {
        let Some(parent) = rfd::FileDialog::new()
            .set_title("Folder to clone into")
            .pick_folder()
        else {
            return;
        };
        match self.ide.vcs_new_project_offers(&parent) {
            Ok(offers) => {
                let first = offers.into_iter().find(|o| !o.operations.is_empty());
                match first {
                    Some(offer) => {
                        self.dialog = Some(Dialog::VcsOperation(Box::new(
                            ide_workbench::model::vcs_form::OperationForm::new(offer, 0),
                        )));
                    }
                    None => self.notify(Notice::Info(
                        "No version control provider can make a project here".into(),
                    )),
                }
            }
            Err(e) => self.notify(Notice::Warning(e)),
        }
    }

    /// The New Project dialog; `None` once it closed.
    pub(super) fn new_project_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut form: Box<NewProject>,
        escape: bool,
    ) -> Option<Box<NewProject>> {
        enum Do {
            Next,
            Run,
            Back,
            Stop,
            Pick,
            Open,
            Close,
        }
        form.follow(&self.ide);
        if matches!(form.step, Step::Running(_)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut action = None;
        let sizes = style::sizes(ctx);
        let c = style::colors(ctx);
        modal.show(ctx, |ui| {
            ui.set_width(sizes.dialog_wide);
            ui.heading("New Project");
            match form.step.clone() {
                Step::Choose => {
                    ui.label("Template");
                    let mut pick = None;
                    egui::ScrollArea::vertical()
                        .id_salt("new-project-templates")
                        .max_height(sizes.list_short)
                        .show(ui, |ui| {
                            for t in &form.templates {
                                let on = form.template.as_deref() == Some(&t.id);
                                let text = model::template_text(t);
                                let r = ui.radio(on, &text).on_hover_text(&t.template.description);
                                if r.clicked() {
                                    pick = Some(t.id.clone());
                                }
                            }
                        });
                    if let Some(id) = pick {
                        form.choose(&self.ide, &id);
                    }
                    let name = crate::workflows::named(
                        ui.add(
                            egui::TextEdit::singleline(&mut form.name)
                                .hint_text("Name")
                                .desired_width(sizes.field),
                        ),
                        "Project name",
                    );
                    if form.name.is_empty() {
                        name.request_focus();
                    }
                    ui.horizontal(|ui| {
                        crate::workflows::named(
                            ui.add(
                                egui::TextEdit::singleline(&mut form.parent)
                                    .hint_text("Folder to put it in")
                                    .desired_width(sizes.field),
                            ),
                            "Folder to put the project in",
                        );
                        if ui.button("Choose…").clicked() {
                            action = Some(Do::Pick);
                        }
                    });
                    if let Some(q) = &mut form.questions {
                        super::file_templates_ui::questions(ui, q);
                        ui.weak(ide_workbench::model::file_templates::about(&q.blueprint));
                    }
                    if form.blocker().is_none() {
                        ui.weak(format!("Creates {}", form.destination().display()));
                    }
                    if let Some(e) = &form.error {
                        let r = ui.colored_label(c.error, e);
                        r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, e));
                    }
                    if !form.output.is_empty() {
                        egui::CollapsingHeader::new("Tool output")
                            .id_salt("new-project-output")
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&form.output).monospace())
                                        .wrap(),
                                );
                            });
                    }
                    let tool = form.is_tool();
                    ui.horizontal(|ui| {
                        let label = if tool { "Review…" } else { "Create" };
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui
                            .add_enabled(form.blocker().is_none(), egui::Button::new(label))
                            .clicked()
                            || (enter && form.blocker().is_none())
                        {
                            action = Some(Do::Next);
                        }
                        if ui.button("Cancel").clicked() {
                            action = Some(Do::Close);
                        }
                    });
                }
                Step::Review(preview) => {
                    ui.label("This runs a tool on your computer. Check exactly what it will do:");
                    egui::Grid::new("new-project-review")
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (k, v) in model::preview_lines(&preview) {
                                ui.strong(k);
                                ui.add(egui::Label::new(egui::RichText::new(v).monospace()).wrap());
                                ui.end_row();
                            }
                        });
                    for line in &preview.disclosure {
                        ui.label(format!("• {line}"));
                    }
                    ui.weak("Nothing is opened, trusted or started afterwards.");
                    ui.horizontal(|ui| {
                        if ui.button("Run").clicked() {
                            action = Some(Do::Run);
                        }
                        // Back is the safe answer: Enter takes it.
                        if crate::components::safe_button(ui, "Back").clicked() {
                            action = Some(Do::Back);
                        }
                    });
                }
                Step::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label(format!("Making {}…", form.destination().display()));
                    });
                    if ui.button("Stop").clicked() {
                        action = Some(Do::Stop);
                    }
                }
                Step::Created(created) => {
                    let r = ui.label(format!("Made {}.", created.path.display()));
                    r.widget_info(|| {
                        WidgetInfo::labeled(
                            Role::Status,
                            true,
                            format!("Made {}", created.path.display()),
                        )
                    });
                    ui.weak("It opens untrusted, like any folder.");
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() {
                            action = Some(Do::Open);
                        }
                        if ui.button("Close").clicked() {
                            action = Some(Do::Close);
                        }
                    });
                }
            }
        });
        if escape && !matches!(form.step, Step::Running(_)) {
            action = Some(Do::Close);
        }
        match action {
            Some(Do::Next) => form.next(&mut self.ide),
            Some(Do::Run) => form.run(&mut self.ide),
            Some(Do::Back) => form.back(),
            Some(Do::Stop) => form.cancel_run(&mut self.ide),
            Some(Do::Pick) => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    form.parent = folder.to_string_lossy().into_owned();
                }
            }
            Some(Do::Open) => {
                if let Step::Created(created) = &form.step {
                    let (path, open) = (created.path.clone(), created.open.clone());
                    self.open_path(&path);
                    if let Some(file) = open {
                        self.open_file(&file);
                    }
                }
                return None;
            }
            Some(Do::Close) => return None,
            None => {}
        }
        Some(form)
    }
}

fn recent(
    ui: &mut egui::Ui,
    m: &model::Welcome,
    labels: &mut crate::labels::Labels,
    acts: &mut Vec<Act>,
    c: &style::Colors,
    menu: &[Vec<ide_workbench::model::commands::Entry>],
) {
    ui.horizontal(|ui| {
        ui.strong("Recent Projects");
        let mut q = m.query.clone();
        let r = ui.add(
            egui::TextEdit::singleline(&mut q)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        );
        r.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search recent projects"));
        if q != m.query {
            acts.push(Act::Search(q));
        }
    });
    if let Some(p) = &m.problem {
        ui.colored_label(c.warning, p);
    }
    if m.recent.is_empty() {
        ui.weak(if m.query.is_empty() {
            "Projects you open are listed here."
        } else {
            "No recent project matches."
        });
    }
    for (n, p) in m.recent.iter().enumerate() {
        let title = model::recent_title(p);
        let detail = model::recent_detail(p);
        let available = p.availability == Availability::Available;
        ui.horizontal(|ui| {
            let pin = if p.entry.pinned { "Unpin" } else { "Pin" };
            if ui
                .small_button(pin)
                .on_hover_text("Pinned projects stay at the top")
                .clicked()
            {
                acts.push(Act::Pin(p.entry.id.clone(), !p.entry.pinned));
            }
            if ui
                .small_button("Remove")
                .on_hover_text("Forget it here; the project is not touched")
                .clicked()
            {
                acts.push(Act::Remove(p.entry.id.clone()));
            }
            if !available
                && ui
                    .small_button("Locate…")
                    .on_hover_text("Point it at the folder it moved to")
                    .clicked()
            {
                acts.push(Act::Locate(p.entry.id.clone()));
            }
            let color = if available { c.text } else { c.muted };
            let r = labels.show(ui, title, color).interact(egui::Sense::click());
            r.widget_info(|| WidgetInfo::labeled(Role::Button, available, format!("Open {title}")));
            crate::components::context_menu(ui, &r, |ui| {
                for (i, entries) in menu.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    for e in entries {
                        let label = match e.id.as_str() {
                            ids::RECENT_PIN if p.entry.pinned => "Unpin",
                            ids::RECENT_PIN => "Pin",
                            _ => e.label.as_str(),
                        };
                        let enabled = e.enabled
                            && (available
                                || !matches!(
                                    e.id.as_str(),
                                    ids::RECENT_OPEN | ids::RECENT_OPEN_NEW_WINDOW
                                ));
                        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                            acts.push(Act::Menu(e.id.clone(), n));
                            ui.close();
                        }
                    }
                }
            });
            if r.on_hover_text(&detail).clicked() && available {
                acts.push(Act::Open(p.entry.path.clone(), p.entry.kind));
            }
        });
        labels.small(ui.ctx()).show(ui, &detail, c.muted);
    }
}
