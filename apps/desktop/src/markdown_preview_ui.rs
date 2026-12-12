//! The Markdown preview tab (NF-021): a native frame around a page shown
//! by an isolated preview host.
//!
//! The model (`ide_workbench::model::markdown_preview`) decides what to
//! send and what the host's messages mean; [`PreviewHost`] runs the
//! process. This view draws the frame (title, Reload, status, the
//! unavailable and failed states), places the host's window over the
//! frame's body, hides it while the tab is not shown or a dialog or popup
//! is open, and hands the keyboard over in both directions.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use ide_core::documents::DocumentId;
use ide_core::text::Selection;
use ide_preview_channel::ToHost;
use ide_workbench::model::markdown_preview::{self as model, Action, Preview, Stage};
use ide_workbench::model::shell::TabKey;

use super::{AxiomApp, Notice};
use crate::labels::Labels;
use crate::preview_host::{HIDDEN_END, HostEvent, HostTiming, PreviewHost, host_program};

/// Wait after the last edit before sending a new page (the WebView
/// preview's refresh pause).
const REFRESH: Duration = Duration::from_millis(150);

/// One preview tab.
pub(crate) struct Tab {
    pub(crate) model: Preview,
    pub(crate) host: Option<PreviewHost>,
    /// Where the host's window was last put: parent, then physical rect.
    placed: Option<(Option<u64>, [i32; 4])>,
    /// Whether the host's window is shown.
    shown: bool,
    /// Drawn this frame (a tab not drawn is hidden at the frame's end).
    drawn: bool,
    /// When the document's revision last changed, for the refresh pause.
    changed: Option<(u64, Instant)>,
}

impl Tab {
    fn new() -> Self {
        Self {
            model: Preview::new(),
            host: None,
            placed: None,
            shown: false,
            drawn: false,
            changed: None,
        }
    }

    fn end(&mut self) {
        if let Some(host) = self.host.take() {
            host.end();
        }
        self.placed = None;
        self.shown = false;
    }
}

/// Every preview of the window, and what they share.
#[derive(Default)]
pub(crate) struct Previews {
    pub(crate) tabs: HashMap<DocumentId, Tab>,
    supervisor: ide_process::Supervisor,
    /// The host program and its arguments (tests use a fake host).
    pub(crate) program: Option<(PathBuf, Vec<String>)>,
    /// The workbench's X11 window, when it has one: previews are placed
    /// inside it. `None` means a window of their own (Wayland, Windows,
    /// macOS until embedding is verified there, and tests).
    pub(crate) parent: Option<u64>,
    /// Hosts started, for tests and the measurement.
    pub(crate) started: u64,
    /// Where transient notifications were drawn last frame: an embedded
    /// preview's window would cover them, so it stops above them.
    pub(crate) toasts: Option<egui::Rect>,
    pub(crate) timing: HostTiming,
}

impl Drop for Previews {
    fn drop(&mut self) {
        for tab in self.tabs.values_mut() {
            tab.end();
        }
    }
}

/// The X11 window id of the workbench window, if it is one.
#[cfg(target_os = "linux")]
pub(crate) fn x11_window(frame: &eframe::Frame) -> Option<u64> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window),
        RawWindowHandle::Xcb(h) => Some(u64::from(h.window.get())),
        _ => None,
    }
}

/// Native Windows and macOS previews do not use X11 embedding.
#[cfg(not(target_os = "linux"))]
pub(crate) fn x11_window(_frame: &eframe::Frame) -> Option<u64> {
    None
}

fn user_text(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    text: &str,
    color: egui::Color32,
) -> egui::Response {
    let room = ui.available_width().max(0.0); // not a size: a bound or no rounding
    let laid = labels.lay(ui.ctx(), text, color, room);
    let size = Labels::size(ui.ctx(), &laid);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    labels.paint(ui.painter(), rect.min, &laid);
    response
}

impl AxiomApp {
    /// `markdown.preview`: open the active Markdown document's preview in
    /// a tab beside it, keeping the editor focused.
    pub(super) fn open_markdown_preview(&mut self) {
        let Some(doc) = self.active() else { return };
        if self.ide.markdown_preview(doc).is_none() {
            self.notify(Notice::Info("Open a Markdown file to preview it.".into()));
            return;
        }
        let key = TabKey::Preview(doc);
        let groups = &mut self.shell.groups;
        let from = groups.active;
        if let Some(group) = groups.groups.iter().position(|g| g.tabs.contains(&key)) {
            groups.focus_group(group);
            self.shell.open(key);
        } else if groups.groups.len() > from + 1 {
            groups.focus_group(from + 1);
            self.shell.open(key);
        } else if !groups.split(key) {
            self.shell.open(key);
        }
        self.previews.tabs.entry(doc).or_insert_with(Tab::new);
        // The editor keeps the keyboard; the preview follows its caret.
        self.shell.groups.focus_group(from);
        self.shell
            .focus
            .focus(ide_workbench::model::focus::Region::Editors(from));
    }

    pub(super) fn preview_tab_info(&self, doc: DocumentId) -> Option<(String, String)> {
        let d = self.ide.document(doc)?;
        let name = d
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some((
            format!("Preview {name}"),
            format!("Markdown preview of {}", d.path.display()),
        ))
    }

    pub(super) fn close_preview_tab(&mut self, group: usize, doc: DocumentId) {
        let still_open = self.shell.close_tab(group, TabKey::Preview(doc), None);
        if !still_open && let Some(mut tab) = self.previews.tabs.remove(&doc) {
            tab.end();
        }
    }

    /// Whether something drawn over the editors needs the preview hidden:
    /// a dialog (a preview is never focusable while a confirmation is
    /// open) or a popup that an embedded window would cover.
    fn preview_covered(&self, ctx: &egui::Context) -> bool {
        self.dialog.is_some() || egui::Popup::is_any_open(ctx) || self.shell.palette.is_some()
    }

    /// The preview tab of `doc` in `pane`.
    pub(super) fn preview_pane(&mut self, ui: &mut egui::Ui, doc: DocumentId, pane: usize) {
        let t = crate::style::tokens(ui.ctx());
        let c = crate::style::colors(ui.ctx());
        let covered = self.preview_covered(ui.ctx());
        let tab = self.previews.tabs.entry(doc).or_insert_with(Tab::new);
        tab.drawn = true;
        let mut reload = false;
        let title = self
            .preview_tab_info(doc)
            .map(|(_, hover)| hover)
            .unwrap_or_default();

        // The frame's header: what is previewed, and Reload.
        let header = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(
                t.spacing.m as i8,
                t.spacing.s as i8,
            ))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    user_text(ui, &mut self.labels, &title, c.strong);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Reload")
                            .on_hover_text("Start the preview again")
                            .clicked()
                        {
                            reload = true;
                        }
                    });
                });
            });
        let _ = header;
        let tab = self.previews.tabs.get_mut(&doc).expect("inserted above");
        if reload {
            tab.end();
            tab.model.reload();
        }
        if let Some(status) = tab.model.status() {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(
                    t.spacing.m as i8,
                    t.spacing.s as i8,
                ))
                .show(ui, |ui| {
                    for line in status.lines() {
                        let r = user_text(ui, &mut self.labels, line, c.muted);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, line));
                    }
                });
        }

        // The body: a focusable area the host's window is placed over.
        let body = ui.available_rect_before_wrap();
        let id = ui.scope_id().with(("markdown-preview-body", pane));
        let response = ui.interact(body, id, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Document, true, &title));
        if response.clicked() {
            response.request_focus();
        }
        let wants_focus = response.gained_focus();

        // Start the host on first show (never before, never kept warm).
        let tab = self.previews.tabs.get_mut(&doc).expect("inserted above");
        if tab.host.is_none() && tab.model.stage == Stage::Starting {
            match self
                .previews
                .program
                .clone()
                .or_else(|| host_program().map(|p| (p, Vec::new())))
            {
                None => {
                    tab.model.greeted(&ide_preview_channel::Sandbox::Refused {
                        reason: "The preview host program (axiom-preview-host) is not installed beside Sorite.".into(),
                    });
                }
                Some((program, args)) => {
                    let ctx = ui.ctx().clone();
                    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
                    match PreviewHost::start(
                        &self.previews.supervisor,
                        &program,
                        &args,
                        self.previews.timing,
                        wake,
                    ) {
                        Ok(host) => {
                            tab.host = Some(host);
                            self.previews.started += 1;
                        }
                        Err(e) => tab
                            .model
                            .failed(format!("the preview host did not start ({e})")),
                    }
                }
            }
        }

        // Pages: when the document changed (after a short pause) or the
        // theme did.
        let toasts = self.previews.toasts;
        let tab = self.previews.tabs.get_mut(&doc).expect("inserted above");
        let theme = model::theme(&t);
        let caret = self.ide.document(doc).map(|d| d.selection.head as u64);
        match self.ide.document(doc).map(|d| d.revision().0) {
            None => tab.model.no_document(),
            Some(revision) if tab.model.accepting() && tab.model.wants(revision, &theme) => {
                let now = Instant::now();
                let since = match tab.changed {
                    Some((r, at)) if r == revision => now.duration_since(at),
                    _ => {
                        // The first page goes at once; edits wait a moment.
                        let first = tab.model.pages_sent == 0;
                        tab.changed = Some((revision, now));
                        if first { REFRESH } else { Duration::ZERO }
                    }
                };
                if since >= REFRESH {
                    match self.ide.markdown_preview(doc) {
                        Some((revision, preview)) => {
                            if let Some(page) = tab.model.page(
                                revision,
                                &preview.html,
                                preview.truncated,
                                &theme,
                                caret,
                            ) && let Some(host) = &tab.host
                            {
                                host.send(page);
                            }
                        }
                        None => tab.model.no_document(),
                    }
                } else {
                    ui.ctx().request_repaint_after(REFRESH - since);
                }
            }
            Some(_) => {}
        }
        if let Some(caret) = caret
            && let Some(reveal) = tab.model.follow_caret(caret)
            && let Some(host) = &tab.host
        {
            host.send(reveal);
        }

        // Place and show the host's window over the body, or hide it.
        // Native windows cover whatever egui draws: the window stops
        // above transient notifications.
        let mut body = body;
        if let Some(toasts) = toasts
            && toasts.intersects(body)
        {
            body.max.y = body.max.y.min(toasts.min.y).max(body.min.y + 1.0); // not a size: a bound or no rounding
        }
        let ppp = ui.ctx().pixels_per_point();
        let rect = [
            (body.min.x * ppp).round() as i32,
            (body.min.y * ppp).round() as i32,
            (body.width() * ppp).round().max(1.0) as i32, // not a size: a bound or no rounding
            (body.height() * ppp).round().max(1.0) as i32, // not a size: a bound or no rounding
        ];
        let parent = self.previews.parent;
        let visible = !covered && matches!(tab.model.stage, Stage::Loading | Stage::Shown);
        if let Some(host) = &tab.host {
            if visible && tab.placed != Some((parent, rect)) {
                host.send(ToHost::Place {
                    parent,
                    x: rect[0],
                    y: rect[1],
                    width: rect[2] as u32,
                    height: rect[3] as u32,
                });
                tab.placed = Some((parent, rect));
            }
            if visible != tab.shown {
                host.send(ToHost::Visible { shown: visible });
                tab.shown = visible;
            }
            if wants_focus && visible {
                host.send(ToHost::Focus);
            }
        }
        if !visible || tab.host.is_none() {
            // The frame's own body: the page's background, so the frame
            // never flashes another colour.
            ui.painter()
                .rect_filled(body, 0.0, crate::style::color(t.palette.editor)); // not a size: a bound or no rounding
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                body.shrink(1.0), // not a size: a bound or no rounding
                0.0,              // not a size: a bound or no rounding
                egui::Stroke::new(
                    t.shape.focus_ring,
                    crate::style::color(t.palette.focus_ring),
                ),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// Before the frame: read every host's events. After drawing:
    /// [`Self::previews_after_frame`] hides what was not drawn.
    pub(super) fn follow_previews(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        for (doc, tab) in &mut self.previews.tabs {
            tab.drawn = false;
            let events = tab
                .host
                .as_ref()
                .map(PreviewHost::events)
                .unwrap_or_default();
            for event in events {
                match event {
                    HostEvent::Greeted(sandbox) => tab.model.greeted(&sandbox),
                    HostEvent::Message(message) => {
                        let (action, reply) = tab.model.message(&message);
                        if let (Some(reply), Some(host)) = (reply, &tab.host) {
                            host.send(reply);
                        }
                        if let Some(action) = action {
                            actions.push((*doc, action));
                        }
                    }
                    HostEvent::Ended(why) if why == HIDDEN_END => {
                        // Hidden too long: ended, not failed. A new host
                        // starts when the tab is shown again.
                        tab.end();
                        tab.model.reload();
                    }
                    HostEvent::Ended(why) => {
                        tab.end();
                        tab.model.failed(why);
                    }
                }
            }
        }
        for (doc, action) in actions {
            self.preview_action(ctx, doc, action);
        }
    }

    pub(super) fn previews_after_frame(&mut self) {
        for tab in self.previews.tabs.values_mut() {
            if !tab.drawn && tab.shown {
                if let Some(host) = &tab.host {
                    host.send(ToHost::Visible { shown: false });
                }
                tab.shown = false;
            }
        }
    }

    fn preview_action(&mut self, ctx: &egui::Context, doc: DocumentId, action: Action) {
        let group = self
            .shell
            .groups
            .groups
            .iter()
            .position(|g| g.tabs.contains(&TabKey::Document(doc)));
        let focus_editor = |app: &mut Self| {
            if let Some(group) = group {
                app.shell.groups.focus_group(group);
                app.shell.open(doc);
                let view = app.views.entry(doc).or_default();
                view.scroll_to_caret = true;
                view.focus_pane(group);
            }
        };
        match action {
            Action::MoveCaret(src) => {
                let len = self.ide.document(doc).map_or(0, |d| d.text.len_chars());
                self.ide
                    .set_selection(doc, Selection::caret((src as usize).min(len)));
                focus_editor(self);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Action::OpenLink(dest) => {
                if let Some(group) = group {
                    self.shell.groups.focus_group(group);
                }
                match self.ide.follow_markdown_link(doc, &dest) {
                    Ok(events) => self.handle_ide_events(events),
                    Err(e) => self.notify(Notice::Warning(e)),
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Action::Note(text) => self.notify(Notice::Info(text)),
            Action::ReturnFocus => {
                focus_editor(self);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }
}
