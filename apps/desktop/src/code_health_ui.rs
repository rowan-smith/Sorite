//! The Code Health window (P4E-004): draws
//! `ide_workbench::model::code_health`. Files are measured when the person
//! asks for it. Nothing of them is run.

use std::path::PathBuf;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::code_health::{CSV, MARKDOWN, SHOW, VIEW};
use ide_core::commands::ids;
use ide_workbench::model::code_health::{self as model, Figure, Go, Line, List};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    Measure,
    Cancel,
    Go(Go),
    Row(Pressed),
}

/// What a person did with a line of a list.
pub(super) enum Pressed {
    Toggle(Line),
    Open(PathBuf, u32),
    /// One that leads to no file and holds nothing.
    Other(Line),
}

pub(super) fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_code_health_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                self.show_view(VIEW);
                self.measure_code_health();
            }
            MARKDOWN | CSV => self.code_health_text(id == CSV),
            _ => return false,
        }
        true
    }

    fn measure_code_health(&mut self) {
        if let Err(why) = self.ide.measure_code_health() {
            self.notify(Notice::Warning(why));
        }
    }

    fn code_health_text(&mut self, csv: bool) {
        let Some(health) = self.ide.code_health().map(|(h, _)| h.clone()) else {
            self.notify(Notice::Info("Measure Code Health first.".into()));
            return;
        };
        self.code_health.view(&self.ide);
        let (text, ending) = if csv {
            (self.code_health.csv(&health), "csv")
        } else {
            let run = self.ide.code_health_coverage();
            (self.code_health.markdown(&health, run.as_ref()), "md")
        };
        let doc = self.ide.code_health_document(&text, ending);
        self.show_document(doc);
        let text = "Nothing is written until you save it.";
        self.notify(Notice::Info(text.into()));
    }

    /// Each frame: let go of everything when the extension is off.
    pub(super) fn follow_code_health(&mut self) {
        if self.ide.code_health().is_none() {
            self.code_health.view(&self.ide);
        }
    }

    pub(super) fn code_health_view(&mut self, ui: &mut egui::Ui) {
        match self.code_health_contents(ui) {
            None => {}
            Some(Act::Measure) => self.measure_code_health(),
            Some(Act::Cancel) => self.ide.cancel_code_health(),
            Some(Act::Go(Go::List(list))) => self.code_health.list = list,
            Some(Act::Go(Go::Coverage)) => self.show_view("tests"),
            Some(Act::Go(Go::Unused)) => self.show_view("problems"),
            Some(Act::Go(Go::LookForUnused)) => {
                let ctx = ui.ctx().clone();
                self.run_command(ids::FIND_UNUSED_DECLARATIONS, &ctx);
            }
            Some(Act::Row(Pressed::Toggle(line))) => self.code_health.toggle(&line),
            Some(Act::Row(Pressed::Open(path, line))) => {
                self.open_at(&path, Some(line as usize));
            }
            Some(Act::Row(Pressed::Other(_))) => {}
        }
    }

    fn code_health_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let (ide, model) = (&self.ide, &mut self.code_health);
        let health = ide.code_health().map(|(h, _)| h);
        ui.horizontal_wrapped(|ui| {
            let again = health.is_some();
            let text = if again { "Measure Again" } else { "Measure" };
            if ide.measuring_code_health() {
                status(ui, c.muted, "Measuring…");
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if ui.button(text).clicked() {
                act = Some(Act::Measure);
            }
        });
        if let Some(why) = ide.code_health_failure() {
            status(ui, c.warning, why);
        }
        let Some(health) = health else {
            status(
                ui,
                c.muted,
                "Finds the files that deserve attention, with the reasons: functions with many \
                 decisions, copied code, little coverage, and how often they change. The files \
                 are only read.",
            );
            return act;
        };
        model.view(ide);
        let figures = model.figures(ide, health);
        let list = Go::List(model.list);
        if let Some(n) = tiles(ui, &figures, |f| f.go == list) {
            act = Some(Act::Go(figures[n].go));
        }
        status(ui, c.muted, &model::summary(health));
        for note in model::notes(health) {
            status(ui, c.warning, &note);
        }
        components::hinted(ui, "Filter by path", &mut model.filter, "Filter by path");
        model.view(ide);
        if model.lines().is_empty() {
            let text = match (model.filter.trim().is_empty(), model.list) {
                (false, _) => "Nothing here has such a path.",
                (true, List::Files) => "No file has a reason to be looked at.",
                (true, List::Functions) => "No function takes that many decisions.",
                (true, List::Copies) => "No code is there twice.",
            };
            status(ui, c.muted, text);
            return act;
        }
        rows(ui, "code-health-rows", model.lines())
            .map(Act::Row)
            .or(act)
    }
}

/// The figures, two beside each other and equally high. Returns the one
/// that was pressed.
pub(super) fn tiles<G>(
    ui: &mut egui::Ui,
    all: &[Figure<G>],
    chosen: impl Fn(&Figure<G>) -> bool,
) -> Option<usize> {
    let c = style::colors(ui.ctx());
    let space = style::tokens(ui.ctx()).spacing.s;
    let wide = (ui.available_width() - space) / 2.0;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let strong = egui::TextStyle::Heading.resolve(ui.style());
    let pad = ui.spacing().button_padding;
    let mut act = None;
    for (row_of, pair) in all.chunks(2).enumerate() {
        let texts: Vec<_> = (pair.iter())
            .map(|f| {
                let mut text = egui::text::LayoutJob::default();
                let parts = [
                    (format!("{}\n", f.name), &body, c.muted),
                    (format!("{}\n", f.value), &strong, c.text),
                    (f.from.clone(), &body, c.muted),
                ];
                for (part, font, ink) in parts {
                    let format = egui::TextFormat::simple(font.clone(), ink);
                    text.append(&part, 0.0, format);
                }
                text.wrap.max_width = wide - 2.0 * pad.x;
                text.wrap.max_rows = 4;
                ui.painter().layout_job(text)
            })
            .collect();
        let high = texts.iter().map(|t| t.size().y).fold(0.0, f32::max) + 2.0 * pad.y;
        let size = egui::vec2(wide, high);
        let row = egui::vec2(ui.available_width(), high);
        let left = egui::Layout::left_to_right(egui::Align::Min);
        ui.allocate_ui_with_layout(row, left, |ui| {
            ui.spacing_mut().item_spacing.x = space;
            for (n, (f, text)) in pair.iter().zip(texts).enumerate() {
                let chosen = chosen(f);
                let button = egui::Button::selectable(chosen, text)
                    .frame_when_inactive(true)
                    .min_size(size);
                let said = format!("{}: {}, {}", f.name, f.value, f.from);
                let inner = egui::Layout::top_down_justified(egui::Align::Min);
                let r = ui.allocate_ui_with_layout(size, inner, |ui| ui.add(button));
                let r = r.inner;
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &said));
                if r.on_hover_text(&said).clicked() {
                    act = Some(row_of * 2 + n);
                }
            }
        });
    }
    ui.add_space(space);
    act
}

/// The lines of a list, of which `name` is the only one.
pub(super) fn rows(ui: &mut egui::Ui, name: &str, all: &[Line]) -> Option<Pressed> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt(name)
        .auto_shrink(false)
        .show_rows(ui, row_h, all.len(), |ui, range| {
            for i in range {
                let Some(l) = all.get(i) else {
                    continue;
                };
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with((name, &l.key)),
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
                let more = format!("  {}", l.more);
                line(ui, rect, &font, &[(&l.name, c.text), (&more, c.muted)]);
                let response = r.response.on_hover_text(l.said());
                let turn = matches!(
                    (r.key, l.expanded),
                    (Some(TreeKey::Left), Some(true)) | (Some(TreeKey::Right), Some(false))
                );
                if response.clicked() || r.key == Some(TreeKey::Enter) || turn {
                    act = match (&l.go, l.expanded) {
                        (Some((path, line)), _) => Some(Pressed::Open(path.clone(), *line)),
                        (None, Some(_)) => Some(Pressed::Toggle(l.clone())),
                        _ => Some(Pressed::Other(l.clone())),
                    };
                }
            }
        });
    act
}
