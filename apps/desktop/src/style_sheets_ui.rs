//! The Style Sheets window (P4E-045): draws
//! `ide_workbench::model::style_sheets`. The files are read when the
//! person asks for it, and a rename is a change that they review.

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::frameworks::Place;
use ide_core::stylesheets::{SHOW, SHOW_THIS, VIEW};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::style_sheets::{self as model, LISTS, List, StylesModel};

use super::colour_ui::sample;
use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style, workflows};

enum Act {
    Read,
    Cancel,
    Go(Place),
    Rename(usize),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the window. Returns whether `id` was one.
    pub(super) fn run_style_sheets_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                self.style_sheets.show(None);
                if self.ide.style_sheets().is_none() && !self.ide.reading_style_sheets() {
                    self.read_style_sheets();
                }
                self.show_view(VIEW);
            }
            SHOW_THIS => {
                let asked = match self.active() {
                    Some(doc) => self.ide.ask_style_sheets(doc),
                    None => Err("Open a file first".into()),
                };
                match asked {
                    Ok(events) => self.handle_ide_events(events),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            _ => return false,
        }
        true
    }

    fn read_style_sheets(&mut self) {
        if let Err(why) = self.ide.read_style_sheets() {
            self.notify(Notice::Info(why));
        }
    }

    /// Show what a question in the editor found, and the changes of a
    /// rename.
    pub(super) fn follow_style_sheets(&mut self) {
        if let Some(wanted) = self.ide.take_wanted_style() {
            self.style_sheets.show(Some(wanted));
            self.show_view(VIEW);
        }
        if let Some(proposal) = self.ide.take_style_proposal() {
            self.preview_refactoring(proposal);
        }
    }

    pub(super) fn rename_style_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        name: String,
        mut input: String,
        mut problem: Option<String>,
        variable: usize,
    ) -> Option<Dialog> {
        let (mut submit, mut open) = (false, true);
        modal.show(ctx, |ui| {
            ui.heading(format!("Rename {name}"));
            let width = style::sizes(ui.ctx()).field;
            let field = egui::TextEdit::singleline(&mut input).desired_width(width);
            let field = workflows::named(ui.add(field), "New name");
            field.request_focus();
            let c = style::colors(ui.ctx());
            status(
                ui,
                c.muted,
                "You see every change before it is made. Names that are put together when a program runs are not found.",
            );
            if let Some(why) = &problem {
                status(ui, c.warning, why);
            }
            submit = ui.input(|i| i.key_pressed(Key::Enter));
            open = !ui.input(|i| i.key_pressed(Key::Escape));
            ui.horizontal(|ui| {
                submit |= ui.button("Show Changes").clicked();
                open &= !ui.button("Cancel").clicked();
            });
        });
        if submit {
            // What was read can be another since the dialog opened.
            let known = self.ide.style_sheets();
            let same = known.and_then(|k| k.all.variables.get(variable));
            let asked = match same.is_some_and(|v| v.name == name) {
                true => self.ide.rename_style_variable(variable, &input),
                false => Err("The style sheets were read again. Choose the variable again.".into()),
            };
            match asked {
                Ok(()) => return None,
                Err(why) => problem = Some(why),
            }
        }
        open.then_some(Dialog::RenameStyle {
            name,
            input,
            problem,
            variable,
        })
    }

    pub(super) fn style_sheets_view(&mut self, ui: &mut egui::Ui) {
        match self.style_sheets_contents(ui) {
            None => {}
            Some(Act::Read) => self.read_style_sheets(),
            Some(Act::Cancel) => self.ide.cancel_style_sheets(),
            Some(Act::Go(place)) => {
                let events = self.ide.open_framework_place(&place);
                self.handle_ide_events(events);
            }
            Some(Act::Rename(variable)) => {
                if let Some(known) = self.ide.style_sheets() {
                    let name = known.all.variables[variable].name.clone();
                    self.dialog = Some(Dialog::RenameStyle {
                        input: name.clone(),
                        name,
                        problem: None,
                        variable,
                    });
                }
            }
        }
    }

    fn style_sheets_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            style_sheets: model,
            ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let mut act = None;
        if ide.roots().is_empty() {
            status(ui, c.muted, "Open a folder to see its style sheets.");
            return None;
        }
        let reading = ide.reading_style_sheets();
        ui.horizontal_wrapped(|ui| {
            if reading {
                status(ui, c.muted, "Reading the style sheets…");
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if ide.style_sheets().is_none() {
                if ui.button("Read the Style Sheets").clicked() {
                    act = Some(Act::Read);
                }
            } else if icons::button(ui, Icon::Refresh, "Read the Style Sheets Again").clicked() {
                act = Some(Act::Read);
            }
        });
        if let Some(why) = ide.style_sheets_failure() {
            status(ui, c.error, why);
        }
        let Some(known) = ide.style_sheets() else {
            return act;
        };
        status(ui, c.muted, &model::summary(known));
        if ide.style_sheets_outdated() && !reading {
            status(
                ui,
                c.warning,
                "Open files changed since. Read the style sheets again to see what is different.",
            );
        }
        for gap in model::gaps(known) {
            status(ui, c.warning, &gap);
        }
        if let Some(name) = model.about().map(str::to_owned) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Only {name}"));
                if ui.button("Show All").clicked() {
                    model.show(None);
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (list, name) in LISTS {
                    if ui.selectable_label(model.list == list, name).clicked() {
                        model.list = list;
                    }
                }
            });
            let hint = match model.list {
                List::Variables => "Filter by name or value",
                _ => "Filter by name",
            };
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.filter)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            let label = "Filter the style sheets";
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
            ui.horizontal_wrapped(|ui| {
                if matches!(model.list, List::Variables | List::Classes) {
                    ui.checkbox(&mut model.unused, "Only What Nobody Was Found to Use");
                }
                if matches!(model.list, List::Variables | List::Sheets) {
                    ui.checkbox(&mut model.wrong, "Problems Only");
                }
            });
        }
        model.view(known);
        rows(ui, model).or(act)
    }
}

fn rows(ui: &mut egui::Ui, model: &mut StylesModel) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        status(ui, c.muted, "Nothing fits.");
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut act, mut click, mut key) = (None, None, None);
    egui::ScrollArea::vertical()
        .id_salt("style-sheets-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("style-sheets", &row.key)),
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
                let square = |rect: egui::Rect| {
                    egui::Rect::from_center_size(
                        egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                        egui::vec2(icon, icon),
                    )
                };
                if let Some(expanded) = row.expanded {
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), square(rect), sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                if let Some(colour) = row.colour {
                    sample(ui, square(rect).shrink(1.0), colour.bytes());
                    *rect.left_mut() += icon + t.spacing.s;
                }
                let more = match row.more.is_empty() {
                    true => String::new(),
                    false => format!("  {}", row.more),
                };
                let text = if row.wrong { c.warning } else { c.text };
                line(ui, rect, &font, &[(&row.text, text), (&more, c.muted)]);
                let response = r.response.clone().on_hover_text(row.said());
                components::context_menu(ui, &response, |ui| {
                    let mut entry = |ui: &mut egui::Ui, text: &str, to: Act| {
                        if ui.button(text).clicked() {
                            act = Some(to);
                            ui.close();
                        }
                    };
                    if let Some(place) = &row.go {
                        entry(ui, "Go There", Act::Go(place.clone()));
                    }
                    if let Some(n) = row.variable {
                        entry(ui, "Rename…", Act::Rename(n));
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
        match (row.expanded, row.go.clone()) {
            (Some(_), _) => model.toggle(&row),
            (None, Some(go)) => act = Some(Act::Go(go)),
            (None, None) => {}
        }
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => model.step(1),
            (TreeKey::Up, _) => model.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => model.toggle(&row),
            (TreeKey::Left, _) => model.up(),
            (TreeKey::Right, _) => model.step(1),
            (TreeKey::Enter, _) => match row.go.clone() {
                Some(go) => act = Some(Act::Go(go)),
                None => model.toggle(&row),
            },
        }
        ui.ctx().request_repaint();
    }
    act
}
