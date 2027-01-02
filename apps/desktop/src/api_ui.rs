//! The API Explorer (P4E-017): draws `ide_workbench::model::api_explorer`.
//! It shows the description in the active editor and stays on the last one
//! when another file is active. Nothing is sent from here: a request is
//! written into a document of its own, for the person to send.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::api_contracts::contract::{Api, Place};
use ide_core::api_contracts::tools::compare::Effect;
use ide_core::api_contracts::{Against, Shown};
use ide_workbench::model::api_explorer::{self as model, ApiModel, Line, Row};
use ide_workbench::model::icons::Icon;

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// How much of the height the list takes beside the details.
const LIST_SHARE: f32 = 0.45; // not a size: a share

enum Act {
    Again,
    Compare(Against),
    CompareFile,
    EndCompare,
    FindInCode(String),
    CheckAnswer,
    Go(Place, bool),
    GoCode(usize),
    Request(usize),
}

fn said(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out the command that shows the window. Returns whether `id`
    /// was it.
    pub(super) fn run_api_command(&mut self, id: &str) -> bool {
        if id != ide_core::api_contracts::SHOW {
            return false;
        }
        self.show_view(ide_core::api_contracts::VIEW);
        true
    }

    /// Forget the description once the window is not shown.
    pub(super) fn rest_api_explorer(&mut self) {
        if self.ide.shown_api().is_some() && !self.shell_view_shown(ide_core::api_contracts::VIEW) {
            self.ide.close_api();
        }
    }

    pub(super) fn api_view(&mut self, ui: &mut egui::Ui) {
        // Followed when another file becomes the active one, so that the
        // end of a comparison leads back to what was compared although
        // its older side is still open in front.
        let active = self.active().filter(|d| self.ide.is_api_description(*d));
        if active != self.api.followed || self.ide.shown_api().is_none() {
            self.api.followed = active;
            if let Some(doc) = active {
                self.ide.show_api(doc);
            }
        }
        let Some(act) = self.api_contents(ui) else {
            return;
        };
        match act {
            Act::Again => self.ide.read_api_again(),
            Act::Compare(against) => self.ide.compare_api(against),
            Act::CompareFile => {
                let picker = rfd::FileDialog::new().add_filter("OpenAPI", &["json", "yaml", "yml"]);
                if let Some(file) = picker.pick_file() {
                    self.ide.compare_api(Against::File(file));
                }
            }
            Act::EndCompare => self.ide.end_api_comparison(),
            Act::FindInCode(project) => {
                if let Err(why) = self.ide.find_api_in_code(&project) {
                    self.notify(Notice::Info(why));
                }
            }
            Act::CheckAnswer => match self.ide.last_http_answer() {
                Some(id) => self.ide.check_api_answer(id),
                None => self.notify(Notice::Info(
                    "No request was answered in this session yet. Send one from an .http file first."
                        .into(),
                )),
            },
            Act::Go(place, old) => {
                let events = self.ide.open_api_place(&place, old);
                self.handle_ide_events(events);
            }
            Act::GoCode(endpoint) => {
                let events = self.ide.open_api_code(endpoint);
                self.handle_ide_events(events);
            }
            Act::Request(operation) => {
                if let Some(doc) = self.ide.new_api_request(operation, self.api.server) {
                    self.show_document(doc);
                }
            }
        }
    }

    fn api_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide, api: model, ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let Some(shown) = ide.shown_api() else {
            status(
                ui,
                c.muted,
                "Open an OpenAPI 3 file (JSON or YAML) to see what it describes.",
            );
            return None;
        };
        model.view(shown);
        let mut act = None;
        let file = shown
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        ui.horizontal_wrapped(|ui| {
            match &shown.api {
                Some(api) => {
                    let title = format!("{} {}", api.title, api.version);
                    let r = ui.selectable_label(
                        model.chosen().is_none(),
                        egui::RichText::new(&title).strong(),
                    );
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
                    if r.on_hover_text("Show what the whole description says")
                        .clicked()
                    {
                        model.choose_none();
                    }
                    said(ui, c.muted, &format!("{} in {file}", api.form));
                }
                None => said(ui, c.text, &file),
            }
            if shown.reading {
                ui.spinner();
            }
        });
        if let Some(why) = &shown.problem {
            let older = match shown.api {
                Some(_) => " Shown is what it said before.",
                None => "",
            };
            status(
                ui,
                c.warning,
                &format!("{file} cannot be read: {why}.{older}"),
            );
        }
        let api = shown.api.clone()?;
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Compare", |ui| {
                if ui.button("With Last Commit").clicked() {
                    act = Some(Act::Compare(Against::Revision("HEAD".into())));
                    ui.close();
                }
                if ui.button("With File…").clicked() {
                    act = Some(Act::CompareFile);
                    ui.close();
                }
                let field = ui.add(
                    egui::TextEdit::singleline(&mut model.revision)
                        .hint_text("Branch, tag or commit"),
                );
                field.widget_info(|| {
                    WidgetInfo::labeled(Role::TextInput, true, "Branch, tag or commit")
                });
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let named = model.revision.trim().to_owned();
                let button = egui::Button::new("With This Revision");
                let pressed = ui.add_enabled(!named.is_empty(), button).clicked();
                if (pressed || entered) && !named.is_empty() {
                    act = Some(Act::Compare(Against::Revision(named)));
                    ui.close();
                }
            });
            ui.menu_button("Find in Code", |ui| {
                let projects = ide.api_code_projects();
                if projects.is_empty() {
                    ui.label("No project here has endpoints that Sorite can find.");
                }
                for (id, name) in projects {
                    if ui.button(name).clicked() {
                        act = Some(Act::FindInCode(id));
                        ui.close();
                    }
                }
            });
            let check = ui.button("Check Last Answer");
            if check
                .on_hover_text("Compare the last answer of the HTTP client with what is described")
                .clicked()
            {
                act = Some(Act::CheckAnswer);
            }
            if icons::button(ui, Icon::Refresh, "Read Description Again").clicked() {
                act = Some(Act::Again);
            }
        });
        if let Some((_, check)) = &shown.answer {
            ui.separator();
            answer(ui, check);
        }
        ui.separator();
        if shown.compared.is_some() {
            return comparison(ui, model, shown).or(act);
        }
        list(ui, model, shown, &api)
            .or_else(|| details(ui, model, shown, &api))
            .or(act)
    }
}

/// What the description says about the last answer.
fn answer(ui: &mut egui::Ui, check: &ide_core::api_contracts::AnswerCheck) {
    let c = style::colors(ui.ctx());
    said(ui, c.strong, &check.of);
    for (at, what) in &check.problems {
        let at = at.map_or_else(String::new, |n| format!("Line {n}: "));
        said(ui, c.error, &format!("{at}{what}"));
    }
    for note in &check.notes {
        said(ui, c.muted, note);
    }
    if let Some(operation) = &check.operation
        && check.problems.is_empty()
        && check.notes.is_empty()
    {
        said(
            ui,
            c.success,
            &format!("It fits what {operation} describes."),
        );
    }
}

fn list(ui: &mut egui::Ui, model: &mut ApiModel, shown: &Shown, api: &Api) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let field = ui.add(
        egui::TextEdit::singleline(&mut model.filter)
            .hint_text("Filter by path, name, tag or schema")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter the description"));
    if let Some((code, found)) = &shown.code {
        let webhooks = api.operations.iter().filter(|o| o.webhook).count();
        let of = api.operations.len() - webhooks;
        let text = format!(
            "{} of {of} operations were found in code. {}",
            of - found.not_found.len(),
            match found.undescribed.len() {
                0 => "Every endpoint in code is described.".to_owned(),
                1 => "1 endpoint in code is not described.".to_owned(),
                n => format!("{n} endpoints in code are not described."),
            }
        );
        status(ui, c.muted, &text);
        for note in &code.notes {
            status(ui, c.warning, note);
        }
    } else if shown.project.is_some() {
        status(ui, c.muted, "Looking for endpoints in code…");
    }
    let row_h = components::row_height(ui);
    let mut act = None;
    let rows = model.rows().to_vec();
    if rows.is_empty() {
        status(ui, c.muted, "Nothing fits the filter.");
        return None;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = rows.iter().position(|r| model.is_chosen(r, api));
    let (mut click, mut key) = (None, None);
    let height = ui.available_height() * LIST_SHARE;
    egui::ScrollArea::vertical()
        .id_salt("api-rows")
        .auto_shrink([false, true])
        .max_height(height)
        .show_rows(ui, row_h, rows.len(), |ui, range| {
            for i in range {
                let row = &rows[i];
                let (name, level, expanded) = match row {
                    Row::Group {
                        name,
                        count,
                        expanded,
                    } => (format!("{name} {count}"), 1, Some(*expanded)),
                    Row::Operation(o) => {
                        let o = &api.operations[*o];
                        (format!("{} {}", o.name(), o.summary), 2, None)
                    }
                    Row::Schema(name) => (name.clone(), 2, None),
                };
                let missing = match (row, &shown.code) {
                    (Row::Operation(o), Some((_, found))) => found.not_found.contains(o),
                    _ => false,
                };
                let name = if missing {
                    format!("{name}, not found in code")
                } else {
                    name
                };
                let id = match row {
                    Row::Group { name, .. } => ui.scope_id().with(("api-group", name)),
                    Row::Operation(o) => ui.scope_id().with(("api-operation", *o)),
                    Row::Schema(name) => ui.scope_id().with(("api-schema", name)),
                };
                let tab_stop = Some(i) == chosen || (chosen.is_none() && i == 0);
                let r = components::tree_row(
                    ui,
                    id,
                    row_h,
                    &name,
                    level,
                    expanded,
                    Some(i) == chosen,
                    tab_stop,
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                match row {
                    Row::Group {
                        name,
                        count,
                        expanded,
                    } => {
                        let icon = t.sizes.icon;
                        let at = egui::Rect::from_center_size(
                            egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                            egui::vec2(icon, icon),
                        );
                        let sign = if *expanded { Icon::Down } else { Icon::Chevron };
                        icons::paint(ui.painter(), at, sign, c.muted);
                        *rect.left_mut() += icon + t.spacing.s;
                        let count = format!("  {count}");
                        line(ui, rect, &font, &[(name, c.text), (&count, c.muted)]);
                    }
                    Row::Operation(o) => {
                        let o = &api.operations[*o];
                        *rect.left_mut() += t.sizes.indent;
                        let path = if o.deprecated { c.muted } else { c.text };
                        let method = format!("{} ", o.method);
                        let more = match (missing, o.deprecated) {
                            (true, _) => "  not found in code".to_owned(),
                            (_, true) => "  deprecated".to_owned(),
                            _ => format!("  {}", o.summary),
                        };
                        let colour = if missing { c.warning } else { c.muted };
                        line(
                            ui,
                            rect,
                            &font,
                            &[(&method, c.accent), (&o.path, path), (&more, colour)],
                        );
                    }
                    Row::Schema(name) => {
                        *rect.left_mut() += t.sizes.indent;
                        line(ui, rect, &font, &[(name, c.text)]);
                    }
                }
                components::context_menu(ui, &r.response, |ui| {
                    let place = match row {
                        Row::Group { .. } => None,
                        Row::Operation(o) => api.operations[*o].place.clone(),
                        Row::Schema(name) => api.schemas.get(name).and_then(|s| s.place.clone()),
                    };
                    if let Some(place) = place
                        && ui.button("Go to Source").clicked()
                    {
                        act = Some(Act::Go(place, false));
                        ui.close();
                    }
                    if let Row::Operation(o) = row
                        && !api.operations[*o].webhook
                        && ui.button("New Request").clicked()
                    {
                        act = Some(Act::Request(*o));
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
        model.choose(&row, api);
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, &row) {
            (TreeKey::Down, _) => model.step(1, api),
            (TreeKey::Up, _) => model.step(-1, api),
            (
                TreeKey::Left,
                Row::Group {
                    name,
                    expanded: true,
                    ..
                },
            )
            | (
                TreeKey::Right,
                Row::Group {
                    name,
                    expanded: false,
                    ..
                },
            ) => model.toggle(name),
            (TreeKey::Enter, Row::Group { .. }) => model.choose(&row, api),
            (TreeKey::Enter, _) => act = model.place(api).map(|p| Act::Go(p, false)),
            _ => {}
        }
        ui.ctx().request_repaint();
    }
    if let Some((code, found)) = shown
        .code
        .as_ref()
        .filter(|(_, f)| !f.undescribed.is_empty())
    {
        egui::CollapsingHeader::new("In Code and Not Described")
            .id_salt("api-undescribed")
            .show(ui, |ui| {
                for i in found.undescribed.iter().take(100) {
                    let o = &code.operations[*i];
                    let name = o.name();
                    if ui.link(name.trim()).on_hover_text(&o.summary).clicked() {
                        act = Some(Act::GoCode(*i));
                    }
                }
            });
    }
    act
}

fn details(ui: &mut egui::Ui, model: &mut ApiModel, shown: &Shown, api: &Api) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.separator();
    if let Some(place) = model.place(api) {
        let operation = model.operation(api);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Go to Source").clicked() {
                act = Some(Act::Go(place, false));
            }
            let Some(i) = operation else { return };
            let o = &api.operations[i];
            if !o.webhook {
                if ui
                    .button("New Request")
                    .on_hover_text("Write a request into a new .http document. Nothing is sent.")
                    .clicked()
                {
                    act = Some(Act::Request(i));
                }
                let servers = ide_core::api_contracts::tools::request::servers(api, o);
                if servers.len() > 1 {
                    let url = |n: usize| servers.get(n).map_or("", |s| s.url.as_str());
                    egui::ComboBox::from_id_salt("api-server")
                        .selected_text(url(model.server))
                        .truncate()
                        .show_ui(ui, |ui| {
                            for n in 0..servers.len() {
                                ui.selectable_value(&mut model.server, n, url(n));
                            }
                        })
                        .response
                        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Server"));
                }
            }
            let code = shown
                .code
                .as_ref()
                .and_then(|(_, f)| f.both.iter().find(|(a, _)| *a == i));
            if let Some((_, endpoint)) = code
                && ui.button("Go to Code").clicked()
            {
                act = Some(Act::GoCode(*endpoint));
            }
        });
    }
    egui::ScrollArea::vertical()
        .id_salt("api-details")
        .auto_shrink(false)
        .show(ui, |ui| {
            for one in model.lines() {
                match one {
                    Line::Heading(text) => {
                        ui.add_space(t.spacing.s);
                        let r = ui.strong(text);
                        r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
                    }
                    Line::Text(text) => said(ui, c.text, text),
                    Line::Muted(text) => said(ui, c.muted, text),
                    Line::Code(text) => {
                        let text = egui::RichText::new(text).monospace().color(c.muted);
                        ui.add(egui::Label::new(text).selectable(true).wrap());
                    }
                    Line::Field {
                        depth,
                        name,
                        kind,
                        required,
                        deprecated,
                        text,
                    } => {
                        field(ui, *depth, (name, kind, text), (*required, *deprecated));
                    }
                }
            }
        });
    act
}

/// A parameter or a member: its name, what it is, and what is said of it.
fn field(
    ui: &mut egui::Ui,
    depth: usize,
    (name, kind, text): (&str, &str, &str),
    (required, deprecated): (bool, bool),
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    let mut put = |text: &str, colour| {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), colour));
    };
    put(name, if deprecated { c.muted } else { c.strong });
    if !kind.is_empty() {
        put(&format!("  {kind}"), c.accent);
    }
    if required {
        put("  required", c.warning);
    }
    if deprecated {
        put("  deprecated", c.muted);
    }
    if !text.is_empty() {
        put(&format!("  {text}"), c.muted);
    }
    let whole = job.text.clone();
    ui.horizontal(|ui| {
        #[allow(clippy::cast_precision_loss)]
        ui.add_space(t.sizes.indent * depth as f32);
        let r = ui.add(egui::Label::new(job).wrap());
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &whole));
    });
}

fn comparison(ui: &mut egui::Ui, model: &mut ApiModel, shown: &Shown) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let compared = shown.compared.as_ref()?;
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Back to Description").clicked() {
            act = Some(Act::EndCompare);
        }
        said(
            ui,
            c.strong,
            &format!("Changes since {}", model::against(&compared.against)),
        );
        ui.checkbox(&mut model.risky_only, "Only what may break");
    });
    let found = match &compared.answer {
        None => {
            ui.spinner();
            return act;
        }
        Some(Err(why)) => {
            status(ui, c.warning, why);
            return act;
        }
        Some(Ok(found)) => found,
    };
    status(ui, c.text, &model::summary(found));
    said(
        ui,
        c.muted,
        "Only the two descriptions are compared. What the API does otherwise is not seen.",
    );
    for note in found.notes.iter().take(10) {
        said(ui, c.muted, note);
    }
    egui::ScrollArea::vertical()
        .id_salt("api-changes")
        .auto_shrink(false)
        .show(ui, |ui| {
            let changes = found.changes.iter().enumerate();
            for (i, change) in
                changes.filter(|(_, x)| !model.risky_only || x.effect != Effect::Fits)
            {
                ui.add_space(t.spacing.s);
                let colour = match change.effect {
                    Effect::Breaks => c.error,
                    Effect::MayBreak => c.warning,
                    Effect::Fits => c.success,
                };
                ui.push_id(i, |ui| {
                    let guess = if change.certain { "" } else { " (likely)" };
                    said(
                        ui,
                        colour,
                        &format!("{}{guess}: {}", change.effect.label(), change.what),
                    );
                    said(
                        ui,
                        c.muted,
                        &format!("{} In {}.", change.why, model::seen_in(change)),
                    );
                    ui.horizontal(|ui| {
                        if let Some(place) = &change.old
                            && ui.link("Before").clicked()
                        {
                            act = Some(Act::Go(place.clone(), true));
                        }
                        if let Some(place) = &change.new
                            && ui.link("Now").clicked()
                        {
                            act = Some(Act::Go(place.clone(), false));
                        }
                    });
                });
            }
        });
    act
}
