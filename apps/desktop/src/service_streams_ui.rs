//! The Services window's streams and measurements (DS-003): a log that
//! follows, pauses, searches and copies, and one small chart for each
//! metric. Only the lines in view are laid out.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::output::OutputLevel;
use ide_core::services::StreamState;
use ide_workbench::model::components::ViewState;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::service_log::{self, LogView};
use ide_workbench::model::services::RowKey;

use super::SoriteApp;
use super::services_ui::{said, table};
use crate::components;
use crate::labels::Labels;
use crate::style;

#[derive(Default)]
pub(crate) struct LogUi {
    pub(crate) view: LogView,
    /// The widest line seen, for the scroll bar.
    width: f32,
    /// Of which stream and run.
    of: Option<(u64, u64)>,
    offset: f32,
    height: f32,
    /// How high all lines were.
    whole: f32,
}

impl SoriteApp {
    pub(super) fn services_stream(&mut self, ui: &mut egui::Ui) {
        if let Some(why) = &self.services.view.stream_refused {
            components::state(
                ui,
                &ViewState::Error {
                    message: why.clone(),
                    action: None,
                },
            );
            return;
        }
        // The tab was chosen in this frame: it is opened in the next.
        let Some(stream) = self.services.view.stream(&self.ide).cloned() else {
            ui.ctx().request_repaint();
            return;
        };
        let log = &mut self.services.log;
        if log.of != Some((stream.id, stream.run)) {
            log.of = Some((stream.id, stream.run));
            log.width = 0.0;
        }
        log.view.pull(&self.ide, &stream);
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        ui.horizontal(|ui| {
            components::icon_toggle(
                ui,
                Icon::Arrow,
                "Follow the newest line",
                &mut log.view.follow,
            );
            components::icon_toggle(ui, Icon::Pause, "Pause", &mut log.view.paused);
            components::icon_toggle(ui, Icon::Clock, "Show times (UTC)", &mut log.view.times);
            let mut kept = stream.kept;
            if components::icon_toggle(
                ui,
                Icon::Pin,
                "Keep reading while this is not shown",
                &mut kept,
            )
            .clicked()
            {
                self.ide.service_keep_stream(stream.id, kept);
            }
            let some = !log.view.matches().is_empty();
            if ui
                .add_enabled(some, egui::Button::new("Copy All").small())
                .clicked()
            {
                ui.ctx().copy_text(log.view.text());
            }
            let over = matches!(stream.state, StreamState::Ended | StreamState::Failed(_));
            if over && ui.small_button("Read Again").clicked() {
                if let Err(err) = self.ide.service_restart_stream(stream.id) {
                    self.services.view.message = Some(err.to_string());
                }
                ui.ctx().request_repaint();
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut log.view.search)
                    .hint_text("Search")
                    .char_limit(ide_core::contracts::MAX_FILTER_TEXT)
                    .desired_width(ui.available_width().max(t.sizes.field_narrow)),
            );
            let name = format!("Search {}", stream.title);
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, &name));
        });
        match &stream.state {
            StreamState::Failed(why) => said(ui, why, c.error),
            StreamState::Ended => said(ui, "This is all there is.", c.muted),
            StreamState::Following if log.view.paused => {
                let more = log.view.waiting(&self.ide, &stream);
                said(ui, &format!("Paused. New lines: {more}."), c.muted);
            }
            StreamState::Following | StreamState::Left => {}
        }
        if log.view.left_out() {
            said(
                ui,
                "Only the newest lines are kept. Older ones were left out.",
                c.muted,
            );
        }
        if log.view.matches().is_empty() {
            let words = if log.view.is_empty() {
                "Nothing was written yet."
            } else {
                "No line holds this text."
            };
            said(ui, words, c.muted);
            return;
        }
        lines(ui, log, &mut self.labels, &stream.title);
    }

    pub(super) fn services_measured(&mut self, ui: &mut egui::Ui, key: &RowKey) {
        let Some(node) = key.node() else {
            return;
        };
        let c = style::colors(ui.ctx());
        let measured = self.ide.service_measured(key.connection, node);
        if let Some(why) = &measured.ended {
            said(ui, why, c.error);
        }
        if measured.series.is_empty() {
            if measured.ended.is_none() {
                said(ui, "Waiting for the first measurement.", c.muted);
            }
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(("services-measured", key))
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(below) = self.services.view.measured_below(&self.ide, key) {
                    table(
                        ui,
                        "Now",
                        &below.columns,
                        below.rows.len(),
                        // Not a section of the details.
                        self.services.cells.entry(usize::MAX).or_default(),
                        |r, column| below.rows[r].get(column).cloned().unwrap_or_default(),
                    );
                    ui.add_space(style::spacing(ui.ctx()).m);
                }
                for s in &measured.series {
                    let chart = service_log::chart(&s.title, s.unit, &s.samples);
                    components::chart(ui, &chart.text, &s.samples, chart.top, |v| {
                        service_log::amount(s.unit, v)
                    });
                    ui.add_space(style::spacing(ui.ctx()).m);
                }
            });
    }
}

/// The lines in view. Following holds the newest in sight until the
/// person scrolls away from it.
fn lines(ui: &mut egui::Ui, log: &mut LogUi, labels: &mut Labels, title: &str) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row = (ui.text_style_height(&egui::TextStyle::Body) + t.spacing.xs).round();
    let count = log.view.matches().len();
    let whole = row * count as f32;
    let area = ui.available_rect_before_wrap();
    let id = ui.make_persistent_id("service-log");
    let focus = ui.interact(area, id, egui::Sense::FOCUSABLE);
    let name = format!("{title}: {count} lines");
    focus.widget_info(|| WidgetInfo::labeled(Role::Log, true, &name));
    let mut to = None;
    if focus.has_focus() {
        components::keep_keys(ui, id, false);
        let page = (log.height - row).max(row);
        ui.input_mut(|i| {
            for (key, at) in [
                (egui::Key::ArrowUp, log.offset - row),
                (egui::Key::ArrowDown, log.offset + row),
                (egui::Key::PageUp, log.offset - page),
                (egui::Key::PageDown, log.offset + page),
                (egui::Key::Home, 0.0),
                (egui::Key::End, whole),
            ] {
                if i.consume_key(egui::Modifiers::NONE, key) {
                    to = Some(at.clamp(0.0, (whole - log.height).max(0.0)));
                }
            }
        });
    }
    let bottom = (whole - log.height).max(0.0);
    // The scroll area springs back from what is beyond the end it knows:
    // new lines are reached in the frame after they came.
    let known = (log.whole.min(whole) - log.height).max(0.0);
    log.whole = whole;
    let mut scroll = egui::ScrollArea::both()
        .id_salt("service-log-lines")
        .auto_shrink(false);
    // Where it stands unless the person scrolls in this frame.
    let stands = if let Some(at) = to {
        log.view.follow = at >= bottom;
        at.min(known)
    } else if log.view.follow {
        known
    } else {
        log.offset.min(known)
    };
    if to.is_some() || log.view.follow {
        scroll = scroll.vertical_scroll_offset(stands);
    }
    // The widest digits, so the lines start in one column.
    let times = labels.lay(ui.ctx(), "00:00:00", c.muted, t.sizes.list_max);
    let times = Labels::size(ui.ctx(), &times).x;
    let shown = scroll.show_viewport(ui, |ui, viewport| {
        ui.set_min_size(egui::vec2(log.width, whole));
        let origin = ui.min_rect().min;
        let first = (viewport.min.y / row).max(0.0) as usize;
        let last = ((viewport.max.y / row).ceil().max(0.0) as usize).min(count);
        let visible = log
            .view
            .matches()
            .get(first..last)
            .unwrap_or_default()
            .to_vec();
        for (n, at) in visible.into_iter().enumerate() {
            let Some(line) = log.view.line(at) else {
                continue;
            };
            let y = origin.y + (first + n) as f32 * row;
            let mut x = origin.x + t.spacing.s;
            let time = service_log::time(line);
            if log.view.times {
                let l = labels.lay(ui.ctx(), &time, c.muted, t.sizes.list_max);
                labels.paint(ui.painter(), egui::pos2(x, y), &l);
                x += times + t.spacing.m;
            }
            let color = match line.level {
                OutputLevel::Error | OutputLevel::Stderr => c.error,
                OutputLevel::Warning => c.warning,
                OutputLevel::Info | OutputLevel::Log => c.text,
            };
            let l = labels.lay(ui.ctx(), &line.text, color, f32::MAX);
            labels.paint(ui.painter(), egui::pos2(x, y), &l);
            let end = x + Labels::size(ui.ctx(), &l).x + t.spacing.m;
            log.width = log.width.max(end - origin.x);
            let rect = egui::Rect::from_min_max(
                egui::pos2(origin.x + viewport.min.x, y),
                egui::pos2(origin.x + viewport.max.x, y + row),
            );
            let r = ui.interact(rect, id.with(line.seq), egui::Sense::click());
            let bad = line.level == OutputLevel::Stderr;
            let said = match (log.view.times, bad) {
                (true, true) => format!("{time}, error output: {}", line.text),
                (true, false) => format!("{time}: {}", line.text),
                (false, true) => format!("error output: {}", line.text),
                (false, false) => line.text.clone(),
            };
            r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
            if r.clicked() {
                ui.memory_mut(|m| m.request_focus(id));
            }
            r.context_menu(|ui| {
                if ui.button("Copy Line").clicked() {
                    ui.ctx().copy_text(line.text.clone());
                    ui.close();
                }
            });
        }
    });
    let before = std::mem::replace(&mut log.height, shown.inner_rect.height());
    log.offset = shown.state.clamped_offset().y;
    let end = (whole - log.height).max(0.0);
    if (before - log.height).abs() > 1.0 {
        // Another size: the next frame knows where the end is.
        ui.ctx().request_repaint();
    } else if known < bottom && log.view.follow {
        ui.ctx().request_repaint();
    } else if (log.offset - stands).abs() > 1.0 {
        log.view.follow = log.offset >= end - 1.0;
    }
    components::focus_ring(ui, area, &focus);
}
