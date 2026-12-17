//! The HTTP Requests tool window (Phase 3 034): draws
//! `ide_workbench::model::http_requests` over the core's HTTP client.
//! URLs, headers and bodies come from servers and files, so they are laid
//! out by the editor view's text engine (bidi, shaping, bounds), never as
//! markup. Everything shown arrives masked from the core.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::http_client::{HttpExchangeId, HttpState};
use ide_workbench::model::http_requests::{
    self as model, HttpRequestsView, Outcome, Pane, StatusClass,
};

use super::{Notice, SoriteApp};
use crate::components::row_height;
use crate::labels::Labels;
use crate::style;

enum Act {
    Send(usize),
    Preview(usize),
    Goto(usize),
    Cancel(HttpExchangeId),
    Environment(Option<String>),
    Exchange(HttpExchangeId),
    Pane(Pane),
    CopyCurl(usize),
    CopyExchange(HttpExchangeId),
    Export(HttpExchangeId),
    Clear,
}

impl SoriteApp {
    pub(super) fn follow_http(&mut self) {
        let shown = self.shell_view_shown("http");
        let active = self.active();
        self.http.follow(&self.ide, shown, active);
    }

    pub(super) fn http_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        show(ui, &self.http, &mut self.labels, &mut acts);
        for act in acts {
            self.http_act(ui.ctx(), act);
        }
    }

    fn http_act(&mut self, ctx: &egui::Context, act: Act) {
        let h = &mut self.http;
        match act {
            Act::Send(i) => h.send(&mut self.ide, i),
            Act::Preview(i) => h.preview(&self.ide, i),
            Act::Goto(line) => {
                if let Some(path) = h
                    .file
                    .as_ref()
                    .and_then(|(d, _)| self.ide.document(*d))
                    .map(|d| d.path.clone())
                {
                    self.open_at(&path, Some(line + 1));
                }
            }
            Act::Cancel(id) => h.cancel(&mut self.ide, id),
            Act::Environment(name) => h.select_environment(&mut self.ide, name.as_deref()),
            Act::Exchange(id) => h.select_exchange(&self.ide, id),
            Act::Pane(p) => h.pane = p,
            Act::CopyCurl(i) => match h.curl(&self.ide, i) {
                Ok(curl) => {
                    ctx.copy_text(crate::clipboard::to_system(&curl));
                    self.notify(Notice::Info(
                        "Copied the request as a curl command (secrets masked)".into(),
                    ));
                }
                Err(e) => h.error = Some(e),
            },
            Act::CopyExchange(id) => {
                if let Some(text) = self.ide.http_exchange_text(id) {
                    ctx.copy_text(crate::clipboard::to_system(&text));
                }
            }
            Act::Export(id) => self.export_http_exchange(id),
            Act::Clear => h.clear_history(&mut self.ide),
        }
        ctx.request_repaint();
    }

    /// `http.exportExchange`: the shown exchange (else the newest) to a
    /// file the person picks; an existing file is never replaced.
    fn export_http_exchange(&mut self, id: HttpExchangeId) {
        if let Some(file) = rfd::FileDialog::new()
            .set_file_name("exchange.txt")
            .save_file()
        {
            self.http.export(&self.ide, id, &file);
            if let Some(e) = self.http.error.clone() {
                self.notify(Notice::Warning(e));
            }
        }
    }

    /// The frontend's HTTP commands (the core sends, cancels and clears).
    pub(super) fn run_http_command(&mut self, id: &str, ctx: &egui::Context) -> bool {
        use ide_core::commands::ids;
        match id {
            ids::HTTP_SELECT_ENVIRONMENT => {
                // The window's environment list is the picker.
                self.show_view("http");
                self.http.stale();
            }
            ids::HTTP_COPY_AS_CURL => {
                let at_caret = self.active().and_then(|doc| {
                    let d = self.ide.document(doc)?;
                    let line = d.text.char_to_line(d.selection.head);
                    Some(self.ide.http_request_at_line(doc, line).map(|i| (doc, i)))
                });
                match at_caret.flatten() {
                    Some((doc, i)) => match self.ide.http_request_preview(doc, i) {
                        Ok(p) => {
                            ctx.copy_text(crate::clipboard::to_system(&p.curl));
                            self.notify(Notice::Info(
                                "Copied the request as a curl command (secrets masked)".into(),
                            ));
                        }
                        Err(e) => self.notify(Notice::Warning(e)),
                    },
                    None => self.notify(Notice::Info(
                        "Put the caret in a request of an .http file".into(),
                    )),
                }
            }
            ids::HTTP_EXPORT => {
                let id = self
                    .http
                    .exchange
                    .or_else(|| self.ide.http_history().last().map(|e| e.id));
                match id {
                    Some(id) => self.export_http_exchange(id),
                    None => self.notify(Notice::Info("No request has been sent yet".into())),
                }
            }
            _ => return false,
        }
        ctx.request_repaint();
        true
    }
}

fn show(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    environment(ui, m, acts);
    for e in &m.environment_errors {
        ui.colored_label(c.warning, e);
    }
    if let Some(e) = &m.error {
        let r = ui.colored_label(c.error, e);
        r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, e));
    }
    ui.separator();
    let height = ui.available_height();
    // Requests of the file above, exchanges and the response below.
    egui::ScrollArea::vertical()
        .id_salt("http-requests")
        .max_height((height * 0.3).max(row_height(ui) * 3.0))
        .auto_shrink([false, true])
        .show(ui, |ui| requests(ui, m, labels, acts));
    ui.separator();
    ui.horizontal(|ui| {
        ui.strong("History");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!m.history.is_empty(), egui::Button::new("Clear"))
                .on_hover_text("Forget finished exchanges")
                .clicked()
            {
                acts.push(Act::Clear);
            }
        });
    });
    egui::ScrollArea::vertical()
        .id_salt("http-history")
        .max_height((ui.available_height() * 0.3).max(row_height(ui) * 3.0))
        .auto_shrink([false, true])
        .show(ui, |ui| history(ui, m, labels, acts));
    ui.separator();
    ui.horizontal(|ui| {
        for p in Pane::ALL {
            let r = ui.selectable_label(m.pane == p, p.title());
            r.widget_info(|| WidgetInfo::selected(Role::Tab, true, m.pane == p, p.title()));
            if r.clicked() {
                acts.push(Act::Pane(p));
            }
        }
        if let Some(id) = m.exchange
            && m.pane != Pane::Preview
        {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Export…").clicked() {
                    acts.push(Act::Export(id));
                }
                if ui
                    .button("Copy")
                    .on_hover_text("Copy the exchange as text (secrets masked)")
                    .clicked()
                {
                    acts.push(Act::CopyExchange(id));
                }
            });
        }
    });
    match m.pane {
        Pane::Response => response(ui, m, labels),
        Pane::Request => sent(ui, m, labels),
        Pane::Preview => preview(ui, m, labels),
    }
}

fn environment(ui: &mut egui::Ui, m: &HttpRequestsView, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.label("Environment");
        let current = m
            .selected_environment
            .clone()
            .unwrap_or_else(|| "None (file variables only)".into());
        let combo = egui::ComboBox::from_id_salt("http-environment")
            .selected_text(&current)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        m.selected_environment.is_none(),
                        "None (file variables only)",
                    )
                    .clicked()
                {
                    acts.push(Act::Environment(None));
                }
                for e in &m.environments {
                    let on = m.selected_environment.as_deref() == Some(&e.name);
                    let secrets = e.variables.iter().filter(|(_, v)| v.is_none()).count();
                    let hover = format!(
                        "{} values ({secrets} secret) from {}",
                        e.variables.len(),
                        e.providers.join(", ")
                    );
                    if ui
                        .selectable_label(on, &e.name)
                        .on_hover_text(hover)
                        .clicked()
                    {
                        acts.push(Act::Environment(Some(e.name.clone())));
                    }
                }
            });
        combo.response.widget_info(|| {
            WidgetInfo::labeled(Role::ComboBox, true, format!("Environment: {current}"))
        });
    });
}

fn requests(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let Some((_, file)) = &m.file else {
        ui.weak("Open an .http file to see its requests. Nothing is sent until you choose Send.");
        return;
    };
    if file.requests.is_empty() {
        ui.weak("This file has no requests. Separate requests with ### lines.");
    }
    for r in &file.requests {
        let label = model::request_label(r.name.as_deref(), &r.method, &r.url);
        ui.horizontal(|ui| {
            if ui
                .button("Send")
                .on_hover_text("Send this request now")
                .clicked()
            {
                acts.push(Act::Send(r.index));
            }
            let sel = m.request == Some(r.index) && m.pane == Pane::Preview;
            let p = ui.selectable_label(sel, "Preview");
            p.widget_info(|| {
                WidgetInfo::selected(Role::Button, true, sel, format!("Preview {label}"))
            });
            if p.on_hover_text("What it would send, secrets masked")
                .clicked()
            {
                acts.push(Act::Preview(r.index));
            }
            if ui
                .small_button("curl")
                .on_hover_text("Copy as a curl command (secrets masked)")
                .clicked()
            {
                acts.push(Act::CopyCurl(r.index));
            }
            let room = ui.available_width();
            let shown = labels.show_within(ui, &label, c.text, room);
            if shown
                .interact(egui::Sense::click())
                .on_hover_text(format!("Line {}", r.line + 1))
                .clicked()
            {
                acts.push(Act::Goto(r.line));
            }
        });
    }
    for (line, problem) in &file.problems {
        ui.colored_label(c.warning, format!("Line {}: {problem}", line + 1));
    }
    if file.truncated {
        ui.weak("Only the start of this large file was read.");
    }
}

fn history(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    if m.history.is_empty() {
        ui.weak("No requests sent this session.");
    }
    for e in &m.history {
        let text = model::history_text(e);
        let color = match (&e.state, e.status.map(model::status_class)) {
            (HttpState::Failed(_), _) | (_, Some(StatusClass::Error)) => c.error,
            (HttpState::Cancelled, _) => c.muted,
            _ => c.text,
        };
        ui.horizontal(|ui| {
            let selected = m.exchange == Some(e.id);
            if e.state == HttpState::Sending {
                ui.add(egui::Spinner::new());
                if ui.button("Cancel").clicked() {
                    acts.push(Act::Cancel(e.id));
                }
            }
            let room = ui.available_width();
            let r = labels
                .show_within(ui, &text, color, room)
                .interact(egui::Sense::click());
            crate::components::mark_selected(ui, &r, selected);
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &text));
            if r.clicked() {
                acts.push(Act::Exchange(e.id));
            }
        });
    }
}

fn headers(ui: &mut egui::Ui, labels: &mut Labels, id: &str, list: &[(String, String)]) {
    let c = style::colors(ui.ctx());
    egui::CollapsingHeader::new(format!("Headers ({})", list.len()))
        .id_salt(id)
        .show(ui, |ui| {
            for (k, v) in list {
                labels.show(ui, &format!("{k}: {v}"), c.text);
            }
        });
}

/// Lines of text in a scrolled area, only the visible ones laid out.
fn lines(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    id: &str,
    text: &str,
    ranges: &[std::ops::Range<usize>],
) {
    let c = style::colors(ui.ctx());
    let h = row_height(ui);
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_rows(ui, h, ranges.len(), |ui, rows| {
            for r in &ranges[rows] {
                labels.show(ui, &text[r.clone()], c.text);
            }
        });
}

fn response(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels) {
    let c = style::colors(ui.ctx());
    let Some(x) = &m.exchange_data else {
        match m
            .exchange
            .and_then(|id| m.history.iter().find(|e| e.id == id))
        {
            Some(e) if e.state == HttpState::Sending => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new());
                    ui.label("Sending…");
                });
            }
            _ => {
                ui.weak("Send a request to see its response here.");
            }
        }
        return;
    };
    for (i, line) in model::outcome_lines(x).iter().enumerate() {
        let color = match (&x.outcome, i) {
            (Outcome::Response(r), 0) => match model::status_class(r.status) {
                StatusClass::Success => c.success,
                StatusClass::Error => c.error,
                _ => c.text,
            },
            (Outcome::Failed(_), _) => c.error,
            _ => c.muted,
        };
        let r = labels.show(ui, line, color);
        if i == 0 {
            r.widget_info(|| WidgetInfo::labeled(Role::Status, true, line));
        }
    }
    if let Outcome::Response(r) = &x.outcome {
        headers(ui, labels, "http-response-headers", &r.headers);
        if let Some(body) = &m.body {
            if let Some(t) = &body.content_type {
                ui.weak(t);
            }
            lines(ui, labels, "http-response-body", &body.text, &m.body_lines);
        }
    }
}

fn sent(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels) {
    let c = style::colors(ui.ctx());
    let Some(x) = &m.exchange_data else {
        ui.weak("Select a finished exchange.");
        return;
    };
    labels.show(ui, &format!("{} {}", x.sent.method, x.sent.url), c.strong);
    headers(ui, labels, "http-sent-headers", &x.sent.headers);
    request_body(ui, labels, x.sent.body.as_deref(), x.sent.body_bytes);
}

fn request_body(ui: &mut egui::Ui, labels: &mut Labels, body: Option<&str>, bytes: usize) {
    if let Some(body) = body {
        let ranges = model::line_ranges(body);
        lines(ui, labels, "http-request-body", body, &ranges);
        if bytes > body.len() {
            ui.weak(format!(
                "Only the start of the body is shown ({}).",
                model::size_text(bytes)
            ));
        }
    }
}

fn preview(ui: &mut egui::Ui, m: &HttpRequestsView, labels: &mut Labels) {
    let c = style::colors(ui.ctx());
    match &m.preview {
        None => {
            ui.weak("Choose Preview beside a request to see what it would send.");
        }
        Some(Err(e)) => {
            let r = ui.colored_label(c.error, e);
            r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, e));
        }
        Some(Ok(p)) => {
            for note in &p.notes {
                ui.colored_label(c.warning, note);
            }
            labels.show(
                ui,
                &format!("{} {}", p.request.method, p.request.url),
                c.strong,
            );
            headers(ui, labels, "http-preview-headers", &p.request.headers);
            request_body(ui, labels, p.request.body.as_deref(), p.request.body_bytes);
        }
    }
}
