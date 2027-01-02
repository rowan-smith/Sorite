//! The Steps window (P4E-060): draws `ide_workbench::model::gherkin`. What
//! it shows is kept up to date while it is there, and a new step definition
//! is a change that the person reviews. No step runs.

use std::path::PathBuf;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::frameworks::Place;
use ide_core::gherkin::{SHOW, VIEW, WRITE};
use ide_workbench::model::gherkin::{self as model, Detail, LISTS, List, Sign, StepsModel, Write};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Read,
    Cancel,
    Go(Place),
    Write(PathBuf, u32, Option<PathBuf>),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the window. Returns whether `id` was one.
    pub(super) fn run_gherkin_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => self.show_view(VIEW),
            WRITE => {
                let doc = self.active().and_then(|d| self.ide.document(d));
                let feature = doc.filter(|d| d.language.as_str() == "gherkin");
                let asked = match feature.map(|d| d.path.clone()) {
                    Some(path) => self.ide.write_steps(&path, None, None),
                    None => Err("Open a feature file first.".into()),
                };
                if let Err(why) = asked {
                    self.notify(Notice::Info(why));
                }
            }
            _ => return false,
        }
        true
    }

    /// Say whether the window is there, and show the change that is ready
    /// to be reviewed.
    pub(super) fn follow_gherkin(&mut self) {
        let shown = self.ide.gherkin_on() && self.shell_view_shown(VIEW);
        self.ide.watch_gherkin(shown);
        if let Some(proposal) = self.ide.take_gherkin_proposal() {
            self.preview_refactoring(proposal);
        }
    }

    pub(super) fn gherkin_view(&mut self, ui: &mut egui::Ui) {
        if let Some(book) = self.ide.gherkin_book() {
            self.steps.view(book);
        }
        let mut act = None;
        if let Some(detail) = self.steps.detail() {
            // Beside the rows where there is room for both, else below them.
            let least = style::sizes(ui.ctx()).field;
            let frame = egui::Frame::NONE.inner_margin(style::margin_small(ui.ctx()));
            let id = egui::IdSalt::new("gherkin-detail");
            let wide = ui.available_width();
            let panel = if wide >= least * 2.0 {
                egui::Panel::right(id).exact_size((wide * 0.4).max(least))
            } else {
                egui::Panel::bottom(id)
            };
            let into = &mut self.steps.into;
            panel.resizable(false).frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("gherkin-detail")
                    .show(ui, |ui| detail_view(ui, &detail, into, &mut act));
            });
        }
        let other = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.gherkin_contents(ui))
            .inner;
        match act.or(other) {
            None => {}
            Some(Act::Read) => {
                if let Err(why) = self.ide.read_gherkin() {
                    self.notify(Notice::Info(why));
                }
            }
            Some(Act::Cancel) => self.ide.cancel_gherkin(),
            Some(Act::Go(place)) => {
                let events = self.ide.open_framework_place(&place);
                self.handle_ide_events(events);
            }
            Some(Act::Write(feature, line, into)) => {
                let asked = self.ide.write_steps(&feature, Some(vec![line]), into);
                if let Err(why) = asked {
                    self.notify(Notice::Info(why));
                }
            }
        }
    }

    fn gherkin_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide, steps: model, ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let mut act = None;
        if ide.roots().is_empty() {
            status(
                ui,
                c.muted,
                "Open a folder to see its feature files and step definitions.",
            );
            return None;
        }
        let reading = ide.reading_gherkin();
        if let Some(why) = ide.gherkin_failure() {
            status(ui, c.error, why);
        }
        let Some(book) = ide.gherkin_book() else {
            ui.horizontal_wrapped(|ui| {
                if reading {
                    status(
                        ui,
                        c.muted,
                        "Reading the feature files and step definitions…",
                    );
                    if ui.button("Cancel").clicked() {
                        act = Some(Act::Cancel);
                    }
                } else if ui.button("Read the Folder").clicked() {
                    act = Some(Act::Read);
                }
            });
            return act;
        };
        ui.horizontal_wrapped(|ui| {
            if icons::button(ui, Icon::Refresh, "Read the Folder Again").clicked() {
                act = Some(Act::Read);
            }
            status(ui, c.muted, &model::summary(book));
        });
        for gap in model::gaps(book) {
            status(ui, c.warning, &gap);
        }
        ui.horizontal_wrapped(|ui| {
            for (list, name) in LISTS {
                if ui.selectable_label(model.list == list, name).clicked() {
                    model.list = list;
                }
            }
        });
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter by words or file")
                .desired_width(f32::INFINITY),
        );
        let label = "Filter the steps";
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        model.view(book);
        rows(ui, model).or(act)
    }
}

/// What is chosen: what it means, where that is, and what can be done.
fn detail_view(
    ui: &mut egui::Ui,
    detail: &Detail,
    into: &mut Option<PathBuf>,
    act: &mut Option<Act>,
) {
    let c = style::colors(ui.ctx());
    ui.add(egui::Label::new(egui::RichText::new(&detail.title).strong()).wrap());
    for said in &detail.said {
        status(ui, c.muted, said);
    }
    for (words, place) in &detail.places {
        if ui.button(words).clicked() {
            *act = Some(Act::Go(place.clone()));
        }
    }
    let Some(Write {
        feature,
        line,
        files,
    }) = &detail.write
    else {
        return;
    };
    let chosen = (files.iter()).find(|(path, _)| Some(path) == into.as_ref());
    let chosen = chosen.or(files.first());
    ui.horizontal_wrapped(|ui| {
        if ui.button("Write Step Definition…").clicked() {
            let file = chosen.map(|(path, _)| path.clone());
            *act = Some(Act::Write(feature.clone(), *line, file));
        }
        if files.len() > 1
            && let Some((_, name)) = chosen
        {
            let combo = egui::ComboBox::from_id_salt("gherkin-into")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (path, name) in files {
                        let on = chosen.is_some_and(|(p, _)| p == path);
                        if ui.selectable_label(on, name).clicked() {
                            *into = Some(path.clone());
                        }
                    }
                });
            let label = format!("File for the step definition, {name}");
            combo
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &label));
        }
    });
}

fn rows(ui: &mut egui::Ui, model: &mut StepsModel) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        let text = match (model.filter.trim().is_empty(), model.list) {
            (true, List::ToDo) => "Every step that can be told has one definition.",
            (true, List::NotKnown) => "It can be told of every step.",
            (true, List::Unused) => "No step definition is known to be unused.",
            (true, _) => "There are none.",
            (false, _) => "Nothing fits.",
        };
        status(ui, c.muted, text);
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut act, mut click, mut key) = (None, None, None);
    egui::ScrollArea::vertical()
        .id_salt("gherkin-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("gherkin", &row.key)),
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
                let place = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                let sign = match (row.expanded, row.sign) {
                    (Some(true), _) => Some((Icon::Down, c.muted)),
                    (Some(false), _) => Some((Icon::Chevron, c.muted)),
                    (None, Sign::Wrong) => Some((Icon::Alert, c.warning)),
                    (None, Sign::Open) => Some((Icon::Info, c.muted)),
                    (None, Sign::None) => None,
                };
                if let Some((sign, colour)) = sign {
                    icons::paint(ui.painter(), place, sign, colour);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let more = format!("  {}", row.more);
                line(ui, rect, &font, &[(&row.text, c.text), (&more, c.muted)]);
                let response = r.response.clone().on_hover_text(row.said());
                if response.clicked() {
                    click = Some((row.clone(), response.double_clicked()));
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some((row, twice)) = click {
        model.choose(&row);
        if row.expanded.is_some() {
            model.toggle(&row);
        } else if twice {
            act = model.place().map(Act::Go);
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
            (TreeKey::Enter, Some(_)) => model.toggle(&row),
            (TreeKey::Enter, None) => {
                model.choose(&row);
                act = model.place().map(Act::Go);
            }
        }
        ui.ctx().request_repaint();
    }
    act
}
