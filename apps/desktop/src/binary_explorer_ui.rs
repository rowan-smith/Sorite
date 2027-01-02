//! The Binary Explorer window (P4E-012): draws
//! `ide_workbench::model::binary_explorer`. A file is read when the person
//! asks for it, and nothing of it is run.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::binary_explorer::{AGAIN, SHOW, VIEW};
use ide_workbench::model::binary_explorer::{self as model, BinaryExplorerModel, Row};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::shell::TabKey;

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Choose,
    Compare,
    Again,
    Cancel,
    Forget,
    Close,
    Inspect,
    /// The disassembly of a function.
    Disassemble(usize),
    /// So many bytes from a place on, in the Hex Editor.
    Bytes(u64, u64),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_binary_explorer_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => self.choose_binary(false),
            AGAIN => {
                self.show_view(VIEW);
                self.read_binary_again();
            }
            _ => return false,
        }
        true
    }

    /// Ask for a file: one to show, or one to compare it with.
    fn choose_binary(&mut self, compare: bool) {
        let input = match compare {
            true => String::new(),
            false => (self.ide.binary())
                .map(|b| b.path.display().to_string())
                .unwrap_or_default(),
        };
        self.dialog = Some(Dialog::ExploreBinary { input, compare });
    }

    /// Read a file and show what makes it large.
    pub(super) fn explore_binary(&mut self, path: &std::path::Path) {
        match self.ide.explore_binary(path) {
            Ok(()) => self.show_view(VIEW),
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    fn read_binary_again(&mut self) {
        if let Err(why) = self.ide.explore_binary_again() {
            self.notify(Notice::Info(why));
        }
    }

    pub(super) fn explore_binary_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut input: String,
        compare: bool,
    ) -> Option<Dialog> {
        let (mut open, mut keep) = (None, true);
        let (title, ask, go) = match compare {
            true => (
                "Compare With Another Build",
                "The older program or library, in an open folder:",
                "Compare",
            ),
            false => (
                "Explore a Binary's Size",
                "A program or library in an open folder:",
                "Explore",
            ),
        };
        modal.show(ctx, |ui| {
            ui.heading(title);
            let label = ui.label(ask);
            let field = egui::TextEdit::singleline(&mut input);
            let response = ui
                .add(field.desired_width(style::sizes(ui.ctx()).field_wide))
                .labelled_by(label.id);
            response.request_focus();
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button(go).clicked() || enter {
                    open = Some(super::expand_home(input.trim()));
                }
                if ui.button("Browse…").clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    open = Some(file);
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        match open {
            Some(path) if compare => {
                if let Err(why) = self.ide.compare_binary(&path) {
                    self.notify(Notice::Warning(why));
                }
                None
            }
            Some(path) => {
                self.explore_binary(&path);
                None
            }
            None => keep.then_some(Dialog::ExploreBinary { input, compare }),
        }
    }

    pub(super) fn binary_explorer_view(&mut self, ui: &mut egui::Ui) {
        match self.binary_contents(ui) {
            None => {}
            Some(Act::Choose) => self.choose_binary(false),
            Some(Act::Compare) => self.choose_binary(true),
            Some(Act::Again) => self.read_binary_again(),
            Some(Act::Cancel) => self.ide.cancel_binary(),
            Some(Act::Forget) => self.ide.forget_binary_comparison(),
            Some(Act::Close) => {
                self.ide.close_binary();
                self.binary_explorer.clear();
            }
            Some(Act::Inspect) => {
                let path: Option<PathBuf> = self.ide.binary().map(|b| b.path.clone());
                if let Some(path) = path {
                    self.inspect_artifact_path(&path);
                }
            }
            Some(Act::Disassemble(item)) => self.disassemble_binary(item),
            Some(Act::Bytes(from, len)) => {
                let path: Option<PathBuf> = self.ide.binary().map(|b| b.path.clone());
                if let Some(path) = path {
                    self.open_bytes_at(&path, from, len);
                }
            }
        }
    }

    fn disassemble_binary(&mut self, item: usize) {
        let Some(read) = self.ide.binary() else {
            return;
        };
        let key = (read.sizes.items.get(item)).and_then(|i| read.sizes.disassembly(i));
        let (Some(key), path) = (key, read.path.clone()) else {
            return;
        };
        match ide_workbench::model::artifacts::inspect(&mut self.ide, &path) {
            Ok(id) => {
                let page = self.artifact_tabs.pages.page(id);
                (page.wanted, page.filter) = (Some(key), String::new());
                self.shell.open(TabKey::Artifact(id));
            }
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    fn binary_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let outdated = self.ide.binary_outdated(Instant::now());
        let Self {
            ide,
            binary_explorer: model,
            ..
        } = self;
        let ide = &*ide;
        let mut act = None;
        let reading = ide.binary_reading().is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose File…").clicked() {
                act = Some(Act::Choose);
            }
            if reading {
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if ide.binary().is_some() {
                if ui.button("Compare With…").clicked() {
                    act = Some(Act::Compare);
                }
                if ui.button("Inspect Artifact").clicked() {
                    act = Some(Act::Inspect);
                }
                if icons::button(ui, Icon::Close, "Close the File").clicked() {
                    act = Some(Act::Close);
                }
            }
        });
        if let Some(path) = ide.binary_reading() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            status(ui, c.muted, &format!("Reading {name}…"));
        }
        if let Some(why) = ide.binary_failure() {
            status(ui, c.error, why);
        }
        let Some(read) = ide.binary() else {
            if !reading {
                status(
                    ui,
                    c.muted,
                    "Choose a program or library to see what makes it large. It is read, and never run.",
                );
            }
            // Let go of what an earlier file left.
            if !model.rows().is_empty() {
                model.clear();
            }
            return act;
        };
        let name = read.path.file_name().unwrap_or_default().to_string_lossy();
        ui.strong(&*name)
            .on_hover_text(read.path.display().to_string());
        status(ui, c.text, &model::summary(read));
        status(ui, c.muted, &model::method(&read.sizes));
        if outdated && !reading {
            status(ui, c.warning, "The file was built again since.");
            if ui.button("Read Again and Compare").clicked() {
                act = Some(Act::Again);
            }
        }
        let compared = ide.binary_comparison();
        if let Some(compared) = compared {
            ui.horizontal_wrapped(|ui| {
                status(ui, c.text, &model::compared_text(compared));
                if ui.button("End Comparison").clicked() {
                    act = Some(Act::Forget);
                }
            });
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter by name")
                .desired_width(f32::INFINITY),
        );
        let label = "Filter by name";
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        model.view(read, compared);
        let code = |n: usize| {
            let item = read.sizes.items.get(n);
            item.is_some_and(|i| read.sizes.disassembly(i).is_some())
        };
        // The bytes are those of the file as it is now.
        let bytes = ide.hex_view_on() && !outdated;
        act = rows(ui, model, &code, bytes).or(act);
        // A new build is noticed while the window is shown.
        ui.ctx()
            .request_repaint_after(ide_core::binary_explorer::LOOK);
        act
    }
}

fn rows(
    ui: &mut egui::Ui,
    model: &mut BinaryExplorerModel,
    code: &dyn Fn(usize) -> bool,
    bytes: bool,
) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        status(ui, c.muted, "Nothing fits.");
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut click, mut key): (Option<Row>, _) = (None, None);
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt("binary-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("binary", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let colour = match row.grew {
                    Some(true) => c.warning,
                    Some(false) => c.success,
                    None => c.accent,
                };
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                // A bar under the words, so that it never hides one.
                if let Some(share) = row.share {
                    let high = t.shape.focus_ring;
                    let left = rect.left() + t.sizes.indent * row.level as f32;
                    let wide = (rect.right() - left).max(0.0) * share;
                    let at = egui::pos2(left, rect.bottom() - high);
                    let bar = egui::Rect::from_min_size(at, egui::vec2(wide, high));
                    ui.painter().rect_filled(bar, 0.0, colour);
                }
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (row.level - 1) as f32;
                if let Some(expanded) = row.expanded {
                    let at = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                        egui::vec2(icon, icon),
                    );
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let size = match row.size.is_empty() {
                    true => String::new(),
                    false => format!("{}  ", row.size),
                };
                let more = match row.more.is_empty() {
                    true => String::new(),
                    false => format!("  {}", row.more),
                };
                // The size first: a long name must not push it out.
                let ink = if row.grew.is_some() { c.text } else { c.muted };
                line(
                    ui,
                    rect,
                    &font,
                    &[(&size, ink), (&row.text, c.text), (&more, c.muted)],
                );
                let response = r.response.clone().on_hover_text(row.said());
                components::context_menu(ui, &response, |ui| {
                    if let Some(n) = row.item.filter(|n| code(*n))
                        && ui.button("Show Disassembly").clicked()
                    {
                        act = Some(Act::Disassemble(n));
                        ui.close();
                    }
                    if let Some((from, len)) = row.bytes.filter(|_| bytes)
                        && ui.button("Show Bytes").clicked()
                    {
                        act = Some(Act::Bytes(from, len));
                        ui.close();
                    }
                    if ui.button("Copy Name").clicked() {
                        ui.ctx().copy_text(row.text.clone());
                        ui.close();
                    }
                });
                if r.response.clicked() {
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
            (TreeKey::Enter, _) => match row.item.filter(|n| code(*n)) {
                Some(n) => act = Some(Act::Disassemble(n)),
                None => model.toggle(&row),
            },
        }
        ui.ctx().request_repaint();
    }
    act
}
