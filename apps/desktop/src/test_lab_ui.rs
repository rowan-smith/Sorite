//! The Test Lab window (P4E-014): draws `ide_workbench::model::test_lab`
//! over the results that the test explorer keeps. Tests run only when the
//! person asks, through the shared runner.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::test_explorer::{RepeatState, TestStatus};
use ide_core::test_lab::{INVESTIGATE, SHOW, VIEW};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::test_lab::{self as model, Detail, Key, Ran, TIMES, TestLabModel};

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

enum Act {
    /// With others, or alone.
    Repeat(bool),
    Stop,
    Open(std::path::PathBuf, u32),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_test_lab_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => self.show_view(VIEW),
            INVESTIGATE => {
                let at = match self.active() {
                    Some(doc) => self.ide.test_lab_at(doc),
                    None => Err("Open a file first".into()),
                };
                match at {
                    Ok(key) => self.investigate_test(key),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn investigate_test(&mut self, key: Key) {
        self.test_lab.show(key);
        self.show_view(VIEW);
    }

    /// Read the results when the window shows and they changed.
    pub(super) fn follow_test_lab(&mut self) {
        let shown = self.ide.test_lab_on() && self.shell_view_shown(VIEW);
        self.test_lab.follow(&self.ide, shown);
    }

    pub(super) fn test_lab_view(&mut self, ui: &mut egui::Ui) {
        let act = contents(ui, &self.ide, &mut self.test_lab);
        match act {
            None => {}
            Some(Act::Repeat(others)) => self.test_lab.repeat(&mut self.ide, others),
            Some(Act::Stop) => self.ide.stop_repeated_tests(),
            Some(Act::Open(path, line)) => self.open_at(&path, Some(line as usize)),
        }
    }
}

fn contents(ui: &mut egui::Ui, ide: &ide_core::Ide, m: &mut TestLabModel) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    if let Some(r) = ide.repeated_tests() {
        ui.horizontal_wrapped(|ui| {
            status(ui, c.muted, &r.text());
            if r.state == RepeatState::Running && ui.button("Stop").clicked() {
                act = Some(Act::Stop);
            }
        });
    }
    if let Some(why) = &m.error {
        status(ui, c.error, why);
    }
    let mut filter = m.filter.clone();
    let field = ui.add(
        egui::TextEdit::singleline(&mut filter)
            .hint_text("Filter tests")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter tests"));
    if filter != m.filter {
        m.filter = filter;
        m.stale();
        ui.ctx().request_repaint();
    }
    let room = ui.available_height();
    let lists = if m.detail().is_some() {
        room * 0.35 // not a size: a share
    } else {
        room
    };
    rows(ui, m, lists);
    if let Some(d) = m.detail().cloned() {
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("test-lab-detail")
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(a) = detail(ui, ide, m, &d) {
                    act = Some(a);
                }
            });
    }
    act
}

fn rows(ui: &mut egui::Ui, m: &mut TestLabModel, height: f32) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if m.rows().is_empty() {
        status(ui, c.muted, &model::nothing(m.tests, &m.filter));
        return;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = m.rows().iter().position(|r| m.is_chosen(r));
    let (mut click, mut key) = (None, None);
    egui::ScrollArea::vertical()
        .id_salt("test-lab-rows")
        .max_height(height)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, m.rows().len(), |ui, range| {
            for i in range {
                let row = &m.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("test-lab", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                if let Some(expanded) = row.expanded {
                    let at = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                        egui::vec2(icon, icon),
                    );
                    let sign = if expanded { Icon::Down } else { Icon::Chevron };
                    icons::paint(ui.painter(), at, sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let more = format!("  {}", row.more);
                line(ui, rect, &font, &[(&row.text, c.text), (&more, c.muted)]);
                let id = row.test.as_ref().map(|(_, id)| id.as_str());
                let response = r.response.on_hover_text(id.unwrap_or(&row.text));
                if response.clicked() {
                    click = Some(row.clone());
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    if let Some(row) = click {
        m.choose(&row);
        m.toggle(&row);
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => m.step(1),
            (TreeKey::Up, _) => m.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => m.toggle(&row),
            (TreeKey::Enter, _) => m.toggle(&row),
            (TreeKey::Left | TreeKey::Right, _) => {}
        }
        ui.ctx().request_repaint();
    }
}

fn detail(ui: &mut egui::Ui, ide: &ide_core::Ide, m: &mut TestLabModel, d: &Detail) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        ui.strong(&d.name);
        if let Some((path, at)) = &d.place
            && ui.button("Go to Test").clicked()
        {
            act = Some(Act::Open(path.clone(), *at));
        }
    });
    ui.add(egui::Label::new(egui::RichText::new(&d.id).color(c.muted)).wrap());
    for finding in &d.findings {
        status(ui, c.text, finding);
    }
    let busy = ide
        .repeated_tests()
        .is_some_and(|r| r.state == RepeatState::Running);
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("test-lab-times")
            .selected_text(format!("{} times", TIMES[m.times.min(TIMES.len() - 1)]))
            .show_ui(ui, |ui| {
                for (n, times) in TIMES.iter().enumerate() {
                    ui.selectable_value(&mut m.times, n, format!("{times} times"));
                }
            })
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "How often to run"));
        let mut run = |ui: &mut egui::Ui, text: &str, others: bool| {
            if ui.add_enabled(!busy, egui::Button::new(text)).clicked() {
                act = Some(Act::Repeat(others));
            }
        };
        run(ui, "Run Alone", false);
        if let Some((_, name)) = &d.company {
            run(ui, &format!("Run {name}"), true);
        }
    });
    chart(ui, &d.ran);
    if !d.cases.is_empty() {
        egui::CollapsingHeader::new(format!("Cases ({})", d.cases.len()))
            .id_salt("test-lab-cases")
            .default_open(true)
            .show(ui, |ui| {
                for (name, text) in &d.cases {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(name).monospace());
                        ui.weak(text);
                    });
                }
                if d.cases_cut {
                    ui.weak("There may be more cases. Only the first are kept.");
                }
            });
    }
    if !d.ran.is_empty() {
        egui::CollapsingHeader::new(format!("Results ({})", d.ran.len()))
            .id_salt("test-lab-results")
            .default_open(true)
            .show(ui, |ui| {
                for r in d.ran.iter().rev() {
                    result(ui, r);
                }
            });
    }
    act
}

fn mark(status: TestStatus, c: &style::Colors) -> (Icon, egui::Color32) {
    match status {
        TestStatus::Passed => (Icon::Check, c.success),
        TestStatus::Failed | TestStatus::Errored => (Icon::Close, c.error),
        TestStatus::Skipped | TestStatus::Unknown => (Icon::Minus, c.muted),
    }
}

fn result(ui: &mut egui::Ui, r: &Ran) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        let size = egui::vec2(t.sizes.icon, t.sizes.icon);
        let (at, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let (icon, colour) = mark(r.outcome, &c);
        icons::paint(ui.painter(), at, icon, colour);
        ui.label(&r.text);
    });
    if let Some(m) = &r.message {
        ui.indent("message", |ui| {
            let first = m.lines().next().unwrap_or_default();
            ui.add(egui::Label::new(egui::RichText::new(first).color(c.muted)).wrap())
                .on_hover_text(m);
        });
    }
    // Under the first result of other code, as the newest are on top.
    if r.other_code {
        ui.weak("The code changed here");
    }
}

/// How long each run took, oldest on the left, with a cross for each that
/// failed.
fn chart(ui: &mut egui::Ui, ran: &[Ran]) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let Some(top) = ran.iter().filter_map(|r| r.ms).max().filter(|ms| *ms > 0) else {
        return;
    };
    if ran.len() < 2 {
        return;
    }
    let last = (ran.len() - 1) as f32;
    let failing = |r: &Ran| matches!(r.outcome, TestStatus::Failed | TestStatus::Errored);
    let points: Vec<(f32, Option<f64>)> = (ran.iter().enumerate())
        .filter(|(_, r)| r.outcome == TestStatus::Passed)
        .filter_map(|(i, r)| Some((i as f32 / last, Some(r.ms? as f64))))
        .collect();
    let long = |ms: f64| {
        let took = std::time::Duration::from_secs_f64(ms / 1000.0);
        ide_workbench::model::tests_view::duration_text(took)
    };
    let crosses = match ran.iter().any(failing) {
        true => ". A cross is a failure",
        false => "",
    };
    let name = format!(
        "Time of the last {} results, from 0 to {}{crosses}",
        ran.len(),
        long(top as f64)
    );
    let r = components::timeline(ui, &name, &points, top as f64, long);
    for (i, _) in ran.iter().enumerate().filter(|(_, r)| failing(r)) {
        let ms = ran[i].ms.unwrap_or(0) as f32;
        let at = egui::pos2(
            r.rect.left() + i as f32 / last * r.rect.width(),
            r.rect.bottom() - ms / top as f32 * r.rect.height(),
        );
        let size = egui::Vec2::splat(t.sizes.icon);
        let rect = egui::Rect::from_center_size(at, size);
        icons::paint(ui.painter(), rect, Icon::Close, c.error);
    }
}
