//! JSON Schema Studio (P4E-059): draws `ide_workbench::model::json_schema`.
//! It shows the schema in the active editor and stays on the last one when
//! another file is active, so that a file can be checked with it while it is
//! written. What is made here is a document for the person to save.

use std::path::PathBuf;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::api_contracts::Against;
use ide_core::json_schema::tools::compare::Effect;
use ide_core::json_schema::{Checked, Described, SHOW, Shown, Spot, VIEW};
use ide_workbench::model::api_explorer::against;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::json_schema::{self as model, JsonSchemaModel, Page};

use super::data_tools_ui::line;
use super::{Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// How much of the height the remarks take at most.
const REMARKS_SHARE: f32 = 0.3; // not a size: a share

enum Act {
    Again,
    Go(Spot),
    Check(PathBuf),
    CheckFile,
    Sample,
    OpenSample,
    Compare(Against),
    CompareFile,
    Use,
}

fn said(ui: &mut egui::Ui, role: Role, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(role, true, text));
}

/// The name of a file, for a line of text.
fn name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// `orders.json, line 4`.
fn place(spot: &Spot) -> String {
    format!("{}, line {}", name(&spot.path), spot.position.line + 1)
}

impl SoriteApp {
    /// Carry out the command that shows the window. Returns whether `id`
    /// was it.
    pub(super) fn run_json_schema_command(&mut self, id: &str) -> bool {
        if id != SHOW {
            return false;
        }
        self.show_view(VIEW);
        true
    }

    /// Forget the schema once the window is not shown.
    pub(super) fn rest_json_schema(&mut self) {
        if self.ide.shown_json_schema().is_some() && !self.shell_view_shown(VIEW) {
            self.ide.close_json_schema();
        }
    }

    pub(super) fn json_schema_view(&mut self, ui: &mut egui::Ui) {
        // Followed when another file becomes the active one, as the API
        // Explorer does.
        let active = self.active().filter(|d| self.ide.is_json_schema(*d));
        if active != self.json_schema.followed || self.ide.shown_json_schema().is_none() {
            self.json_schema.followed = active;
            if let Some(doc) = active {
                self.ide.show_json_schema(doc);
            }
        }
        // The active file, when it is something to check.
        let other = (self.active())
            .filter(|d| !self.ide.is_json_schema(*d))
            .and_then(|d| self.ide.document(d))
            .map(|d| d.path.clone())
            .filter(|p| {
                let kind = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
                ["json", "jsonc", "yaml", "yml", "toml"].contains(&kind)
            });
        let Some(act) = self.json_schema_contents(ui, other) else {
            return;
        };
        let picker =
            || rfd::FileDialog::new().add_filter("JSON, YAML", &["json", "jsonc", "yaml", "yml"]);
        match act {
            Act::Again => self.ide.read_json_schema_again(),
            Act::Go(spot) => {
                let events = self.ide.open_json_schema_spot(&spot);
                self.handle_ide_events(events);
            }
            Act::Check(path) => self.ide.check_with_json_schema(&path),
            Act::CheckFile => {
                if let Some(file) = picker().add_filter("TOML", &["toml"]).pick_file() {
                    self.ide.check_with_json_schema(&file);
                }
            }
            Act::Sample => {
                let (count, seed) = (self.json_schema.count, self.json_schema.seed);
                self.ide.sample_json_schema(count, seed);
            }
            Act::OpenSample => {
                if let Some(doc) = self.ide.open_json_schema_sample() {
                    self.show_document(doc);
                }
            }
            Act::Compare(against) => self.ide.compare_json_schema(against),
            Act::CompareFile => {
                if let Some(file) = picker().pick_file() {
                    self.ide.compare_json_schema(Against::File(file));
                }
            }
            Act::Use => match self.ide.use_json_schema_for(&self.json_schema.files) {
                Ok(doc) => {
                    self.json_schema.files.clear();
                    self.show_document(doc);
                }
                Err(why) => self.notify(Notice::Warning(why)),
            },
        }
    }

    fn json_schema_contents(&mut self, ui: &mut egui::Ui, other: Option<PathBuf>) -> Option<Act> {
        let Self {
            ide,
            json_schema: model,
            ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let Some(shown) = ide.shown_json_schema() else {
            let hint = "Open a JSON Schema (JSON or YAML) to see what it says. \
                        It is known by its $schema or by a name such as order.schema.json.";
            said(ui, Role::Status, c.muted, hint);
            return None;
        };
        model.view(shown);
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            let file = name(&shown.path);
            let r = ui.strong(&file);
            r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &file));
            if icons::button(ui, Icon::Refresh, "Read Schema Again").clicked() {
                act = Some(Act::Again);
            }
            if shown.reading {
                ui.spinner();
            }
        });
        if let Some(why) = &shown.problem {
            let older = match shown.schema {
                Some(_) => " Shown is what it said before.",
                None => "",
            };
            let text = format!("It cannot be read: {why}.{older}");
            said(ui, Role::Status, c.warning, &text);
        }
        let schema = shown.schema.clone()?;
        said(ui, Role::Label, c.muted, &model::about(&schema));
        ui.horizontal_wrapped(|ui| {
            for page in Page::ALL {
                let on = model.page == page;
                let r = ui.selectable_label(on, page.label());
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, page.label()));
                if r.clicked() {
                    model.page = page;
                }
            }
        });
        ui.separator();
        let more = match model.page {
            Page::Structure => structure(ui, model, &schema),
            Page::Check => check(ui, shown, &schema, other),
            Page::Samples => samples(ui, model, shown, &schema),
            Page::Compare => comparison(ui, model, shown),
            Page::Files => files(ui, model, &ide.json_schema_files()),
        };
        more.or(act)
    }
}

fn structure(ui: &mut egui::Ui, model: &mut JsonSchemaModel, schema: &Described) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut act = remarks(ui, schema);
    let field = ui.add(
        egui::TextEdit::singleline(&mut model.filter)
            .hint_text("Filter by name, type, title or reference")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter the schema"));
    let chosen = model.chosen(schema);
    if let Some(at) = chosen {
        let part = &schema.parts[at];
        let (here, target) = &schema.places[at];
        ui.horizontal_wrapped(|ui| {
            if ui.button("Go to Source").clicked() {
                act = Some(Act::Go(here.clone()));
            }
            if let Some(target) = target
                && ui.button("Go to Definition").clicked()
            {
                act = Some(Act::Go(target.clone()));
            }
            let pointer = format!("#{}", part.pointer);
            let text = egui::RichText::new(&pointer).monospace().color(c.muted);
            let r = ui.add(egui::Label::new(text).selectable(true).wrap());
            r.on_hover_text("Where it is in the schema, as a JSON pointer");
        });
    }
    let rows = model.rows().to_vec();
    if rows.is_empty() {
        said(ui, Role::Status, c.muted, "Nothing fits the filter.");
        return act;
    }
    let (row_h, font) = (
        components::row_height(ui),
        egui::TextStyle::Body.resolve(ui.style()),
    );
    let (mut click, mut key) = (None, None);
    egui::ScrollArea::vertical()
        .id_salt("json-schema-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, rows.len(), |ui, range| {
            for i in range {
                let row = rows[i];
                let part = &schema.parts[row.part];
                let selected = Some(row.part) == chosen;
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("json-schema-part", &part.pointer)),
                    row_h,
                    &model::spoken(part),
                    part.depth + 1,
                    row.expanded,
                    selected,
                    selected || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                #[allow(clippy::cast_precision_loss)]
                {
                    *rect.left_mut() += t.sizes.indent * part.depth as f32;
                }
                let icon = t.sizes.icon;
                let sign = row.expanded.map(|e| match e {
                    true => Icon::Down,
                    false => Icon::Chevron,
                });
                let at = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                if let Some(sign) = sign {
                    icons::paint(ui.painter(), at, sign, c.muted);
                }
                *rect.left_mut() += icon + t.spacing.s;
                let called = model::called(part);
                let required = if part.required { "  required" } else { "" };
                let says = match part.says.as_str() {
                    "" => String::new(),
                    says => format!("  {says}"),
                };
                let link = (part.reference.as_ref()).map(|l| format!("  {}", l.written));
                let found = schema.places[row.part].1.is_some();
                let title = (part.title.as_ref()).map(|t| format!("  {t}"));
                line(
                    ui,
                    rect,
                    &font,
                    &[
                        (&called, c.text),
                        (&says, c.accent),
                        (required, c.warning),
                        (
                            link.as_deref().unwrap_or_default(),
                            if found { c.accent } else { c.warning },
                        ),
                        (title.as_deref().unwrap_or_default(), c.muted),
                    ],
                );
                components::context_menu(ui, &r.response, |ui| {
                    let (here, target) = &schema.places[row.part];
                    if ui.button("Go to Source").clicked() {
                        act = Some(Act::Go(here.clone()));
                        ui.close();
                    }
                    if let Some(target) = target
                        && ui.button("Go to Definition").clicked()
                    {
                        act = Some(Act::Go(target.clone()));
                        ui.close();
                    }
                    if ui.button("Copy Pointer").clicked() {
                        ui.ctx().copy_text(format!("#{}", part.pointer));
                        ui.close();
                    }
                });
                if r.response.clicked() {
                    let on_sign = r
                        .response
                        .interact_pointer_pos()
                        .is_some_and(|p| at.expand(t.spacing.s).contains(p));
                    click = Some((row, on_sign || selected));
                }
                if r.response.double_clicked() {
                    act = Some(Act::Go(schema.places[row.part].0.clone()));
                }
                if let Some(k) = r.key {
                    key = Some((row, k));
                }
            }
        });
    if let Some((row, turn)) = click {
        // The first click chooses, and one on the sign or on what is chosen
        // opens or closes it.
        model.choose(schema, row.part);
        if turn && row.expanded.is_some() {
            model.toggle(schema, row.part);
        }
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => model.step(schema, 1),
            (TreeKey::Up, _) => model.step(schema, -1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => {
                model.toggle(schema, row.part);
            }
            (TreeKey::Enter, _) => act = Some(Act::Go(schema.places[row.part].0.clone())),
            _ => {}
        }
        ui.ctx().request_repaint();
    }
    act
}

/// What in the schema does nothing, leads nowhere or is not checked.
fn remarks(ui: &mut egui::Ui, schema: &Described) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let n = schema.remarks.len() + schema.unchecked.len();
    if n == 0 {
        return None;
    }
    let mut act = None;
    let title = match n {
        1 => "1 remark".to_owned(),
        n => format!("{n} remarks"),
    };
    egui::CollapsingHeader::new(egui::RichText::new(title).color(c.warning))
        .id_salt("json-schema-remarks")
        .show(ui, |ui| {
            let height = ui.available_height() * REMARKS_SHARE;
            egui::ScrollArea::vertical()
                .id_salt("json-schema-remarks-list")
                .auto_shrink([false, true])
                .max_height(height)
                .show(ui, |ui| {
                    for (remark, spot) in schema.remarks.iter().take(200) {
                        let text = format!("{}: {}", place(spot), remark.message);
                        let label = egui::Label::new(&text).wrap().sense(egui::Sense::click());
                        let r = ui.add(label);
                        r.widget_info(|| WidgetInfo::labeled(Role::Link, true, &text));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            act = Some(Act::Go(spot.clone()));
                        }
                    }
                    for one in &schema.unchecked {
                        said(ui, Role::Label, c.muted, one);
                    }
                });
        });
    act
}

fn check(
    ui: &mut egui::Ui,
    shown: &Shown,
    schema: &Described,
    other: Option<PathBuf>,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        if let Some(path) = other {
            let text = format!("Check {}", name(&path));
            if ui.button(text).clicked() {
                act = Some(Act::Check(path));
            }
        }
        if ui.button("Check File…").clicked() {
            act = Some(Act::CheckFile);
        }
    });
    let Some(asked) = &shown.check else {
        let hint = "Choose a JSON, YAML or TOML file. It is checked again while you write in it or in the schema.";
        said(ui, Role::Label, c.muted, hint);
        return act;
    };
    ui.horizontal(|ui| {
        let file = name(&asked.of);
        said(ui, Role::Heading, c.strong, &file);
        if asked.answer.is_none() {
            ui.spinner();
        }
    });
    match &asked.answer {
        None => act,
        Some(Err(why)) => {
            said(ui, Role::Status, c.warning, why);
            act
        }
        Some(Ok(checked)) => found(ui, checked, schema).or(act),
    }
}

fn judged(ui: &mut egui::Ui, checked: &Checked, schema: &Described) {
    let c = style::colors(ui.ctx());
    let whole = checked.stopped.is_none() && schema.unchecked.is_empty();
    let colour = match (checked.found.is_empty(), whole) {
        (false, _) => c.error,
        (true, false) => c.warning,
        (true, true) => c.success,
    };
    said(ui, Role::Status, colour, &model::judged(checked, schema));
}

fn found(ui: &mut egui::Ui, checked: &Checked, schema: &Described) -> Option<Act> {
    judged(ui, checked, schema);
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt("json-schema-found")
        .auto_shrink(false)
        .show(ui, |ui| {
            for one in &schema.unchecked {
                said(ui, Role::Label, c.muted, one);
            }
            for (i, one) in checked.found.iter().enumerate() {
                ui.add_space(t.spacing.s);
                ui.push_id(i, |ui| {
                    said(ui, Role::Label, c.text, &one.message);
                    ui.horizontal_wrapped(|ui| {
                        let value = model::instance(one);
                        match &one.at {
                            Some(at) => {
                                let text = format!("{value}, line {}", at.position.line + 1);
                                let r = ui.link(text);
                                if r.on_hover_text("Go to the value").clicked() {
                                    act = Some(Act::Go(at.clone()));
                                }
                            }
                            None => said(ui, Role::Label, c.muted, value),
                        }
                        let rule = format!("#{}", one.schema);
                        match &one.rule {
                            Some(at) => {
                                let r = ui.link(format!("{rule} in {}", place(at)));
                                if r.on_hover_text("Go to the rule").clicked() {
                                    act = Some(Act::Go(at.clone()));
                                }
                            }
                            None => said(ui, Role::Label, c.muted, &rule),
                        }
                    });
                });
            }
        });
    act
}

fn samples(
    ui: &mut egui::Ui,
    model: &mut JsonSchemaModel,
    shown: &Shown,
    schema: &Described,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        let many = ui.label("Values");
        let most = ide_core::json_schema::MAX_SAMPLES;
        ui.add(egui::DragValue::new(&mut model.count).range(1..=most))
            .labelled_by(many.id);
        let seed = ui.label("Seed");
        ui.add(egui::DragValue::new(&mut model.seed))
            .labelled_by(seed.id)
            .on_hover_text("The same seed makes the same values");
        if ui.button("Make Samples").clicked() {
            act = Some(Act::Sample);
        }
    });
    let Some(asked) = &shown.sample else {
        let hint = "Made-up data for tests and examples. Each value is checked with the schema after it is made.";
        said(ui, Role::Label, c.muted, hint);
        return act;
    };
    let sample = match &asked.answer {
        None => {
            ui.spinner();
            return act;
        }
        Some(Err(why)) => {
            said(ui, Role::Status, c.warning, why);
            return act;
        }
        Some(Ok(sample)) => sample,
    };
    let fine = sample.wrong == 0 && sample.checked.stopped.is_none() && schema.unchecked.is_empty();
    let colour = if fine { c.success } else { c.warning };
    said(ui, Role::Status, colour, &model::made(sample));
    for note in sample.notes.iter().take(10) {
        said(ui, Role::Label, c.muted, note);
    }
    if ui
        .button("Open as Document")
        .on_hover_text("In a new document that is not saved yet")
        .clicked()
    {
        act = Some(Act::OpenSample);
    }
    egui::ScrollArea::vertical()
        .id_salt("json-schema-sample")
        .auto_shrink(false)
        .show(ui, |ui| {
            for one in sample.checked.found.iter().take(20) {
                let text = format!("{}: {}", model::instance(one), one.message);
                said(ui, Role::Label, c.error, &text);
            }
            // As much as is read here; the document has all of it.
            let lines = sample.text.lines();
            let head: Vec<&str> = lines.take(200).collect();
            let mut text = head.join("\n");
            if sample.text.lines().nth(200).is_some() {
                text.push_str("\n…");
            }
            let text = egui::RichText::new(text).monospace().color(c.text);
            ui.add(egui::Label::new(text).selectable(true).wrap());
        });
    act
}

fn comparison(ui: &mut egui::Ui, model: &mut JsonSchemaModel, shown: &Shown) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("With Last Commit").clicked() {
            act = Some(Act::Compare(Against::Revision("HEAD".into())));
        }
        if ui.button("With File…").clicked() {
            act = Some(Act::CompareFile);
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.revision)
                .hint_text("Branch, tag or commit")
                .desired_width(t.sizes.field_narrow),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Branch, tag or commit"));
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let named = model.revision.trim().to_owned();
        let button = egui::Button::new("With This Revision");
        let pressed = ui.add_enabled(!named.is_empty(), button).clicked();
        if (pressed || entered) && !named.is_empty() {
            act = Some(Act::Compare(Against::Revision(named)));
        }
    });
    let Some(asked) = &shown.compared else {
        let hint = "See what an older version of this schema accepted that this one does not, and the other way round.";
        said(ui, Role::Label, c.muted, hint);
        return act;
    };
    ui.horizontal_wrapped(|ui| {
        let since = format!("Changes since {}", against(&asked.of));
        said(ui, Role::Heading, c.strong, &since);
        ui.checkbox(&mut model.risky_only, "Only what may refuse data");
    });
    let found = match &asked.answer {
        None => {
            ui.spinner();
            return act;
        }
        Some(Err(why)) => {
            said(ui, Role::Status, c.warning, why);
            return act;
        }
        Some(Ok(found)) => found,
    };
    let changes = &found.comparison;
    said(ui, Role::Status, c.text, &model::summary(changes));
    let note = "Each keyword is compared on its own, in this file. What several do together is not worked out.";
    said(ui, Role::Label, c.muted, note);
    egui::ScrollArea::vertical()
        .id_salt("json-schema-changes")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, (change, spot)) in changes.changes.iter().zip(&found.places).enumerate() {
                let risky = matches!(change.effect, Effect::Less | Effect::Unclear);
                if model.risky_only && !risky {
                    continue;
                }
                ui.add_space(t.spacing.s);
                let colour = match change.effect {
                    Effect::Less => c.error,
                    Effect::Unclear => c.warning,
                    Effect::More => c.success,
                    Effect::Note => c.muted,
                };
                ui.push_id(i, |ui| {
                    let text = format!("{}: {}", model::effect(change.effect), change.says);
                    said(ui, Role::Label, colour, &text);
                    let before = if change.gone { " before" } else { "" };
                    let text = format!("#{}{before}", change.pointer);
                    if ui.link(text).on_hover_text(place(spot)).clicked() {
                        act = Some(Act::Go(spot.clone()));
                    }
                });
            }
        });
    act
}

fn files(
    ui: &mut egui::Ui,
    model: &mut JsonSchemaModel,
    bound: &[(String, &'static str)],
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    if bound.is_empty() {
        said(
            ui,
            Role::Status,
            c.muted,
            "No files are checked with this schema yet.",
        );
    } else {
        said(
            ui,
            Role::Label,
            c.strong,
            "Checked with this schema while they are written:",
        );
        for (files, whose) in bound {
            said(ui, Role::Label, c.text, &format!("{files}, from {whose}"));
        }
    }
    ui.horizontal_wrapped(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.files)
                .hint_text("config/*.json")
                .desired_width(style::sizes(ui.ctx()).field_narrow),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Files to check"));
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let button = egui::Button::new("Use for These Files");
        let pressed = ui
            .add_enabled(!model.files.trim().is_empty(), button)
            .on_hover_text("Writes a line into .sorite/schemas.toml, which opens for you to save")
            .clicked();
        if pressed || (entered && !model.files.trim().is_empty()) {
            act = Some(Act::Use);
        }
    });
    act
}
