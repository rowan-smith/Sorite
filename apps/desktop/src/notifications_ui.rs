//! The notification centre (unified UI U13, UI-006): the Notifications
//! tool window on the right bar, its unread badge, transient
//! notifications over the editor's corner and the status bar's progress.
//! State lives in `ide_workbench::model::notifications`; this file draws
//! it and forwards input.

use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Key as EKey, Role, Sense, WidgetInfo};
use ide_core::Notice;
use ide_core::notifications::{NotificationLevel, NotificationSource, NotificationSpec, StepState};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::notifications::{self as model, Entry, Level, Source, Target};

use super::SoriteApp;
use crate::labels::Labels;
use crate::{components, icons, style};

/// How long a transient notification other than an error stays.
pub(crate) const TRANSIENT_TTL: Duration = Duration::from_secs(8);

/// What a row asks for.
enum RowAction {
    Activate(u64),
    Dismiss(u64),
    Action(u64, usize),
    Cancel(u64),
}

impl SoriteApp {
    /// Report a message of this window through the core's notification
    /// service (source `workbench`). `awaited`: the outcome of something
    /// the person did here (a transient candidate). Repeats of the same
    /// text are one entry with a count.
    pub(crate) fn post_notice(&mut self, notice: &Notice, awaited: bool) {
        let level = match notice {
            Notice::Error(_) => NotificationLevel::Error,
            Notice::Warning(_) => NotificationLevel::Warning,
            Notice::Info(_) => NotificationLevel::Info,
        };
        let mut spec = NotificationSpec::new(
            level,
            NotificationSource::Frontend("workbench".into()),
            notice.text(),
            "",
        );
        spec.key = Some(notice.text().chars().take(200).collect());
        spec.awaited = awaited;
        self.ide.notify(spec);
        self.pull_notifications();
    }

    /// Read the core's notifications (after `Invalidation::Notifications`).
    pub(crate) fn pull_notifications(&mut self) {
        // The person's choice of transient levels (a settings change is
        // seen at the next change of notifications).
        self.notifications.levels = model::TransientLevels::from_keys(
            self.ide
                .settings()
                .native
                .transient_notifications
                .iter()
                .map(String::as_str),
        );
        let visible = self.notifications_visible();
        self.notifications.pull(&self.ide, visible);
    }

    fn notifications_visible(&self) -> bool {
        self.shell_view_shown("notifications")
    }

    /// Dismiss notification `id` everywhere.
    pub(crate) fn dismiss_notification(&mut self, id: u64) {
        self.ide.dismiss_notification(id);
        self.toasts.retain(|(t, _)| *t != id);
        self.pull_notifications();
    }

    /// Dismiss every finished notification; running operations stay.
    pub(crate) fn dismiss_all_notifications(&mut self) {
        self.ide.dismiss_all_notifications();
        self.pull_notifications();
    }

    /// Go where notification `id` points: its file and line, or its tool
    /// window.
    fn activate_notification(&mut self, id: u64) {
        let Some(target) = self
            .notifications
            .get(id)
            .and_then(|e| e.item.target.clone())
        else {
            return;
        };
        match target {
            Target::File { path, line, column } => match self.ide.open_file(&path) {
                Ok(doc) => {
                    self.show_document(doc);
                    if let Some(line) = line {
                        self.ide
                            .go_to_line(doc, line as usize, column.map(|c| c as usize));
                    }
                }
                Err(err) => self.notify(Notice::Error(err.to_string())),
            },
            Target::View(view) if view == "changerequests" => {
                // A section of the version control tool window.
                self.show_view("vcs");
                self.change_requests.open = true;
            }
            Target::View(view) => {
                if let Some(v) = ide_workbench::model::views::view_def(&view) {
                    self.show_view(v.id);
                }
            }
        }
    }

    fn run_row_action(&mut self, action: RowAction, ctx: &egui::Context) {
        match action {
            RowAction::Activate(id) => self.activate_notification(id),
            RowAction::Dismiss(id) => self.dismiss_notification(id),
            // The core runs the command as the notification's source
            // (an extension's with that extension's grants only).
            RowAction::Action(id, index) => {
                let active = self.active();
                let command = self
                    .ide
                    .notification(id)
                    .and_then(|n| n.actions.get(index))
                    .map(|a| a.command.clone());
                match self.ide.run_notification_action(id, index, active) {
                    Ok(ide_core::CommandOutcome::Done) => {}
                    // A command of this window: the core checked it may
                    // run; the window carries it out.
                    Ok(ide_core::CommandOutcome::NotHandledByCore) => {
                        if let Some(command) = command {
                            self.run_command(&command, ctx);
                        }
                    }
                    Err(err) => self.notify(Notice::Warning(err)),
                }
            }
            // Through the operation's own cancellation; the notification
            // finishes when the operation reports it.
            RowAction::Cancel(id) => {
                if let Err(err) = self.ide.cancel_notification(id) {
                    self.notify(Notice::Warning(err));
                }
            }
        }
    }

    /// Per frame: read the centre while it is shown, and queue transient
    /// notifications.
    pub(crate) fn follow_notifications(&mut self, ctx: &egui::Context) {
        if self.notifications.unread() > 0 && self.notifications_visible() {
            self.notifications.mark_all_read();
        }
        while let Some(entry) = self.notifications.take_transient() {
            let id = entry.item.id;
            self.toasts.retain(|(t, _)| *t != id);
            self.toasts.push((id, Instant::now()));
        }
        let entries = &self.notifications;
        self.toasts.retain(|(id, at)| {
            entries
                .get(*id)
                .is_some_and(|e| e.item.level == Level::Error || at.elapsed() < TRANSIENT_TTL)
        });
        while self.toasts.len() > model::MAX_TRANSIENT {
            self.toasts.remove(0);
        }
        if self.toasts.iter().any(|(id, _)| {
            entries
                .get(*id)
                .is_some_and(|e| e.item.level != Level::Error)
        }) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Transient notifications above the status bar's right end.
    pub(crate) fn transient_notifications(&mut self, ctx: &egui::Context) {
        self.previews.toasts = None;
        if self.toasts.is_empty() {
            return;
        }
        let mut chosen = None;
        let shown = egui::Area::new(egui::Id::unique("sorite-transient-notifications"))
            .anchor(egui::Align2::RIGHT_BOTTOM, {
                let t = style::tokens(ctx);
                -egui::vec2(t.spacing.l, t.sizes.status_bar + t.spacing.l)
            })
            .show(ctx, |ui| {
                for (id, _) in &self.toasts {
                    let Some(e) = self.notifications.get(*id) else {
                        continue;
                    };
                    let source = match &e.item.source {
                        Source::Window => None,
                        s => Some(s.label()),
                    };
                    let actions: Vec<&str> = e.item.actions.iter().map(String::as_str).collect();
                    ui.push_id(id, |ui| {
                        if let Some(choice) = components::notification(
                            ui,
                            e.item.level,
                            &e.title,
                            &e.text,
                            source.as_deref(),
                            &actions,
                        ) {
                            chosen = Some((*id, choice));
                        }
                    });
                }
            });
        // A preview's window would cover them: previews keep clear.
        self.previews.toasts = Some(shown.response.rect);
        match chosen {
            // Dismissing a transient notification hides it; it stays in
            // the centre.
            Some((id, None)) => self.toasts.retain(|(t, _)| *t != id),
            Some((id, Some(i))) => {
                self.toasts.retain(|(t, _)| *t != id);
                self.run_row_action(RowAction::Action(id, i), ctx);
            }
            None => {}
        }
    }

    /// The Notifications tool window: newest first, virtualised.
    pub(crate) fn notifications_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let mut actions = Vec::new();
        let mut dismiss_all = false;
        ui.horizontal(|ui| {
            ui.weak("Workspace activity");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let finished = self.notifications.rows().any(|e| !e.item.running());
                if icons::button_enabled(ui, Icon::Check, "Dismiss All Notifications", finished)
                    .clicked()
                {
                    dismiss_all = true;
                }
            });
        });
        if self.notifications.is_empty() {
            ui.weak("You’re all caught up.");
        } else {
            let line = t
                .sizes
                .row
                .max(ui.text_style_height(&egui::TextStyle::Body));
            let button = ui.spacing().interact_size.y + t.spacing.s;
            let height = |e: &Entry| {
                let lines = 2 + e.text.lines().count() + step_lines(e);
                let extra = if e.item.running() || !e.item.actions.is_empty() {
                    button + t.spacing.s
                } else {
                    0.0
                };
                2.0 * t.spacing.s + lines as f32 * line + extra
            };
            // Row tops, for the virtualised list.
            let mut tops = Vec::with_capacity(self.notifications.len() + 1);
            let mut y = 0.0;
            for e in self.notifications.rows() {
                tops.push(y);
                y += height(e) + t.spacing.s;
            }
            tops.push(y);
            let now = SystemTime::now();
            let focus_selected = std::mem::take(&mut self.notifications_focus);
            let selected = self.notifications.selected;
            let mut select = None;
            let mut moved = 0isize;
            let scroll = egui::ScrollArea::vertical()
                .id_salt("notifications")
                .auto_shrink(false);
            scroll.show_viewport(ui, |ui, viewport| {
                ui.set_height(y);
                let first = tops
                    .partition_point(|top| *top + 1.0 < viewport.min.y)
                    .saturating_sub(1);
                let origin = ui.min_rect().min;
                for i in first..self.notifications.len() {
                    if tops[i] > viewport.max.y {
                        break;
                    }
                    let Some(e) = self.notifications.row(i) else {
                        break;
                    };
                    let rect = egui::Rect::from_min_size(
                        origin + egui::vec2(0.0, tops[i]),
                        egui::vec2(
                            ui.available_width().max(1.0),
                            tops[i + 1] - tops[i] - t.spacing.s,
                        ),
                    );
                    // One row is a tab stop: the selected one, else the first.
                    let tab_stop = selected.map_or(i == 0, |s| s == i);
                    let sense = if tab_stop {
                        Sense::click()
                    } else {
                        Sense::CLICK
                    };
                    let response = ui.interact(rect, ui.scope_id().with(("row", e.item.id)), sense);
                    if focus_selected && selected == Some(i) {
                        response.request_focus();
                        ui.scroll_to_rect(rect, None);
                    }
                    row(
                        ui,
                        &mut self.labels,
                        e,
                        rect,
                        &response,
                        line,
                        now,
                        &mut actions,
                    );
                    if response.clicked() {
                        response.request_focus();
                        select = Some(i);
                        actions.push(RowAction::Activate(e.item.id));
                    }
                    if response.has_focus() {
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                response.id,
                                egui::EventFilter {
                                    vertical_arrows: true,
                                    ..Default::default()
                                },
                            )
                        });
                        let id = e.item.id;
                        ui.input_mut(|input| {
                            if input.consume_key(egui::Modifiers::NONE, EKey::ArrowDown) {
                                moved = 1;
                            } else if input.consume_key(egui::Modifiers::NONE, EKey::ArrowUp) {
                                moved = -1;
                            } else if input.consume_key(egui::Modifiers::NONE, EKey::Enter) {
                                actions.push(RowAction::Activate(id));
                            } else if input.consume_key(egui::Modifiers::NONE, EKey::Delete) {
                                actions.push(RowAction::Dismiss(id));
                            }
                        });
                        if selected != Some(i) {
                            select = Some(i);
                        }
                    }
                }
            });
            let _ = c;
            if let Some(i) = select {
                self.notifications.selected = Some(i);
            }
            if moved != 0 {
                self.notifications.move_selection(moved);
                self.notifications_focus = true;
            }
        }
        if dismiss_all {
            self.dismiss_all_notifications();
        }
        for action in actions {
            if let RowAction::Dismiss(_) = action {
                // Keep the keyboard in the list after a dismiss.
                self.notifications_focus = true;
            }
            self.run_row_action(action, &ctx);
        }
    }
}

/// Lines a card gives its plan's steps.
fn step_lines(e: &Entry) -> usize {
    e.item.progress.as_ref().map_or(0, |p| p.steps.len())
}

/// A step's icon and colour by its state.
fn step_look(c: &style::Colors, state: StepState) -> (Icon, egui::Color32) {
    match state {
        StepState::Pending => (Icon::Box, c.muted),
        StepState::Running => (Icon::Clock, c.accent),
        StepState::Done => (Icon::Check, c.success),
        StepState::Failed => (Icon::Close, c.error),
        StepState::Skipped => (Icon::Minus, c.muted),
    }
}

/// One notification card: level icon, title, dismiss; source and age;
/// text; plan steps; progress or actions.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    e: &Entry,
    rect: egui::Rect,
    response: &egui::Response,
    line: f32,
    now: SystemTime,
    actions: &mut Vec<RowAction>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let fill = if response.hovered() { c.hover } else { c.input };
    ui.painter()
        .rect_filled(rect, style::radius(t.shape.radius), fill);
    if e.unread {
        // The unread mark on the card's leading edge.
        let mark =
            egui::Rect::from_min_size(rect.min, egui::vec2(t.shape.indicator, rect.height()));
        ui.painter().rect_filled(mark, 0.0, c.accent);
    }
    components::focus_ring(ui, rect, response);
    let (icon, color) = components::level_look(ui.ctx(), e.item.level);
    let inner = rect.shrink(t.spacing.s);
    let icon_side = t.sizes.icon;
    let close_side = icons::button_side(ui);
    let mut y = inner.top();
    icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(
            egui::pos2(inner.left(), y + (line - icon_side) / 2.0),
            egui::vec2(icon_side, icon_side),
        ),
        icon,
        color,
    );
    let x = inner.left() + icon_side + t.spacing.s;
    let room = (inner.right() - x - close_side - t.spacing.s).max(1.0);
    let title = if e.item.count > 1 {
        format!("{} ({}×)", e.title, e.item.count)
    } else {
        e.title.clone()
    };
    let text_line = |labels: &mut Labels, text: &str, color: egui::Color32, y: f32| {
        let l = labels.lay(ui.ctx(), text, color, room);
        let s = Labels::size(ui.ctx(), &l);
        labels.paint(ui.painter(), egui::pos2(x, y + (line - s.y) / 2.0), &l);
    };
    text_line(labels, &title, c.strong, y);
    y += line;
    let meta = format!("{} · {}", e.item.source.label(), model::age(e.item.at, now));
    text_line(labels, &meta, c.muted, y);
    y += line;
    for l in e.text.lines() {
        text_line(labels, l, c.text, y);
        y += line;
    }
    // The plan's steps, one a line (ADR 0080 decision 6).
    let steps = e
        .item
        .progress
        .as_ref()
        .map(|p| p.steps.as_slice())
        .unwrap_or_default();
    for step in steps {
        let (glyph, tint) = step_look(&c, step.state);
        icons::paint(
            ui.painter(),
            egui::Rect::from_min_size(
                egui::pos2(x, y + (line - icon_side) / 2.0),
                egui::vec2(icon_side, icon_side),
            ),
            glyph,
            tint,
        );
        let l = labels.lay(
            ui.ctx(),
            &step.title,
            if step.state == StepState::Pending {
                c.muted
            } else {
                c.text
            },
            (room - icon_side - t.spacing.xs).max(1.0),
        );
        let s = Labels::size(ui.ctx(), &l);
        labels.paint(
            ui.painter(),
            egui::pos2(x + icon_side + t.spacing.xs, y + (line - s.y) / 2.0),
            &l,
        );
        y += line;
    }
    // A screen reader reads the whole card from the row.
    let mut name = format!("{}: {title}", e.item.level.name());
    if !e.text.is_empty() {
        name.push_str(&format!(". {}", e.text.replace('\n', " ")));
    }
    for (i, step) in steps.iter().enumerate() {
        name.push_str(&format!(
            ". Step {} of {}, {}: {}",
            i + 1,
            steps.len(),
            step.state.label(),
            step.title
        ));
    }
    name.push_str(&format!(". {meta}"));
    if e.unread {
        name.push_str(". Unread");
    }
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &name));
    // The dismiss button, top right.
    let close = egui::Rect::from_min_size(
        egui::pos2(inner.right() - close_side, inner.top()),
        egui::vec2(close_side, close_side),
    );
    let id = e.item.id;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(close)
            .id_salt(("close", id)),
    );
    if !e.item.running() && icons::button(&mut child, Icon::Close, "Dismiss notification").clicked()
    {
        actions.push(RowAction::Dismiss(id));
    }
    // Progress or actions, last.
    if e.item.running() || !e.item.actions.is_empty() {
        let area = egui::Rect::from_min_max(
            egui::pos2(x, y + t.spacing.s),
            egui::pos2(inner.right(), inner.bottom()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .id_salt(("controls", id))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if let Some(p) = &e.item.progress {
            let progress = ide_workbench::model::components::Progress {
                title: e.title.clone(),
                fraction: p.fraction,
                cancel: p
                    .cancellable
                    .then(|| ide_workbench::model::components::Action {
                        label: "Cancel".into(),
                        command: "notification.cancel".into(),
                    }),
            };
            if components::progress(&mut child, &progress).is_some() {
                actions.push(RowAction::Cancel(id));
            }
        } else {
            for (i, a) in e.item.actions.iter().enumerate() {
                if child
                    .button(model::plain_line(a, model::MAX_TITLE))
                    .clicked()
                {
                    actions.push(RowAction::Action(id, i));
                }
            }
        }
    }
}
