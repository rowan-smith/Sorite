//! The settings dialog (unified UI U16, NF-023) over
//! `ide_workbench::model::settings`: the search field and the categories
//! on the left, the chosen page on the right, Cancel, Apply and OK below.
//!
//! Each field shows its value, where the value comes from, and whether it
//! is previewed or waits for Apply. The Extensions page embeds the same
//! extension settings component as the Extensions tool window (ADR 0074).

use eframe::egui::{self, Role, Sense, WidgetInfo};
use std::path::PathBuf;
use std::sync::Arc;

use ide_core::toolchains::model::Snapshot;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::run_configs::EnvRow;
use ide_workbench::model::settings::{self as model, Category, Field, Set, Settings, Value};
use ide_workbench::model::toolchains::{self as tc, Offer, State};

use super::{SoriteApp, ai_keys_ui};
use crate::icons;
use crate::{components, style};

/// What the dialog's controls asked for this frame.
pub(super) enum Act {
    Query(String),
    Select(Category),
    Step(bool),
    Set(&'static str, Set),
    RestoreDefaults,
    OpenExtension(String),
    ExtensionList,
    Rediscover,
    Install(String, String),
    Remember(bool),
    ConfirmInstall,
    KeepWithout,
    Remove(PathBuf),
    Repair(PathBuf),
    ClearDownloads,
    ConfirmRemove,
    KeepInstalled,
    OverrideTool(String),
    PickOverride(String),
    CancelJob(u64),
    Choose(String, String, String),
    ClearOverride(String),
    EditEnv(String),
    EnvRows(Vec<EnvRow>),
    SaveEnv,
    LeaveEnv,
    Scope(ide_core::settings_catalogue::SettingScope),
    Command(String),
    OpenFile(PathBuf),
    Key(ai_keys_ui::KeyAct),
    ReclaimIndex,
    RemoveOtherTextIndexes,
    Apply,
    Ok,
    Cancel,
}

impl SoriteApp {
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
        if s.category == Category::Appearance && s.installed_fonts.is_empty() {
            s.installed_fonts = self
                .font_list
                .get(ctx)
                .iter()
                .map(|f| (f.name.clone(), f.fixed_width))
                .collect();
        }
        let categories = s.categories(&self.ide);
        let page = s.page(&self.ide);
        // The development environment pages read the core only while
        // they show, and again only when its versions move.
        let env = if matches!(s.category, Category::Languages | Category::Build) {
            s.toolchains.refresh(&mut self.ide);
            Some(Env {
                snapshot: self.ide.toolchains(),
                overrides: self.ide.tool_overrides(),
                discovering: self.ide.toolchains_discovering(),
                known_tools: if s.category == Category::Languages {
                    self.ide.known_tools()
                } else {
                    Vec::new()
                },
                associations: if s.category == Category::Languages {
                    model::associations(self.ide.settings())
                } else {
                    Vec::new()
                },
            })
        } else {
            None
        };
        // Measured once when the page opens, and by the core after a change.
        let space = (s.category == Category::Performance).then(|| {
            if self.ide.index_usage().is_none() {
                self.ide.request_index_usage();
            }
            model::index_space(&self.ide)
        });
        let (keys, key_problem) = if s.category == Category::Ai {
            (self.ide.ai_keys(), self.ide.credential_status().problem)
        } else {
            (Vec::new(), None)
        };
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
                            .show(ui, |ui| {
                                page_body(ui, s, &page, env.as_ref(), acts);
                                if let Some(space) = &space {
                                    index_space(ui, space.as_ref(), acts);
                                }
                                let (typed, problem) = (&mut self.ai_key, key_problem.as_deref());
                                ai_keys_ui::section(ui, &keys, problem, typed, acts);
                            });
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
                Act::Select(c) => {
                    if c == Category::Performance {
                        self.ide.request_index_usage();
                    }
                    s.select(c);
                }
                Act::Step(down) => s.step(&self.ide, down),
                Act::Set(id, value) => s.set(&mut self.ide, id, value),
                Act::RestoreDefaults => s.restore_defaults(&mut self.ide),
                Act::OpenExtension(id) => {
                    s.category = Category::Extensions;
                    s.pane.open_settings(&self.ide, &id);
                }
                Act::ExtensionList => s.pane.back_to(0),
                Act::Rediscover => s.toolchains.rediscover(&mut self.ide),
                Act::Install(tool, version) => s.toolchains.install(&mut self.ide, &tool, &version),
                Act::Remember(on) => {
                    if let Some(c) = &mut s.toolchains.confirm {
                        c.remember = on;
                    }
                }
                Act::ConfirmInstall => s.toolchains.confirmed(&mut self.ide),
                Act::KeepWithout => s.toolchains.confirm = None,
                Act::Remove(dir) => s.toolchains.ask_remove(&dir),
                Act::Repair(dir) => s.toolchains.repair(&mut self.ide, &dir),
                Act::ClearDownloads => s.toolchains.clear_downloads(&mut self.ide),
                Act::ConfirmRemove => s.toolchains.confirm_remove(&mut self.ide),
                Act::KeepInstalled => s.toolchains.removing = None,
                Act::OverrideTool(tool) => s.toolchains.override_tool = tool,
                Act::PickOverride(tool) => {
                    // The platform's file chooser (as the WebView host's).
                    if let Some(file) = rfd::FileDialog::new()
                        .set_title(format!("Choose {tool}"))
                        .pick_file()
                    {
                        s.toolchains.set_override(&mut self.ide, &tool, &file);
                    }
                }
                Act::CancelJob(id) => self.ide.toolchain_cancel(id),
                Act::Choose(project, tool, exe) => {
                    s.toolchains.select(&mut self.ide, &project, &tool, &exe)
                }
                Act::ClearOverride(tool) => s.toolchains.clear_override(&mut self.ide, &tool),
                Act::EditEnv(project) => s.toolchains.edit_env(&self.ide, &project),
                Act::EnvRows(rows) => {
                    if let Some(edit) = &mut s.toolchains.env_edit {
                        edit.rows = rows;
                    }
                }
                Act::SaveEnv => s.toolchains.save_env(&mut self.ide),
                Act::LeaveEnv => s.toolchains.env_edit = None,
                Act::Key(act) => {
                    s.errors.clear();
                    s.errors.extend(self.ai_key.act(&mut self.ide, act).err());
                }
                Act::ReclaimIndex => {
                    s.errors.clear();
                    s.errors.extend(self.ide.reclaim_index_space().err());
                }
                Act::RemoveOtherTextIndexes => {
                    s.errors.clear();
                    s.errors
                        .extend(self.ide.remove_text_indexes_elsewhere().err());
                }
                Act::Scope(scope) => s.set_scope(&self.ide, scope),
                Act::Command(id) => {
                    // Leave the dialog for the command's own place.
                    s.cancel(&mut self.ide);
                    open = false;
                    let ctx = ctx.clone();
                    self.run_command(&id, &ctx);
                }
                Act::OpenFile(path) => {
                    s.cancel(&mut self.ide);
                    open = false;
                    self.open_file(&path);
                }
                Act::Apply => {
                    s.apply(&mut self.ide);
                    s.toolchains.save_env(&mut self.ide);
                }
                // Variables still being edited are kept as well; when
                // they cannot be, the dialog stays and says why.
                Act::Ok => {
                    s.toolchains.save_env(&mut self.ide);
                    if s.apply(&mut self.ide) && s.toolchains.env_edit.is_none() {
                        open = false;
                    }
                }
                Act::Cancel => {
                    s.cancel(&mut self.ide);
                    open = false;
                }
            }
        }
        if !open {
            self.ai_key = Default::default();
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

/// What the development environment pages read from the core.
struct Env {
    snapshot: Option<Arc<Snapshot>>,
    overrides: Vec<(String, PathBuf, bool)>,
    discovering: bool,
    /// Tools an override may name, with their ecosystem (Languages page).
    known_tools: Vec<(String, String)>,
    /// Language and schema associations (Languages page only).
    associations: Vec<model::Association>,
}

/// The page of the selected category.
fn page_body(
    ui: &mut egui::Ui,
    s: &Settings,
    page: &[Field],
    env: Option<&Env>,
    acts: &mut Vec<Act>,
) {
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
    let languages = s.category == Category::Languages;
    if languages || page.iter().any(|f| f.scoped) {
        scope_selector(ui, s, acts);
    }
    if languages && s.scope == ide_core::settings_catalogue::SettingScope::Application {
        ui.weak(
            "Choose a language in Scope to set who answers for it: a language server or Sorite.",
        );
    }
    ui.add_space(t.spacing.s);
    // First: a notice about missing tools leads here.
    if s.category == Category::Build && env.is_some() {
        // In one scope: what is below keeps its ids when lines are added.
        ui.push_id("folder-needs", |ui| setup_summary(ui, &s.toolchains, acts));
    }
    for field in page {
        field_row(ui, field, acts);
        ui.add_space(t.spacing.m);
    }
    // A search that only found settings of the page shows only those.
    let env = env.filter(|_| s.section_matches(s.category));
    match s.category {
        Category::Appearance => appearance_extras(ui, s, acts),
        Category::Extensions => extension_list(ui, s, acts),
        Category::Experiments => planned_list(ui, s),
        Category::Languages => {
            if let Some(env) = env {
                toolchains_page(ui, &s.toolchains, env, acts);
            }
        }
        Category::Build => {
            if let Some(env) = env {
                requirements_page(ui, &s.toolchains, env, acts);
            }
        }
        _ => {}
    }
    if page.iter().any(|f| f.origin != "Default") {
        ui.add_space(t.spacing.m);
        if ui.button("Restore Defaults").clicked() {
            acts.push(Act::RestoreDefaults);
        }
    }
}

/// What the indexes take on disk, and what can be given back.
fn index_space(ui: &mut egui::Ui, space: Option<&model::IndexSpace>, acts: &mut Vec<Act>) {
    subheading(ui, "Index space on disk");
    let Some(space) = space else {
        ui.weak("Measuring…");
        return;
    };
    for line in &space.lines {
        ui.label(line);
    }
    ui.weak("Indexes are kept in Sorite's cache folder, never in your folders.");
    ui.horizontal_wrapped(|ui| {
        let reclaim = egui::Button::new("Give Back Unused Space");
        if ui.add_enabled(space.unused, reclaim).clicked() {
            acts.push(Act::ReclaimIndex);
        }
        let others = egui::Button::new("Remove Other Workspaces' Text Indexes");
        if ui.add_enabled(space.elsewhere, others).clicked() {
            acts.push(Act::RemoveOtherTextIndexes);
        }
    });
    if space.elsewhere {
        ui.weak(
            "A removed text index is built again when its workspace opens, unless it is off there.",
        );
    }
}

/// One setting: its title, its control, what it does and where its value
/// comes from.
pub(super) fn field_row(ui: &mut egui::Ui, field: &Field, acts: &mut Vec<Act>) {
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
        Value::Number {
            value,
            min,
            max,
            integer,
        } => {
            ui.horizontal(|ui| {
                ui.label(field.title);
                let mut v = *value;
                let mut drag = egui::DragValue::new(&mut v);
                drag = drag.range(min.unwrap_or(f64::MIN)..=max.unwrap_or(f64::MAX));
                if *integer {
                    drag = drag.fixed_decimals(0).speed(1);
                }
                let r = ui.add(drag);
                let name = field.title;
                r.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, name));
                if r.changed() {
                    acts.push(Act::Set(field.id, Set::number(v, *integer)));
                }
            });
        }
        Value::Text { text, max_len } => {
            let mut text = text.clone();
            text_line(ui, field.title, &mut text, *max_len, |t| {
                acts.push(Act::Set(field.id, Set::text(&t)));
            });
        }
        Value::Colour(text) => {
            let mut text = text.clone();
            text_line(ui, field.title, &mut text, 9, |t| {
                acts.push(Act::Set(field.id, Set::text(&t)));
            });
        }
        Value::List(items) => {
            let mut text = items.join(", ");
            text_line(ui, field.title, &mut text, model::MAX_LIST_TEXT, |t| {
                acts.push(Act::Set(field.id, Set::list(&t)));
            });
        }
        Value::ReadOnly {
            text,
            reason,
            command,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.label(field.title);
                ui.label(if text.is_empty() { "(none)" } else { text });
            });
            ui.weak(*reason);
            if let Some(command) = command {
                let r = ui.button("Change…");
                let name = format!("Change {}", field.title);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    acts.push(Act::Command(command.to_string()));
                }
            }
        }
    }
    // Settings only languages have show once a language is chosen.
    if field.scoped && !field.id.starts_with("language.") {
        ui.weak("Can be set for one language: choose it in Scope above.");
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

fn subheading(ui: &mut egui::Ui, text: &str) {
    let r = ui.strong(text);
    let name = text.to_owned();
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &name));
}

fn error_line(ui: &mut egui::Ui, toolchains: &tc::Toolchains) {
    if let Some(e) = &toolchains.error {
        ui.colored_label(style::colors(ui.ctx()).error, e);
    }
}

/// Set an override: choose a tool Sorite knows, then its executable.
fn override_picker(ui: &mut egui::Ui, t: &tc::Toolchains, env: &Env, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        let current = if t.override_tool.is_empty() {
            "Choose a tool".to_owned()
        } else {
            t.override_tool.clone()
        };
        let combo = egui::ComboBox::from_id_salt("override-tool")
            .selected_text(&current)
            .show_ui(ui, |ui| {
                for (tool, ecosystem) in &env.known_tools {
                    let label = format!("{tool} ({ecosystem})");
                    if ui
                        .selectable_label(*tool == t.override_tool, label)
                        .clicked()
                    {
                        acts.push(Act::OverrideTool(tool.clone()));
                    }
                }
            });
        let name = format!("Override tool: {current}");
        combo
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
        let pick = ui.add_enabled(
            !t.override_tool.is_empty(),
            egui::Button::new("Choose Executable…"),
        );
        if pick.clicked() {
            acts.push(Act::PickOverride(t.override_tool.clone()));
        }
    });
}

/// Explicit language and schema associations, read-only: they are edited
/// in the settings file until the core can write one entry of a map.
fn associations(ui: &mut egui::Ui, env: &Env, acts: &mut Vec<Act>) {
    ui.add_space(style::spacing(ui.ctx()).m);
    subheading(ui, "File associations");
    ui.push_id("associations", |ui| {
        if env.associations.is_empty() {
            ui.weak("No explicit associations: files are recognised by name and content.");
        }
        for a in &env.associations {
            ui.horizontal_wrapped(|ui| {
                ui.label(&a.pattern);
                ui.weak(match a.kind {
                    model::AssociationKind::Language => "language",
                    model::AssociationKind::Schema => "schema",
                });
                ui.label(&a.target);
            });
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Edited under [files] and [schemas] in the settings file.");
        if ui.button("Open Settings File").clicked() {
            acts.push(Act::Command("app.openSettings".into()));
        }
    });
}

/// Languages and Frameworks: installations, overrides and Sorite's
/// managed installations.
fn toolchains_page(ui: &mut egui::Ui, t: &tc::Toolchains, env: &Env, acts: &mut Vec<Act>) {
    let sp = style::spacing(ui.ctx());
    let c = style::colors(ui.ctx());
    subheading(ui, model::section(Category::Languages).map_or("", |s| s.0));
    // Every list whose length changes while the page shows (discovery
    // finishing, an override set, an error) is drawn in its own id scope:
    // egui numbers unnamed widgets in order, so a row more above a button
    // would renumber it, and an accessibility action sent to the button a
    // frame earlier would reach no widget (macOS CI 51108946213).
    ui.push_id("toolchains-error", |ui| error_line(ui, t));
    ui.horizontal(|ui| {
        if ui.button("Rediscover").clicked() {
            acts.push(Act::Rediscover);
        }
        if env.discovering {
            ui.weak("Looking for installations…");
        }
    });
    ui.push_id("toolchains-installations", |ui| match &env.snapshot {
        None => {
            ui.weak("Discovery has not run yet.");
        }
        Some(snap) => {
            if snap.installations.is_empty() {
                ui.weak("No installations found.");
            }
            for (ecosystem, list) in tc::by_ecosystem(&snap.installations) {
                ui.label(egui::RichText::new(ecosystem).strong());
                for i in list {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tc::installation_text(i));
                        ui.weak(i.executable.display().to_string());
                        if let Some(note) = tc::health_note(&i.health) {
                            ui.colored_label(c.warning, note);
                        }
                        if let Some((note, advice)) = tc::components_note(i) {
                            ui.weak(note).on_hover_text(advice);
                        }
                    });
                }
            }
            if snap.truncated {
                ui.weak("More installations were found than are listed.");
            }
        }
    });
    ui.add_space(sp.m);
    subheading(ui, "Overrides");
    override_picker(ui, t, env, acts);
    ui.push_id("toolchains-overrides", |ui| {
        overrides(ui, env, acts);
    });
    associations(ui, env, acts);
    managed_section(ui, t, acts);
}

/// The toolchain overrides, each with its origin.
fn overrides(ui: &mut egui::Ui, env: &Env, acts: &mut Vec<Act>) {
    for (tool, path, from_view) in &env.overrides {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{tool} = {}", path.display()));
            if *from_view {
                let r = ui.button("Clear");
                let name = format!("Clear the {tool} override");
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    acts.push(Act::ClearOverride(tool.clone()));
                }
            } else {
                ui.weak("set in settings.toml");
            }
        });
    }
}

/// The installations Sorite manages, and their jobs.
fn managed_section(ui: &mut egui::Ui, t: &tc::Toolchains, acts: &mut Vec<Act>) {
    let sp = style::spacing(ui.ctx());
    let Some(m) = &t.managed else {
        return;
    };
    ui.add_space(sp.m);
    subheading(ui, "Installed by Sorite");
    if m.installed.is_empty() {
        ui.weak("Nothing yet.");
    } else {
        ui.weak(format!("In {}", m.root.display()));
    }
    for (dir, man) in &m.installed {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} {}", man.tool, man.version));
            ui.weak(format!("from {}, {}", man.source, tc::mb(man.bytes)));
            let r = ui.button("Repair…");
            let name = format!("Repair {} {}", man.tool, man.version);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if r.clicked() {
                acts.push(Act::Repair(dir.clone()));
            }
            let r = ui.button("Remove");
            let name = format!("Remove {} {}", man.tool, man.version);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if r.clicked() {
                acts.push(Act::Remove(dir.clone()));
            }
        });
        if let Some((_, why)) = m.kept.iter().find(|(d, _)| d == dir) {
            ui.weak(format!("Still in {}: {why}.", dir.display()));
        }
    }
    if let Some(text) = tc::downloads_text(m) {
        ui.horizontal_wrapped(|ui| {
            ui.weak(text);
            if ui.button("Delete Downloads").clicked() {
                acts.push(Act::ClearDownloads);
            }
        });
    }
    if let Some(dir) = &t.removing {
        ui.add_space(sp.s);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(tc::remove_text(dir));
            ui.horizontal(|ui| {
                // Cancel first: the safe answer is the first one reached.
                if ui.button("Cancel").clicked() {
                    acts.push(Act::KeepInstalled);
                }
                if ui.button("Remove").clicked() {
                    acts.push(Act::ConfirmRemove);
                }
            });
        });
    }
    installing(ui, t, acts);
    ui.add_space(sp.m);
    subheading(ui, "Available to install");
    for tool in &m.catalogue {
        ui.horizontal_wrapped(|ui| {
            ui.label(&tool.tool);
            offered(ui, &tool.tool, tc::offer_for(tool, &m.enabled), acts);
        });
    }
}

/// Installations under way, and the question before one starts.
fn installing(ui: &mut egui::Ui, t: &tc::Toolchains, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    for job in t.managed.iter().flat_map(|m| &m.jobs) {
        ui.horizontal_wrapped(|ui| {
            match &job.result {
                Some(Err(_)) => ui.colored_label(c.error, tc::job_text(job)),
                _ => ui.label(tc::job_text(job)),
            };
            if job.result.is_none() {
                let r = ui.button("Cancel Download");
                let name = format!("Cancel {}", tc::job_text(job));
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    acts.push(Act::CancelJob(job.id));
                }
            }
        });
    }
    if let Some(confirm) = &t.confirm {
        ui.add_space(sp.s);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            for line in confirm.lines() {
                ui.label(line);
            }
            let mut remember = confirm.remember;
            if ui
                .checkbox(&mut remember, "Don't ask again for this source")
                .changed()
            {
                acts.push(Act::Remember(remember));
            }
            ui.horizontal(|ui| {
                if ui.button("Download and Install").clicked() {
                    acts.push(Act::ConfirmInstall);
                }
                if ui.button("Don't Install").clicked() {
                    acts.push(Act::KeepWithout);
                }
            });
        });
    }
}

/// What Sorite can do about a tool, as a button, a link or a sentence.
fn offered(ui: &mut egui::Ui, tool: &str, offer: Offer, acts: &mut Vec<Act>) {
    match offer {
        Offer::Install { version } => {
            let r = ui.button(format!("Install {version}…"));
            let name = format!("Install {tool} {version}");
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if r.clicked() {
                acts.push(Act::Install(tool.to_owned(), version));
            }
        }
        Offer::SourceOff { source } => {
            ui.weak(format!(
                "Sorite can download it once its source {source} is on ([toolchains] sources in settings.toml)."
            ));
        }
        Offer::Guided { url } => {
            ui.hyperlink_to("Vendor's installer", url);
        }
        Offer::DiscoverOnly => {
            ui.weak("Found when installed; Sorite does not download it.");
        }
    }
}

/// What the open folder needs, one line for each tool.
fn setup_summary(ui: &mut egui::Ui, t: &tc::Toolchains, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let sp = style::spacing(ui.ctx());
    // Beside the heading: a line of its own would move the buttons below
    // it away from the pointer each time files are read again.
    ui.horizontal(|ui| {
        subheading(ui, "What this folder needs");
        if t.requirements.reading {
            ui.weak("Reading project files…");
        }
    });
    error_line(ui, t);
    for language in &t.setup.languages {
        ui.add_space(sp.s);
        let projects = match language.projects {
            1 => "1 project".to_owned(),
            n => format!("{n} projects"),
        };
        ui.label(egui::RichText::new(format!("{} · {projects}", language.name)).strong());
        for line in tc::need_lines(language, &t.roots, t.managed.as_ref()) {
            ui.horizontal_wrapped(|ui| {
                let (icon, color) = match line.state {
                    State::Ready => (Icon::Check, c.success),
                    _ => (Icon::Alert, c.warning),
                };
                let side = ui.text_style_height(&egui::TextStyle::Body);
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
                icons::paint(ui.painter(), rect, icon, color);
                ui.label(&line.title);
                match line.state {
                    State::Ready => ui.weak(&line.text),
                    _ => ui.colored_label(c.warning, &line.text),
                };
                if let Some((tool, offer)) = line.offer {
                    offered(ui, &tool, offer, acts);
                }
            });
        }
    }
    for (path, note) in &t.setup.notes {
        ui.weak(format!("{}: {note}", path.display()));
    }
    for container in &t.setup.containers {
        ui.add_space(sp.s);
        dev_container(ui, container, &t.roots, acts);
    }
    installing(ui, t, acts);
    ui.add_space(sp.m);
}

/// A development container the folder defines: what building and starting
/// it would do.
fn dev_container(ui: &mut egui::Ui, d: &tc::DevContainer, roots: &[PathBuf], acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(format!("Development container · {}", d.name)).strong());
        let r = ui.button("Open Definition");
        let name = format!("Open the definition of {}", d.name);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        if r.clicked() {
            acts.push(Act::OpenFile(d.path.clone()));
        }
    });
    let place = tc::place(&d.path, roots);
    ui.weak(match d.made_from.is_empty() {
        true => place,
        false => format!("{place}, made from {}", d.made_from),
    });
    if let Some(problem) = &d.problem {
        ui.colored_label(c.warning, problem);
    }
    for caution in &d.cautions {
        ui.colored_label(c.warning, caution);
    }
    for (title, lines) in &d.facts {
        ui.label(format!("{title}: {}", lines.join(", ")));
    }
    ui.weak("Sorite reads the definition only. It can't build or start the container yet.");
}

/// Build, Execution and Deployment: what each project needs and what
/// was chosen for it.
fn requirements_page(ui: &mut egui::Ui, t: &tc::Toolchains, env: &Env, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let sizes = style::sizes(ui.ctx());
    let view = &t.requirements;
    subheading(ui, model::section(Category::Build).map_or("", |s| s.0));
    if view.projects.is_empty() && !view.reading {
        ui.weak("No projects found.");
    }
    let installations = env
        .snapshot
        .as_ref()
        .map_or(&[][..], |s| s.installations.as_slice());
    for project in &view.projects {
        ui.add_space(style::spacing(ui.ctx()).s);
        ui.label(
            egui::RichText::new(format!("{} · {}", project.language, project.root.display()))
                .strong(),
        );
        if project.resolutions.is_empty() && project.file_problems.is_empty() {
            ui.weak("Its files name no tools or versions: the preferred installations are used.");
        }
        for r in &project.resolutions {
            let (state, text) = tc::requirement_state(r);
            let tool = &r.requirement.tool;
            ui.horizontal_wrapped(|ui| {
                // Runtimes installed side by side are listed once each.
                let wanted = r.requirement.constraint.describe();
                ui.label(format!("{tool} {wanted}"));
                let choices = tc::choices(r, installations);
                let selected = r
                    .chosen()
                    .filter(|_| state != State::Ambiguous)
                    .map(|i| i.executable.display().to_string())
                    .unwrap_or_default();
                let shown = choices
                    .iter()
                    .find(|(v, _)| *v == selected)
                    .map_or("Automatic", |(_, l)| l.as_str())
                    .to_owned();
                let combo = egui::ComboBox::from_id_salt(("tool", &project.project, tool, &wanted))
                    .selected_text(&shown)
                    .width(sizes.field_wide)
                    .show_ui(ui, |ui| {
                        for (value, label) in &choices {
                            if ui.selectable_label(*value == selected, label).clicked() {
                                acts.push(Act::Choose(
                                    project.project.clone(),
                                    tool.clone(),
                                    value.clone(),
                                ));
                            }
                        }
                    });
                let name = format!("{tool} for {}: {shown}", project.root.display());
                combo
                    .response
                    .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
            });
            match state {
                State::Ready => ui.weak(text),
                _ => ui.colored_label(c.warning, text),
            };
        }
        for (file, message) in &project.file_problems {
            ui.colored_label(c.warning, format!("{}: {message}", file.display()));
        }
        project_environment(ui, t, &project.project, &project.root, acts);
    }
}

/// The environment what is started for one project gets, and the
/// person's variables in it.
fn project_environment(
    ui: &mut egui::Ui,
    t: &tc::Toolchains,
    project: &str,
    root: &std::path::Path,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    if let Some(edit) = t.env_edit.as_ref().filter(|e| e.project == project) {
        let mut rows = edit.rows.clone();
        super::run_configs_ui::environment(ui, &mut rows, &edit.stored);
        if rows != edit.rows {
            acts.push(Act::EnvRows(rows));
        }
        if let Some(e) = &edit.error {
            ui.colored_label(c.error, e);
        }
        ui.weak(
            "For builds, tests, runs and debugging of this project. A run configuration's own \
             variables win. Kept on this computer; secrets in its credential store.",
        );
        ui.horizontal(|ui| {
            if ui.button("Save Variables").clicked() {
                acts.push(Act::SaveEnv);
            }
            if ui.button("Leave Unchanged").clicked() {
                acts.push(Act::LeaveEnv);
            }
        });
        return;
    }
    for v in t.environments.get(project).into_iter().flatten() {
        let text = tc::variable_text(v);
        if v.missing {
            ui.colored_label(c.warning, text);
        } else {
            ui.weak(text);
        }
    }
    let edit = ui.button("Edit Variables…");
    let name = format!("Edit variables of {}", root.display());
    edit.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if edit.clicked() {
        acts.push(Act::EditEnv(project.to_owned()));
    }
}

/// A one-line text field with its label; `changed` gets the new text.
fn text_line(
    ui: &mut egui::Ui,
    title: &str,
    text: &mut String,
    max_len: usize,
    changed: impl FnOnce(String),
) {
    ui.horizontal(|ui| {
        ui.label(title);
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .id_salt(title)
                .char_limit(max_len)
                .desired_width(style::sizes(ui.ctx()).field),
        );
        let name = title.to_owned();
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
        if r.changed() {
            changed(text.clone());
        }
    });
}

/// Where the page's language-scoped settings are read and written.
fn scope_selector(ui: &mut egui::Ui, s: &Settings, acts: &mut Vec<Act>) {
    let scopes = &s.languages;
    let shown = scopes
        .iter()
        .find(|(sc, _)| *sc == s.scope)
        .map_or("All languages", |(_, l)| l.as_str())
        .to_owned();
    ui.horizontal(|ui| {
        ui.label("Scope");
        let combo = egui::ComboBox::from_id_salt("settings-scope")
            .selected_text(&shown)
            .width(style::sizes(ui.ctx()).field_narrow)
            .show_ui(ui, |ui| {
                for (scope, label) in scopes {
                    if ui.selectable_label(*scope == s.scope, label).clicked() {
                        acts.push(Act::Scope(scope.clone()));
                    }
                }
            });
        let name = format!("Settings scope: {shown}");
        combo
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn env(snapshot: Option<Snapshot>, overrides: usize) -> Env {
        Env {
            snapshot: snapshot.map(Arc::new),
            overrides: (0..overrides)
                .map(|i| (format!("tool{i}"), PathBuf::from("/bin/tool"), true))
                .collect(),
            discovering: false,
            known_tools: Vec::new(),
            associations: Vec::new(),
        }
    }

    /// The Languages page's buttons keep their identity while the lists
    /// above them change length, so an accessibility action sent in one
    /// frame still reaches the button in the next (macOS CI 51108946213:
    /// discovery finished between the two and the press was lost).
    #[test]
    fn page_buttons_keep_their_identity_while_lists_above_change() {
        let mut h = Harness::builder().build_ui_state(
            |ui, env: &mut Env| {
                let mut acts = Vec::new();
                toolchains_page(ui, &tc::Toolchains::default(), env, &mut acts);
            },
            env(None, 0),
        );
        h.run();
        let ids = |h: &Harness<'_, Env>| {
            ["Open Settings File", "Choose Executable…"]
                .map(|label| h.get_by_label(label).accesskit_node().id())
        };
        let before = ids(&h);
        *h.state_mut() = env(
            Some(Snapshot {
                truncated: true,
                ..Snapshot::default()
            }),
            2,
        );
        h.run();
        assert!(
            h.query_by_label("More installations were found than are listed.")
                .is_some()
        );
        assert_eq!(ids(&h), before);
    }
}
