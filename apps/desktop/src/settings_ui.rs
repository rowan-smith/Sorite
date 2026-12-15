//! The settings dialog (unified UI U16, NF-023) over
//! `ide_workbench::model::settings`: the search field and the categories
//! on the left, the chosen page on the right, Cancel, Apply and OK below.
//!
//! Each field shows its value, where the value comes from, and whether it
//! is previewed or waits for Apply. The Extensions page embeds the same
//! extension settings component as the Extensions tool window (ADR 0074).

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_workbench::model::settings::{Category, Field, Set, Settings, Value};

use super::AxiomApp;
use crate::{components, style};

/// What the dialog's controls asked for this frame.
enum Act {
    Query(String),
    Select(Category),
    Step(bool),
    Set(&'static str, Set),
    RestoreDefaults,
    OpenExtension(String),
    ExtensionList,
    Apply,
    Ok,
    Cancel,
}

impl AxiomApp {
    /// Open the settings dialog on `category` (or the first one).
    pub(super) fn open_settings(&mut self, category: Option<Category>) {
        self.dialog = Some(super::Dialog::Settings(Box::new(Settings::open(
            &self.ide, category,
        ))));
    }

    /// The extensions changed: the open dialog lists them again.
    pub(super) fn settings_extensions_changed(&mut self) {
        if let Some(super::Dialog::Settings(s)) = &mut self.dialog {
            s.read_extensions(&self.ide);
        }
    }

    /// Draw the settings dialog; false once it closed.
    pub(super) fn settings_dialog(&mut self, ctx: &egui::Context, s: &mut Settings) -> bool {
        let sizes = style::sizes(ctx);
        let spacing = style::spacing(ctx);
        let acts = std::cell::RefCell::new(Vec::<Act>::new());
        let categories = s.categories(&self.ide);
        let page = s.page(&self.ide);
        let changed = s.changed();
        let height = sizes.list_max + sizes.list_short;
        let response = components::dialog(
            ctx,
            egui::Id::unique("settings-dialog"),
            "Settings",
            |ui| {
                ui.set_width(sizes.dialog_wide + sizes.field_narrow);
                let acts = &mut acts.borrow_mut();
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(sizes.field_narrow);
                        category_list(ui, s, &categories, acts);
                    });
                    let (line, _) =
                        ui.allocate_exact_size(egui::vec2(spacing.m, height), Sense::hover());
                    ui.painter().vline(
                        line.center().x,
                        line.y_range(),
                        egui::Stroke::new(
                            style::tokens(ui.ctx()).shape.border,
                            style::colors(ui.ctx()).border,
                        ),
                    );
                    ui.vertical(|ui| {
                        ui.set_height(height);
                        if s.category == Category::Extensions
                            && s.pane.settings_extension().is_some()
                        {
                            self.embedded_extension_settings(ui, s, acts);
                            return;
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("settings-page")
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| page_body(ui, s, &page, acts));
                    });
                });
            },
            |ui| footer(ui, changed, &mut acts.borrow_mut()),
        );
        let mut acts = acts.into_inner();
        if response.escape {
            acts.push(Act::Cancel);
        }
        let mut open = true;
        for act in acts {
            match act {
                Act::Query(q) => s.set_query(&self.ide, &q),
                Act::Select(c) => s.select(c),
                Act::Step(down) => s.step(&self.ide, down),
                Act::Set(id, value) => s.set(&mut self.ide, id, value),
                Act::RestoreDefaults => s.restore_defaults(&mut self.ide),
                Act::OpenExtension(id) => {
                    s.category = Category::Extensions;
                    s.pane.open_settings(&self.ide, &id);
                }
                Act::ExtensionList => s.pane.back_to(0),
                Act::Apply => {
                    s.apply(&mut self.ide);
                }
                Act::Ok => {
                    if s.apply(&mut self.ide) {
                        open = false;
                    }
                }
                Act::Cancel => {
                    s.cancel(&mut self.ide);
                    open = false;
                }
            }
        }
        open
    }

    /// One extension's settings inside the dialog: the tool window's
    /// component, given the dialog's own pane for the duration of the call
    /// (the tool window is not drawn meanwhile: the dialog is modal).
    fn embedded_extension_settings(
        &mut self,
        ui: &mut egui::Ui,
        s: &mut Settings,
        acts: &mut Vec<Act>,
    ) {
        let name = s
            .pane
            .settings_extension()
            .and_then(|id| s.extensions.iter().find(|e| e.id == id))
            .map_or_else(String::new, |e| e.name.clone());
        ui.horizontal(|ui| {
            let back = ui.link("Extensions");
            back.widget_info(|| WidgetInfo::labeled(Role::Link, true, "Back to Extensions"));
            if back.clicked() {
                acts.push(Act::ExtensionList);
            }
            ui.weak("›");
            ui.label(&name);
        });
        std::mem::swap(&mut self.extensions, &mut s.pane);
        ui.push_id("settings-extension", |ui| self.extension_settings_page(ui));
        std::mem::swap(&mut self.extensions, &mut s.pane);
    }
}

/// The search field and the categories that have something to show.
fn category_list(ui: &mut egui::Ui, s: &Settings, categories: &[Category], acts: &mut Vec<Act>) {
    let mut query = s.query.clone();
    let search = ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text("Search settings")
            .desired_width(ui.available_width()),
    );
    search.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search settings"));
    if search.changed() {
        acts.push(Act::Query(query));
    }
    // Up and Down move through the categories from the search field.
    if search.has_focus() {
        let (up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if up || down {
            acts.push(Act::Step(down));
        }
    }
    ui.add_space(style::spacing(ui.ctx()).s);
    if categories.is_empty() {
        ui.weak("No settings match.");
    }
    for c in categories {
        let r = ui.add(
            egui::Button::selectable(s.category == *c, c.title())
                .min_size(egui::vec2(ui.available_width(), 0.0)),
        );
        let name = c.title();
        let selected = s.category == *c;
        r.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, name));
        if r.clicked() {
            acts.push(Act::Select(*c));
        }
    }
}

/// The page of the selected category.
fn page_body(ui: &mut egui::Ui, s: &Settings, page: &[Field], acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let heading = ui.heading(s.category.title());
    let title = s.category.title();
    heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    for e in &s.errors {
        ui.colored_label(c.error, e);
    }
    if s.category == Category::Appearance {
        ui.weak("Changes here are shown at once; Cancel puts the previous look back.");
    }
    ui.add_space(t.spacing.s);
    for field in page {
        field_row(ui, field, acts);
        ui.add_space(t.spacing.m);
    }
    match s.category {
        Category::Appearance => appearance_extras(ui, s, acts),
        Category::Extensions => extension_list(ui, s, acts),
        Category::Experiments => planned_list(ui, s),
        _ => {}
    }
    if page.iter().any(|f| f.origin != "Default") {
        ui.add_space(t.spacing.m);
        if ui.button("Restore Defaults").clicked() {
            acts.push(Act::RestoreDefaults);
        }
    }
}

/// One setting: its title, its control, what it does and where its value
/// comes from.
fn field_row(ui: &mut egui::Ui, field: &Field, acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    match &field.value {
        Value::Toggle(on) => {
            let mut on = *on;
            let r = ui.checkbox(&mut on, field.title);
            if r.changed() {
                acts.push(Act::Set(field.id, Set::Toggle(on)));
            }
        }
        Value::Choice { selected, options } => {
            ui.horizontal(|ui| {
                ui.label(field.title);
                let shown = options
                    .iter()
                    .find(|(v, _)| v == selected)
                    .map_or(selected.as_str(), |(_, l)| l.as_str());
                let combo = egui::ComboBox::from_id_salt(field.id)
                    .selected_text(shown)
                    .width(t.sizes.field)
                    .show_ui(ui, |ui| {
                        for (value, label) in options {
                            if ui.selectable_label(value == selected, label).clicked()
                                && value != selected
                            {
                                acts.push(Act::Set(field.id, Set::Choice(value.clone())));
                            }
                        }
                    });
                let name = format!("{}: {shown}", field.title);
                combo
                    .response
                    .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
            });
        }
    }
    ui.weak(&field.description);
    let mut state = format!("Set by: {}", field.origin);
    if field.changed {
        state.push_str(if field.live {
            " · previewing"
        } else {
            " · not applied yet"
        });
    }
    if field.restart {
        state.push_str(" · takes effect after a restart");
    }
    ui.small(state);
}

/// Appearance: where the rainbow colours are edited.
fn appearance_extras(ui: &mut egui::Ui, s: &Settings, acts: &mut Vec<Act>) {
    let rainbow: Vec<_> = s
        .extensions
        .iter()
        .filter(|e| e.id.starts_with("sorite.rainbow"))
        .collect();
    if rainbow.is_empty() {
        return;
    }
    ui.strong("Rainbow colours");
    ui.weak(
        "The colour sequences of the rainbow extensions, with their contrast checks and preview.",
    );
    for e in rainbow {
        let label = format!("{} Colours…", e.name);
        if ui.button(&label).clicked() {
            acts.push(Act::OpenExtension(e.id.clone()));
        }
    }
}

/// Extensions: every extension with settings.
fn extension_list(ui: &mut egui::Ui, s: &Settings, acts: &mut Vec<Act>) {
    let list = s.matching_extensions();
    if list.is_empty() {
        ui.weak("No installed extension has settings.");
        return;
    }
    ui.weak("Extension settings are saved as you change them.");
    for e in list {
        ui.horizontal(|ui| {
            let r = ui.link(&e.name);
            let name = format!("{} settings", e.name);
            r.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
            if r.clicked() {
                acts.push(Act::OpenExtension(e.id.clone()));
            }
            if !e.enabled {
                ui.weak("disabled");
            }
        });
    }
}

/// Experiments: planned features, shown as not available yet.
fn planned_list(ui: &mut egui::Ui, s: &Settings) {
    let planned = s.matching_planned();
    if planned.is_empty() {
        return;
    }
    ui.strong("Planned, not available yet");
    for p in planned {
        ui.horizontal_wrapped(|ui| {
            ui.label(&p.name);
            ui.weak(format!("· {} · {}", p.missing, p.package));
        });
    }
}

/// Cancel, Apply and OK (right to left: OK is the last).
fn footer(ui: &mut egui::Ui, changed: bool, acts: &mut Vec<Act>) {
    if ui.button("Cancel").clicked() {
        acts.push(Act::Cancel);
    }
    if ui
        .add_enabled(changed, egui::Button::new("Apply"))
        .clicked()
    {
        acts.push(Act::Apply);
    }
    if ui.button("OK").clicked() {
        acts.push(Act::Ok);
    }
}
