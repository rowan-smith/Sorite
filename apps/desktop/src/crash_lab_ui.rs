//! The Crash Lab window (P4E-055): draws `ide_workbench::model::crash_lab`.
//! A crash is read when the person asks for it. Nothing of it is run, and no
//! debugger is started.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::crash_lab::{COPY, PROGRAM, SHOW, VIEW};
use ide_workbench::model::crash_lab::{self as model, Line, What};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// Lines of the field for the text of a panic.
const TEXT_ROWS: usize = 8;

enum Act {
    Choose,
    Program,
    Copy,
    Cancel,
    Close,
    Toggle(Line),
    Source(PathBuf, u32),
}

/// What the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CrashAsk {
    /// A crash file, or the text of a panic.
    Crash { text: String },
    /// The program that the crash belongs to.
    Program,
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_crash_lab_command(&mut self, id: &str, ctx: &egui::Context) -> bool {
        match id {
            SHOW => self.choose_crash(),
            PROGRAM => self.choose_crash_program(),
            COPY => self.copy_crash(ctx),
            _ => return false,
        }
        true
    }

    fn choose_crash(&mut self) {
        let shown = self.ide.crash().and_then(|c| c.path.as_ref());
        self.dialog = Some(Dialog::ShowCrash {
            input: shown.map(|p| p.display().to_string()).unwrap_or_default(),
            ask: CrashAsk::Crash {
                text: String::new(),
            },
        });
    }

    fn choose_crash_program(&mut self) {
        let Some(read) = self.ide.crash().filter(|c| c.path.is_some()) else {
            let why = "Open a core file or a minidump first.";
            self.notify(Notice::Info(why.into()));
            return;
        };
        let program = read.program.as_ref().map(|p| p.display().to_string());
        self.dialog = Some(Dialog::ShowCrash {
            input: program.unwrap_or_default(),
            ask: CrashAsk::Program,
        });
    }

    /// Read a crash file and show it.
    pub(super) fn show_crash(&mut self, path: &Path) {
        match self.ide.show_crash(path) {
            Ok(()) => self.show_view(VIEW),
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    fn copy_crash(&mut self, ctx: &egui::Context) {
        let Some(read) = self.ide.crash() else {
            self.notify(Notice::Info("No crash is shown.".into()));
            return;
        };
        let roots: Vec<&Path> = self.ide.roots().iter().map(|r| r.root()).collect();
        let text = model::report(read, &roots);
        ctx.copy_text(text);
        self.notify(Notice::Info(
            "Copied without paths of this computer and without memory.".into(),
        ));
    }

    /// Each frame: let go of everything when the extension is off.
    pub(super) fn follow_crash_lab(&mut self) {
        if self.ide.crash().is_none() && !self.crash_lab.is_empty() {
            self.crash_lab.clear();
        }
    }

    pub(super) fn show_crash_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut input: String,
        mut ask: CrashAsk,
    ) -> Option<Dialog> {
        let (mut open, mut keep) = (None, true);
        let (title, what, go) = match &ask {
            CrashAsk::Crash { .. } => (
                "Open a Crash",
                "A core file, a minidump, or a log with a panic of Rust, in an open folder:",
                "Open",
            ),
            CrashAsk::Program => (
                "Choose the Program of the Crash",
                "The program or library as it was when it crashed, in an open folder:",
                "Use",
            ),
        };
        modal.show(ctx, |ui| {
            ui.heading(title);
            let wide = style::sizes(ui.ctx()).field_wide;
            let label = ui.label(what);
            let first = ui.memory(|m| m.focused().is_none());
            let response = ui
                .add(egui::TextEdit::singleline(&mut input).desired_width(wide))
                .labelled_by(label.id);
            if first {
                response.request_focus();
            }
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let CrashAsk::Crash { text } = &mut ask {
                let label = ui.label("Or paste what the panic wrote:");
                egui::ScrollArea::vertical()
                    .id_salt("crash-text")
                    .max_height(components::row_height(ui) * TEXT_ROWS as f32)
                    .show(ui, |ui| {
                        let field = egui::TextEdit::multiline(text)
                            .code_editor()
                            .desired_rows(TEXT_ROWS)
                            .desired_width(wide);
                        ui.add(field).labelled_by(label.id);
                    });
            }
            ui.horizontal(|ui| {
                if ui.button(go).clicked() || enter {
                    open = Some(super::expand_home(input.trim()));
                }
                if ui.button("Browse…").clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    input = file.display().to_string();
                    open = Some(file);
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        let Some(path) = open else {
            return keep.then_some(Dialog::ShowCrash { input, ask });
        };
        let done = match ask {
            CrashAsk::Crash { text } if !text.trim().is_empty() => self.ide.show_crash_text(text),
            CrashAsk::Crash { .. } => self.ide.show_crash(&path),
            CrashAsk::Program => self.ide.choose_crash_program(&path),
        };
        match done {
            Ok(()) => self.show_view(VIEW),
            Err(why) => self.notify(Notice::Warning(why)),
        }
        None
    }

    pub(super) fn crash_lab_view(&mut self, ui: &mut egui::Ui) {
        match self.crash_lab_contents(ui) {
            None => {}
            Some(Act::Choose) => self.choose_crash(),
            Some(Act::Program) => self.choose_crash_program(),
            Some(Act::Copy) => self.copy_crash(&ui.ctx().clone()),
            Some(Act::Cancel) => self.ide.cancel_crash(),
            Some(Act::Close) => self.ide.close_crash(),
            Some(Act::Toggle(line)) => {
                self.crash_lab.toggle(&line);
                ui.ctx().request_repaint();
            }
            Some(Act::Source(path, line)) => self.open_at(&path, Some(line as usize)),
        }
    }

    fn crash_lab_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let (ide, model) = (&self.ide, &mut self.crash_lab);
        let read = ide.crash();
        let binary = read.is_some_and(|r| r.path.is_some() && !r.crash.modules.is_empty());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open a Crash…").clicked() {
                act = Some(Act::Choose);
            }
            if binary && ui.button("Choose Program…").clicked() {
                act = Some(Act::Program);
            }
            if read.is_some() {
                if ui.button("Copy Report").clicked() {
                    act = Some(Act::Copy);
                }
                if ui.button("Close").clicked() {
                    act = Some(Act::Close);
                }
            }
        });
        if let Some(name) = ide.crash_reading() {
            ui.horizontal_wrapped(|ui| {
                status(ui, c.muted, &format!("Reading {name}…"));
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            });
        }
        if let Some(why) = ide.crash_failure() {
            status(ui, c.warning, why);
        }
        let Some(read) = read else {
            if ide.crash_reading().is_none() && ide.crash_failure().is_none() {
                status(
                    ui,
                    c.muted,
                    "See what a program was doing when it crashed: a core file of Linux, a \
                     minidump, or the text of a Rust panic. A crash file can hold passwords and \
                     other secrets from memory. Sorite reads it in place, and copies, stores and \
                     sends nothing of it.",
                );
            }
            return act;
        };
        let cause = ui
            .add(egui::Label::new(egui::RichText::new(model::cause(&read.crash)).strong()).wrap());
        if let Some(path) = &read.path {
            cause.on_hover_text(path.display().to_string());
        }
        status(ui, c.text, &model::summary(read));
        for text in model::notes(read) {
            status(ui, c.warning, &text);
        }
        if !read.sources.is_empty() {
            ui.checkbox(&mut model.only_here, "Only calls in the open folders");
        }
        model.view(read);
        rows(ui, model.lines()).or(act)
    }
}

fn rows(ui: &mut egui::Ui, all: &[Line]) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt("crash-lab-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, all.len(), |ui, range| {
            for i in range {
                let Some(l) = all.get(i) else {
                    continue;
                };
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("crash-line", &l.key)),
                    row_h,
                    &l.said(),
                    l.level,
                    l.expanded,
                    false,
                    i == 0,
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (l.level - 1) as f32;
                if let Some(expanded) = l.expanded {
                    let at = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                        egui::vec2(icon, icon),
                    );
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let ink = match l.what {
                    What::Frame if l.go.is_none() => c.muted,
                    What::Elsewhere => c.muted,
                    What::End if l.doubt => c.warning,
                    _ => c.text,
                };
                let more = format!("  {}", l.more);
                let more_ink = if l.doubt { c.warning } else { c.muted };
                line(ui, rect, &font, &[(&l.name, ink), (&more, more_ink)]);
                let response = r.response.on_hover_text(l.said());
                if l.what == What::Frame || l.what == What::Module {
                    components::context_menu(ui, &response, |ui| {
                        if ui.button("Copy Name").clicked() {
                            ui.ctx().copy_text(l.whole.clone());
                            ui.close();
                        }
                    });
                }
                let turn = matches!(
                    (r.key, l.expanded),
                    (Some(TreeKey::Left), Some(true)) | (Some(TreeKey::Right), Some(false))
                );
                if response.clicked() || r.key == Some(TreeKey::Enter) || turn {
                    act = match (&l.go, l.expanded) {
                        (Some((path, line)), _) => Some(Act::Source(path.clone(), *line)),
                        (None, Some(_)) => Some(Act::Toggle(l.clone())),
                        _ => act.take(),
                    };
                }
            }
        });
    act
}
