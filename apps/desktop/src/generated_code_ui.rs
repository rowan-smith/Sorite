//! The Generated Code window and its commands (P4E-057): draws
//! `ide_workbench::model::generated_code`. Files are looked for when the
//! person opens the window or asks where a line went.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::documents::DocumentId;
use ide_core::generated_code::{EXPAND, File, MADE, ORIGIN, PREPROCESS, SHOW, VIEW};
use ide_core::tasks::TaskId;
use ide_workbench::model::generated_code::{self as model, GeneratedCodeModel, Row};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::shell::TabKey;

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::workflows::{Picked, Picker};
use crate::{icons, style};

/// How much of the window the details take.
const DETAILS: f32 = 0.4; // not a size: a share

enum Act {
    Look,
    Build(TaskId),
    Open(PathBuf),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// The active file, its path and the line of the caret, from 1.
    fn generated_place(&self) -> Option<(DocumentId, PathBuf, u32)> {
        let doc = self.active().and_then(|d| self.ide.document(d))?;
        let line = doc.text.char_to_line(doc.selection.head) as u32 + 1;
        (!doc.untitled).then(|| (doc.id, doc.path.clone(), line))
    }

    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_generated_code_command(&mut self, id: &str) -> bool {
        if id == SHOW {
            self.show_view(VIEW);
            self.look_for_generated();
            return true;
        }
        if ![EXPAND, PREPROCESS, ORIGIN, MADE].contains(&id) {
            return false;
        }
        let Some((doc, path, line)) = self.generated_place() else {
            self.notify(Notice::Info("Open a file first.".into()));
            return true;
        };
        let done = match id {
            EXPAND => self.ide.show_expansion(doc),
            PREPROCESS => self.ide.show_preprocessed(&path).map(|id| {
                // Asking again makes it again: show it anew.
                self.forget_artifact_page(id);
                self.shell.open(TabKey::Artifact(id));
            }),
            ORIGIN => (self.ide.generated_origin(doc, line))
                .map(|(path, line)| self.open_at(&path, Some(line as usize))),
            _ => {
                self.generated_code.ask = Some((path, line));
                match self.ide.generated_files() {
                    Some(_) => Ok(()),
                    None => self.ide.look_for_generated(),
                }
            }
        };
        if let Err(why) = done {
            self.notify(Notice::Info(why));
        }
        true
    }

    fn look_for_generated(&mut self) {
        if let Err(why) = self.ide.look_for_generated() {
            self.notify(Notice::Warning(why));
        }
    }

    /// Each frame: open what arrived, and answer where a line went when the
    /// files are known.
    pub(super) fn follow_generated_code(&mut self) {
        if !self.ide.generated_code_on() {
            if !self.generated_code.rows().is_empty() || self.generated_code.ask.is_some() {
                self.generated_code.clear();
            }
            return;
        }
        if let Some(id) = self.ide.take_opened_generated() {
            self.forget_artifact_page(id);
            self.shell.open(TabKey::Artifact(id));
        }
        if self.ide.looking_for_generated() || self.ide.generated_files().is_none() {
            return;
        }
        let Some((path, line)) = self.generated_code.ask.take() else {
            return;
        };
        let lines = self.ide.generated_from(&path, line);
        match lines.as_slice() {
            [] => self.notify(Notice::Info(
                "No generated file that was found records that it came from this line.".into(),
            )),
            [(file, line)] => self.open_at(file, Some(*line as usize)),
            _ => self.dialog = Some(Dialog::GeneratedLines(lines, Picker::default())),
        }
    }

    /// The generated lines that one line led to; `Some` to keep it open.
    pub(super) fn generated_lines_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        lines: Vec<(PathBuf, u32)>,
        mut picker: Picker,
    ) -> Option<Dialog> {
        let query = picker.query.to_lowercase();
        let named = |(path, line): &(PathBuf, u32)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{name}, line {line}")
        };
        let shown: Vec<(String, &(PathBuf, u32))> = (lines.iter())
            .map(|l| (named(l), l))
            .filter(|(name, _)| name.to_lowercase().contains(&query))
            .collect();
        let names: Vec<String> = shown.iter().map(|(name, _)| name.clone()).collect();
        let mut picked = Picked::Nothing;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.strong("Code Generated from This Line");
            picked = crate::workflows::picker(ui, &mut picker, "Filter", &names);
        });
        match picked {
            Picked::Chosen(i) => {
                let (path, line) = shown[i].1.clone();
                self.open_at(&path, Some(line as usize));
                None
            }
            Picked::Cancelled => None,
            Picked::Nothing => Some(Dialog::GeneratedLines(lines, picker)),
        }
    }

    pub(super) fn generated_code_view(&mut self, ui: &mut egui::Ui) {
        // Where the build folders are is known from the project files alone.
        if !self.ide.roots().is_empty()
            && let Err(err) = self.ide.request_projects()
        {
            log::debug!("project discovery deferred: {err}");
        }
        match self.generated_code_contents(ui) {
            None => {}
            Some(Act::Look) => self.look_for_generated(),
            Some(Act::Build(task)) => {
                if let Err(why) = self.ide.build_with_generated(&task) {
                    self.notify(Notice::Warning(why));
                }
            }
            Some(Act::Open(path)) => self.open_at(&path, None),
        }
    }

    fn generated_code_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let Self {
            ide,
            generated_code: model,
            ..
        } = self;
        let ide = &*ide;
        let mut act = None;
        let looking = ide.looking_for_generated();
        let building = ide.building_generated().is_some();
        let found = ide.generated_files();
        ui.horizontal_wrapped(|ui| {
            let label = if found.is_some() {
                "Look Again"
            } else {
                "Look for Files"
            };
            if ui.add_enabled(!looking, egui::Button::new(label)).clicked() {
                act = Some(Act::Look);
            }
            let about = "Builds everything again, and keeps what the source generators of .NET \
                         make in obj. They are not written down otherwise.";
            let builds = ide.builds_with_generated();
            let label = "Build and Keep .NET Sources";
            match builds.as_slice() {
                _ if building => {}
                [] => {}
                [(task, _)] => {
                    if ui.button(label).on_hover_text(about).clicked() {
                        act = Some(Act::Build(task.clone()));
                    }
                }
                several => {
                    let menu = ui.menu_button(label, |ui| {
                        for (task, label) in several {
                            if ui.button(label).clicked() {
                                act = Some(Act::Build(task.clone()));
                                ui.close();
                            }
                        }
                    });
                    menu.response.on_hover_text(about);
                }
            }
        });
        if building {
            status(ui, c.muted, "Building. Its output is in the Tasks window.");
        }
        if looking {
            status(ui, c.muted, "Looking in the build folders…");
        }
        let Some((found, times)) = found else {
            if !looking && !building {
                status(
                    ui,
                    c.muted,
                    "Lists the files that generators, build scripts and annotation processors \
                     wrote into the build folders. Nothing is run to find them.",
                );
            }
            return act;
        };
        status(ui, c.text, &model::summary(found));
        if found.files.is_empty() {
            model.view(found, times);
            return act;
        }
        let label = "Filter by generator, file or source";
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text(label)
                .desired_width(f32::INFINITY),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        model.view(found, times);
        let chosen = model.chosen_file().and_then(|i| found.files.get(i));
        if let Some(file) = chosen {
            let high = ui.available_height() * DETAILS;
            egui::Panel::bottom("generated-code-details")
                .resizable(false)
                .frame(egui::Frame::NONE)
                .exact_size(high)
                .show(ui, |ui| {
                    ui.add_space(style::spacing(ui.ctx()).s);
                    egui::ScrollArea::vertical()
                        .id_salt("generated-code-details-scroll")
                        .auto_shrink(false)
                        .show(ui, |ui| act = details(ui, file).or(act.take()));
                });
        }
        rows(ui, model, &found.files).or(act)
    }
}

/// What is known of the chosen file, and what it was made from.
fn details(ui: &mut egui::Ui, file: &File) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    for (name, value) in model::details(file, SystemTime::now()) {
        let text = format!("{name}: {value}");
        let late = matches!(file.state, ide_core::generated_code::State::OutOfDate(_));
        let ink = if name == "State" && late {
            c.warning
        } else {
            c.text
        };
        ui.add(egui::Label::new(egui::RichText::new(text).color(ink)).wrap());
    }
    if ui.button("Open Generated File").clicked() {
        act = Some(Act::Open(file.path.clone()));
    }
    if !file.inputs.is_empty() {
        ui.strong("Made From");
    }
    for (name, path) in &file.inputs {
        match path {
            Some(path) => {
                if ui.link(file.short(path)).clicked() {
                    act = Some(Act::Open(path.clone()));
                }
            }
            None => {
                let text = format!("{name} (not found in this folder)");
                ui.add(egui::Label::new(egui::RichText::new(text).color(c.muted)).wrap());
            }
        }
    }
    act
}

fn rows(ui: &mut egui::Ui, model: &mut GeneratedCodeModel, files: &[File]) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut click, mut key): (Option<Row>, _) = (None, None);
    let mut act = None;
    let path = |row: &Row| -> Option<&Path> { Some(&files.get(row.file?)?.path) };
    egui::ScrollArea::vertical()
        .id_salt("generated-code-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("generated-code", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (row.level - 1) as f32;
                let at = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                if let Some(expanded) = row.expanded {
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                } else if row.out_of_date {
                    icons::paint(ui.painter(), at, Icon::Alert, c.warning);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let more = format!("  {}", row.more);
                let ink = if row.out_of_date { c.warning } else { c.muted };
                line(ui, rect, &font, &[(&row.text, c.text), (&more, ink)]);
                let response = match path(row) {
                    Some(path) => (r.response.clone()).on_hover_text(format!(
                        "{}\n{}",
                        row.said(),
                        path.display()
                    )),
                    None => r.response.clone(),
                };
                if r.response.double_clicked()
                    && let Some(path) = path(row)
                {
                    act = Some(Act::Open(path.to_path_buf()));
                } else if response.clicked() {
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
            (TreeKey::Enter, _) => match path(&row) {
                Some(path) => act = Some(Act::Open(path.to_path_buf())),
                None => model.toggle(&row),
            },
        }
        ui.ctx().request_repaint();
    }
    act
}
