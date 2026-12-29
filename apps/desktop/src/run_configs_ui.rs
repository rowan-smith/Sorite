//! Run and debug configurations in the native workbench (U15, after
//! NF-018): the toolbar's configuration selector, the configuration
//! editor and the run status item, over the core's configurations
//! (Phase 3 018) through `ide_workbench::model::run_configs`.
//!
//! The editor is a modal: the list on the left with add, copy, delete
//! and favourite; the selected configuration's form on the right, with
//! the fields its type uses, its problems as you type and what Run and
//! Debug would start. Built from the shared setting rows and icon
//! buttons; nothing here knows a language.

use std::rc::Rc;

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_core::Ide;
use ide_core::contracts::RunFieldKind;
use ide_core::problem_format::ProblemFormat;
use ide_core::run_configs::RunSelection;
use ide_core::run_sessions::{RunMode, RunPreview};
use ide_core::runconfig::{
    Console, ProfileMeasure, Readiness, RunKind, Scope, ServiceRun, Severity, Until,
};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::run::{Target, targets};
use ide_workbench::model::run_configs::{
    self as model, ComponentRow, Confirm, Editor, EnvRow, Field, ReadyChoice, Row, StatusItem,
};
use ide_workbench::model::service_runs;

use super::SoriteApp;
use crate::{components, icons, style};

/// What the toolbar and the status bar show of the run configurations,
/// worked out again only when the core says something it depends on
/// changed (`Effects::run`): why a configuration cannot start involves
/// trust and toolchain checks that are not for every frame.
#[derive(Debug, Default)]
pub struct RunCache {
    pub selection: Option<RunSelection>,
    pub status: Option<StatusItem>,
    pub configurations: bool,
    /// The target selector's entries (made again only when tasks change).
    pub targets: Rc<[Target]>,
    fresh: bool,
}

impl RunCache {
    pub fn stale(&mut self) {
        self.fresh = false;
    }

    pub fn refresh(&mut self, ide: &Ide) {
        if self.fresh {
            return;
        }
        self.fresh = true;
        self.configurations = !ide.run_configurations().is_empty();
        self.selection = ide.run_selection();
        self.status = model::status_item(ide);
        self.targets = targets(ide.task_configs()).into();
    }
}

/// What the editor asks the app to do after drawing.
enum Act {
    Select(String),
    Create(RunKind),
    Suggest(Box<ide_core::runconfig::RunConfiguration>),
    Duplicate,
    AskDelete,
    Delete,
    Favourite(String, bool),
    /// Confirm a shared configuration's debugger endpoint (P4-026).
    ConfirmEndpoint(String),
    /// Agree to what a run can do more than usual in its service, in the
    /// words that were shown (DS-005).
    Agree(String, ide_core::services::ServiceRunTerms),
    Discard,
    KeepEditing,
    Apply,
    Ok,
    Close,
}

impl SoriteApp {
    /// The selector's list: configurations with favourites first, then
    /// Edit Configurations. Returns a configuration the person picked.
    pub(super) fn configuration_menu(&mut self, ui: &mut egui::Ui) -> Option<String> {
        let rows = model::selector(&self.ide);
        let mut picked = None;
        egui::ScrollArea::vertical()
            .max_height(style::sizes(ui.ctx()).list)
            .show(ui, |ui| {
                let mut favourites = true;
                for (i, row) in rows.iter().enumerate() {
                    if i > 0 && favourites && !row.favourite {
                        ui.separator();
                    }
                    favourites = row.favourite;
                    let text = format!("{}  ·  {}", row.name, row.detail());
                    let r = ui.radio(row.selected, text);
                    let r = match &row.problem {
                        Some(p) => r.on_hover_text(format!("Cannot run: {p}")),
                        None => r,
                    };
                    if r.clicked() {
                        picked = Some(row.id.clone());
                        ui.close();
                    }
                }
            });
        picked
    }

    /// Draw the configuration editor; false once it closed.
    pub(super) fn run_config_editor(&mut self, ctx: &egui::Context, editor: &mut Editor) -> bool {
        let rows = model::rows(&self.ide);
        let sizes = style::sizes(ctx);
        let spacing = style::spacing(ctx);
        let acts = std::cell::RefCell::new(Vec::<Act>::new());
        // The footer reads the editor as it was when the frame began (its
        // body edits the form).
        let ask = Ask {
            confirm: editor.confirm.clone(),
            changed: editor.changed(),
            name: editor.draft.as_ref().map(|d| d.name.clone()),
            scope: editor.draft.as_ref().map(|d| d.scope),
        };
        // Choices for the form, read before it borrows the draft.
        let shown_id = editor
            .draft
            .as_ref()
            .map(|d| d.id.clone())
            .unwrap_or_default();
        let before_choices = model::before_choices(&self.ide, &shown_id);
        let components = model::other_configurations(&self.ide, &shown_id);
        let taken = Editor::taken_ids(&self.ide);
        let secrets = self.ide.run_secret_names();
        // The secret store opens when its editor is shown (it is lazy).
        self.ide.open_credentials();
        let credentials = model::credential_text(&self.ide.credential_status());
        let services = model::in_services(&self.ide);
        let service = editor
            .draft
            .as_ref()
            .filter(|d| d.kind == RunKind::Service)
            .map(|d| service_runs::form(&self.ide, &d.service))
            .unwrap_or_default();
        let project = editor.draft.as_ref().map_or("", |d| d.project.trim());
        let build_configurations = self.ide.run_build_configurations(project);
        let adapters: Vec<String> = (self.ide.run_debug_adapters(project).iter())
            .map(|a| (*a).to_owned())
            .collect();
        let issues = editor
            .draft
            .as_ref()
            .map(|d| d.all_issues(&self.ide))
            .unwrap_or_default();
        editor.prepare(&mut self.ide);
        let preview = (
            editor.preview(&self.ide, RunMode::Run),
            editor.preview(&self.ide, RunMode::Debug),
        );
        let response = components::dialog(
            ctx,
            egui::Id::unique("run-configurations"),
            "Run/Debug Configurations",
            |ui| {
                ui.set_width(sizes.dialog_wide + sizes.field_narrow);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(sizes.field_narrow);
                        let acts = &mut acts.borrow_mut();
                        list_toolbar(ui, &self.ide, editor, &rows, acts);
                        configuration_list(ui, editor, &rows, acts);
                    });
                    // A divider as tall as the lists (a separator here
                    // would take the whole window's height).
                    let (line, _) = ui.allocate_exact_size(
                        egui::vec2(spacing.m, sizes.list_max + sizes.list_short),
                        Sense::hover(),
                    );
                    ui.painter().vline(
                        line.center().x,
                        line.y_range(),
                        egui::Stroke::new(
                            style::tokens(ui.ctx()).shape.border,
                            style::colors(ui.ctx()).border,
                        ),
                    );
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("run-configuration-form")
                            .max_height(sizes.list_max + sizes.list_short)
                            .auto_shrink([false, true])
                            .show(ui, |ui| match editor.draft.as_mut() {
                                Some(draft) => {
                                    form(
                                        ui,
                                        draft,
                                        &Choices {
                                            taken: &taken,
                                            before: &before_choices,
                                            configurations: &components,
                                            in_services: &services,
                                            secrets: &secrets,
                                            service: &service,
                                            build_configurations: &build_configurations,
                                            adapters: &adapters,
                                        },
                                    );
                                    ui.add_space(spacing.m);
                                    problems(ui, &issues, &editor.errors);
                                    previews(ui, &preview, &mut acts.borrow_mut());
                                    if !secrets.is_empty() || credentials.1 {
                                        let c = style::colors(ui.ctx());
                                        let (text, warn) = &credentials;
                                        let r = ui.add(
                                            egui::Label::new(egui::RichText::new(text).color(
                                                if *warn { c.warning } else { c.muted },
                                            ))
                                            .wrap(),
                                        );
                                        r.widget_info(|| {
                                            egui::WidgetInfo::labeled(egui::Role::Status, true, text)
                                        });
                                    }
                                }
                                None => {
                                    ui.weak(if rows.is_empty() {
                                        "No run configurations yet. Add one with +, or start from what the language modules found in your projects."
                                    } else {
                                        "Select a configuration to edit it."
                                    });
                                }
                            });
                    });
                });
            },
            |ui| footer(ui, &ask, &mut acts.borrow_mut()),
        );
        let mut acts = acts.into_inner();
        if response.escape {
            acts.push(if editor.confirm.is_some() {
                Act::KeepEditing
            } else {
                Act::Close
            });
        }
        let mut open = true;
        for act in acts {
            match act {
                Act::Select(id) => editor.select(&self.ide, &id),
                Act::Create(kind) => editor.create(&self.ide, kind),
                Act::Suggest(config) => editor.create_from(&config),
                Act::Duplicate => {
                    editor.duplicate(&mut self.ide);
                }
                Act::AskDelete => editor.confirm = Some(Confirm::Delete),
                Act::Delete => editor.delete(&mut self.ide),
                Act::Favourite(id, on) => {
                    if let Err(e) = self.ide.set_run_favourite(&id, on) {
                        editor.errors = vec![e];
                    }
                }
                Act::Discard => {
                    if editor.discard(&self.ide) {
                        open = false;
                    }
                }
                Act::ConfirmEndpoint(id) => {
                    if let Err(e) = self.ide.confirm_attach_endpoint(&id) {
                        editor.errors = vec![e];
                    }
                }
                Act::Agree(id, terms) => {
                    if let Err(e) = self.ide.agree_to_service_run(&id, &terms) {
                        editor.errors = vec![e];
                    }
                }
                Act::KeepEditing => editor.confirm = None,
                Act::Apply => {
                    editor.apply(&mut self.ide);
                }
                Act::Ok => {
                    if !editor.changed() || editor.apply(&mut self.ide).is_some() {
                        open = false;
                    }
                }
                Act::Close => {
                    if editor.close() {
                        open = false;
                    }
                }
            }
        }
        open
    }
}

/// Add (a type, or a suggestion), Copy, Delete and Favourite.
fn list_toolbar(ui: &mut egui::Ui, ide: &Ide, editor: &Editor, rows: &[Row], acts: &mut Vec<Act>) {
    let shown = editor
        .shown()
        .and_then(|id| rows.iter().find(|r| r.id == id));
    ui.horizontal(|ui| {
        let add = icons::button(ui, Icon::Plus, "Add Configuration");
        egui::Popup::menu(&add).show(|ui| {
            for kind in model::new_kinds(ide) {
                if ui.button(model::kind_label(&kind)).clicked() {
                    acts.push(Act::Create(kind));
                    ui.close();
                }
            }
            let templates = ide.run_configuration_templates();
            if !templates.is_empty() {
                ui.separator();
                ui.menu_button("From Extensions", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(style::sizes(ui.ctx()).list)
                        .show(ui, |ui| {
                            for t in templates {
                                let text = format!("{}  ·  {}", t.config.name, t.extension);
                                let mut choice = ui.button(text);
                                if !t.config.description.is_empty() {
                                    choice = choice.on_hover_text(&t.config.description);
                                }
                                if choice.clicked() {
                                    acts.push(Act::Suggest(Box::new(t.config)));
                                    ui.close();
                                }
                            }
                        });
                });
            }
            let suggestions = ide.run_configuration_suggestions();
            if !suggestions.is_empty() {
                ui.separator();
                ui.menu_button("From Your Projects", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(style::sizes(ui.ctx()).list)
                        .show(ui, |ui| {
                            for s in suggestions {
                                let text = format!("{}  ·  {}", s.name, model::kind_label(&s.kind));
                                if ui.button(text).clicked() {
                                    acts.push(Act::Suggest(Box::new(s)));
                                    ui.close();
                                }
                            }
                        });
                });
            }
        });
        if icons::button_enabled(ui, Icon::Layers, "Copy Configuration", shown.is_some()).clicked()
        {
            acts.push(Act::Duplicate);
        }
        if icons::button_enabled(
            ui,
            Icon::Minus,
            "Delete Configuration",
            editor.draft.is_some(),
        )
        .clicked()
        {
            acts.push(Act::AskDelete);
        }
        if let Some(row) = shown {
            let mut on = row.favourite;
            let name = if on {
                "Remove from Favourites"
            } else {
                "Add to Favourites"
            };
            if components::icon_toggle(ui, Icon::Pin, name, &mut on).clicked() {
                acts.push(Act::Favourite(row.id.clone(), on));
            }
        }
    });
}

/// The configurations, in the person's order; a new one being written
/// is shown last.
fn configuration_list(ui: &mut egui::Ui, editor: &Editor, rows: &[Row], acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("run-configuration-list")
        .max_height(t.sizes.list_max + t.sizes.list_short - t.sizes.icon_button)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for row in rows {
                let selected = editor.shown() == Some(row.id.as_str());
                let name = match &row.problem {
                    Some(_) => format!("{} (cannot run)", row.name),
                    None => row.name.clone(),
                };
                let r = components::tree_row(
                    ui,
                    ui.make_persistent_id(("run-configuration", &row.id)),
                    t.sizes.row * 2.0,
                    &name,
                    1,
                    None,
                    selected,
                    selected || (editor.shown().is_none() && rows.first() == Some(row)),
                );
                let text = r.rect.shrink2(egui::vec2(t.spacing.s, t.spacing.xs));
                let painter = ui.painter_at(r.rect);
                let mut x = text.left();
                if row.favourite {
                    let at = egui::Rect::from_min_size(
                        egui::pos2(x, text.top()),
                        egui::vec2(t.sizes.icon, t.sizes.icon),
                    );
                    icons::paint(&painter, at, Icon::Pin, c.muted);
                    x += t.sizes.icon + t.spacing.xs;
                }
                let strong = if row.problem.is_some() {
                    c.error
                } else {
                    ui.visuals().text_color()
                };
                painter.text(
                    egui::pos2(x, text.top()),
                    egui::Align2::LEFT_TOP,
                    &row.name,
                    egui::TextStyle::Body.resolve(ui.style()),
                    strong,
                );
                painter.text(
                    egui::pos2(text.left(), text.bottom()),
                    egui::Align2::LEFT_BOTTOM,
                    row.detail(),
                    egui::TextStyle::Small.resolve(ui.style()),
                    c.muted,
                );
                let r = match &row.problem {
                    Some(p) => r.response.on_hover_text(p),
                    None => r.response,
                };
                if r.clicked() {
                    acts.push(Act::Select(row.id.clone()));
                }
            }
            if let Some(d) = editor.draft.as_ref().filter(|d| d.original.is_none()) {
                let r = components::tree_row(
                    ui,
                    ui.make_persistent_id("run-configuration-new"),
                    t.sizes.row,
                    &format!("{} (new)", d.name),
                    1,
                    None,
                    true,
                    true,
                );
                painter_label(ui, r.rect, &format!("{} (new)", d.name));
            }
        });
}

fn painter_label(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    let t = style::tokens(ui.ctx());
    ui.painter_at(rect).text(
        egui::pos2(rect.left() + t.spacing.s, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
    );
}

/// What the form offers to choose from.
struct Choices<'a> {
    taken: &'a [String],
    before: &'a [(String, String)],
    configurations: &'a [(String, String)],
    in_services: &'a [String],
    secrets: &'a [String],
    service: &'a service_runs::ServiceForm,
    /// Of the draft's project; empty when its language follows none.
    build_configurations: &'a [String],
    /// Of the draft's project; empty when there is nothing to choose.
    adapters: &'a [String],
}

/// A choice between the values the project offers. It is left out when
/// there are none, unless a value is set, which can then be cleared.
fn one_of(ui: &mut egui::Ui, label: &str, value: &mut String, unset: &str, offered: &[String]) {
    if offered.is_empty() && value.is_empty() {
        return;
    }
    let mut options = vec![unset.to_owned()];
    options.extend(offered.iter().cloned());
    if !value.is_empty() && !offered.contains(value) {
        options.push(format!("{value} (not offered here)"));
    }
    let mut i = match offered.iter().position(|o| o == value) {
        Some(i) => i + 1,
        None if value.is_empty() => 0,
        None => options.len() - 1,
    };
    let shown: Vec<&str> = options.iter().map(String::as_str).collect();
    if components::setting_select(ui, label, &mut i, &shown).changed() {
        *value = match i {
            0 => String::new(),
            i => offered.get(i - 1).cloned().unwrap_or_else(|| value.clone()),
        };
    }
}

/// The form of one configuration: name, id, type, where it is kept, and
/// the fields its type uses.
fn form(ui: &mut egui::Ui, d: &mut model::Draft, from: &Choices<'_>) {
    let mut name = d.name.clone();
    if components::setting_text(ui, "Name", &mut name).changed() {
        d.set_name(name, from.taken);
    }
    if components::setting_text(ui, "Id", &mut d.id).changed() {
        d.id_edited = true;
    }
    readonly(ui, "Type", &model::kind_label(&d.kind));
    if d.original.is_none() {
        let mut i = usize::from(d.scope == Scope::Shared);
        let options = [
            model::scope_label(Scope::Private),
            model::scope_label(Scope::Shared),
        ];
        if components::setting_select(ui, "Stored in", &mut i, &options).changed() {
            d.scope = if i == 1 {
                Scope::Shared
            } else {
                Scope::Private
            };
        }
    } else {
        readonly(ui, "Stored in", model::scope_label(d.scope));
    }
    components::setting_text(ui, "Description", &mut d.description);
    let kind = d.kind.clone();
    let shown: Vec<_> = (model::fields(&kind).iter())
        .copied()
        .filter(|f| d.shows(*f))
        .collect();
    for field in shown {
        let label = field.label(&kind);
        match field {
            Field::Project => hinted(ui, label, &mut d.project, field.hint(&kind)),
            Field::Target => hinted(ui, label, &mut d.target, field.hint(&kind)),
            Field::Program => hinted(ui, label, &mut d.program, field.hint(&kind)),
            Field::Module => hinted(ui, label, &mut d.module, field.hint(&kind)),
            Field::Folder => hinted(ui, label, &mut d.cwd, field.hint(&kind)),
            Field::Toolchain => hinted(ui, label, &mut d.toolchain, field.hint(&kind)),
            Field::BuildConfiguration => one_of(
                ui,
                label,
                &mut d.build_configuration,
                "The project's default",
                from.build_configurations,
            ),
            Field::LaunchProfile => hinted(ui, label, &mut d.launch_profile, field.hint(&kind)),
            Field::Adapter => one_of(ui, label, &mut d.adapter, "The one found", from.adapters),
            Field::Browser => hinted(ui, label, &mut d.browser, field.hint(&kind)),
            Field::Process => hinted(ui, label, &mut d.process, field.hint(&kind)),
            Field::Endpoint => hinted(ui, label, &mut d.endpoint, field.hint(&kind)),
            Field::Arguments => {
                labelled(ui, label, |ui| {
                    named(
                        ui.add(
                            egui::TextEdit::multiline(&mut d.args)
                                .desired_rows(2)
                                .hint_text(field.hint(&kind))
                                .desired_width(style::sizes(ui.ctx()).field)
                                .font(egui::TextStyle::Monospace),
                        ),
                        label,
                    )
                });
            }
            Field::Console => {
                let options = ["Run tool window", "Terminal (reads input)"];
                let mut i = usize::from(d.console == Console::Terminal);
                if components::setting_select(ui, label, &mut i, &options).changed() {
                    d.console = [Console::Integrated, Console::Terminal][i];
                }
            }
            Field::Problems => {
                let options: Vec<&str> = std::iter::once("Not looked for")
                    .chain(ProblemFormat::ALL.map(ProblemFormat::example))
                    .collect();
                let at = |p| ProblemFormat::ALL.iter().position(|f| Some(*f) == p);
                let mut i = at(d.problems).map_or(0, |i| i + 1);
                if components::setting_select(ui, label, &mut i, &options).changed() {
                    d.problems = i.checked_sub(1).map(|i| ProblemFormat::ALL[i]);
                }
            }
            Field::Measure => {
                let mut i = usize::from(d.profile_kind == ProfileMeasure::Allocations);
                if components::setting_select(ui, label, &mut i, &["CPU time", "Allocations"])
                    .changed()
                {
                    d.profile_kind = [ProfileMeasure::Cpu, ProfileMeasure::Allocations][i];
                }
            }
            Field::Environment => environment(ui, &mut d.env, from.secrets),
            Field::Before => before(ui, &mut d.before, from.before),
            Field::Components => {
                compound(ui, &mut d.components, from.configurations, from.in_services);
            }
            Field::Service => service_form(ui, &mut d.service, from.service),
        }
    }
    if !d.platform.is_empty() {
        let names: Vec<&str> = d.platform.keys().map(String::as_str).collect();
        ui.weak(format!(
            "Values for {} are kept as they are; edit them in the file.",
            names.join(", ")
        ));
    }
}

/// A setting row whose control the caller draws.
use crate::components::{labelled, readonly};

fn hinted(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    components::hinted(ui, label, value, hint);
}

/// Variables: name, value or secret; a secret's value is never shown.
///
/// The fields have ids of their own. egui otherwise counts the widgets
/// before them, so a line that appears above (discovery ending) would take
/// the focus away and what is typed next would be lost.
pub(super) fn environment(ui: &mut egui::Ui, env: &mut Vec<EnvRow>, secrets: &[String]) {
    let s = style::sizes(ui.ctx());
    labelled(ui, "Environment", |ui| {
        ui.vertical(|ui| {
            let mut remove = None;
            for (i, row) in env.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    named(
                        ui.add(
                            egui::TextEdit::singleline(&mut row.name)
                                .id_salt(("variable name", i))
                                .hint_text("NAME")
                                .desired_width(s.field_narrow * 0.6), // not a size: a share of the narrow field
                        ),
                        &format!("Variable {} name", i + 1),
                    );
                    let stored = row.secret && {
                        let key = if row.secret_name.trim().is_empty() {
                            row.name.trim()
                        } else {
                            row.secret_name.trim()
                        };
                        secrets.iter().any(|s| s == key)
                    };
                    let hint = match (row.secret, stored) {
                        (true, true) => "stored (type to replace)",
                        (true, false) => "secret value",
                        _ => "value",
                    };
                    named(
                        ui.add(
                            egui::TextEdit::singleline(&mut row.value)
                                .id_salt(("variable value", i))
                                .password(row.secret)
                                .hint_text(hint)
                                .desired_width(s.field_narrow * 0.8), // not a size: a share of the narrow field
                        ),
                        &format!("Variable {} value", i + 1),
                    );
                    let mut secret = row.secret;
                    if components::text_toggle(
                        ui,
                        "Secret",
                        &format!("Variable {} is a secret", i + 1),
                        &mut secret,
                    )
                    .clicked()
                    {
                        row.secret = secret;
                        // Switching a plain value to a secret never keeps
                        // the plain text in the form.
                        row.value.clear();
                    }
                    if icons::button(ui, Icon::Minus, &format!("Remove variable {}", i + 1))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                env.remove(i);
            }
            if icons::button(ui, Icon::Plus, "Add variable").clicked() {
                env.push(EnvRow::default());
            }
        });
    });
}

fn named(r: egui::Response, name: &str) {
    let name = name.to_owned();
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
}

/// A pick from `choices` (id, shown text), or what the file names.
fn choice(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    value: &mut String,
    choices: &[(String, String)],
) {
    let shown = choices.iter().find(|(id, _)| id == value).map_or_else(
        || {
            if value.is_empty() {
                "Choose…".to_owned()
            } else {
                format!("{value} (not found)")
            }
        },
        |(_, text)| text.clone(),
    );
    let r = egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .width(style::sizes(ui.ctx()).field_narrow * 1.2) // not a size: a share of the narrow field
        .show_ui(ui, |ui| {
            for (id, text) in choices {
                ui.selectable_value(value, id.clone(), text);
            }
        })
        .response;
    let name = name.to_owned();
    r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
}

/// What a configuration does in a service: every field comes from what
/// the service declares.
fn service_form(ui: &mut egui::Ui, s: &mut ServiceRun, from: &service_runs::ServiceForm) {
    let pick = |ui: &mut egui::Ui, label: &str, value: &str, choices: &[(String, String)]| {
        let mut now = value.to_owned();
        labelled(ui, label, |ui| {
            choice(ui, ("service", label), label, &mut now, choices);
        });
        now
    };
    let id = pick(ui, "Service", &s.service, &from.services);
    service_runs::set_service(s, &id);
    if from.connections.is_empty() {
        return;
    }
    let connection = s.connection.clone().unwrap_or_default();
    let connection = pick(ui, "Connection", &connection, &from.connections);
    s.connection = (!connection.is_empty()).then_some(connection);
    let does = pick(ui, "What it does", &service_runs::does(s), &from.does);
    service_runs::set_does(s, &does);
    for field in &from.fields {
        let mut value = s.settings.get(&field.id).cloned().unwrap_or_default();
        let hint = field.hint.as_deref().unwrap_or_default();
        match field.kind {
            RunFieldKind::Text | RunFieldKind::Path | RunFieldKind::Number => {
                hinted(ui, &field.title, &mut value, hint);
            }
            RunFieldKind::Lines | RunFieldKind::Files => lines(ui, &field.title, &mut value, hint),
            RunFieldKind::Choice => {
                let mut choices = vec![(String::new(), format!("Not set ({hint})"))];
                if hint.is_empty() {
                    choices[0].1 = "Not set".into();
                }
                choices.extend(field.values.iter().map(|v| (v.id.clone(), v.title.clone())));
                value = pick(ui, &field.title, &value, &choices);
            }
            RunFieldKind::Flag => {
                let mut on = service_runs::is_on(s, field);
                if components::setting_toggle(ui, &field.title, &mut on).changed() {
                    value = if on { "true".into() } else { String::new() };
                }
            }
        }
        service_runs::set_field(s, &field.id, &value);
    }
    if s.action.is_none() {
        return;
    }
    let mut text = s.resources.join("\n");
    lines(ui, "For", &mut text, "the ids of resources, one per line");
    s.resources = text.lines().map(str::to_owned).collect();
    if !from.resources.is_empty() {
        labelled(ui, "", |ui| {
            ui.menu_button("Add From Services", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(style::sizes(ui.ctx()).list)
                    .show(ui, |ui| {
                        for (id, name) in &from.resources {
                            if ui.button(format!("{name}  ·  {id}")).clicked() {
                                s.resources.push(id.clone());
                                ui.close();
                            }
                        }
                    });
            });
        });
    }
    let mut until = usize::from(s.until == Until::Healthy);
    let options = [
        "once it was carried out",
        "once its service says they are well",
    ];
    if components::setting_select(ui, "It is done", &mut until, &options).changed() {
        s.until = [Until::Done, Until::Healthy][until];
    }
}

/// Several lines of text.
fn lines(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    labelled(ui, label, |ui| {
        named(
            ui.add(
                egui::TextEdit::multiline(value)
                    .desired_rows(2)
                    .hint_text(hint)
                    .desired_width(style::sizes(ui.ctx()).field)
                    .font(egui::TextStyle::Monospace),
            ),
            label,
        );
    });
}

/// Tasks or configurations run in order before this one.
fn before(ui: &mut egui::Ui, steps: &mut Vec<String>, choices: &[(String, String)]) {
    labelled(ui, "Before launch", |ui| {
        ui.vertical(|ui| {
            let mut remove = None;
            for (i, step) in steps.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    choice(
                        ui,
                        ("before", i),
                        &format!("Step {} before launch", i + 1),
                        step,
                        choices,
                    );
                    if icons::button(ui, Icon::Minus, &format!("Remove step {}", i + 1)).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                steps.remove(i);
            }
            if icons::button_enabled(
                ui,
                Icon::Plus,
                "Add step before launch",
                !choices.is_empty(),
            )
            .clicked()
            {
                steps.push(String::new());
            }
        });
    });
}

/// A compound's configurations, what each waits for and when it is ready.
fn compound(
    ui: &mut egui::Ui,
    rows: &mut Vec<ComponentRow>,
    choices: &[(String, String)],
    in_services: &[String],
) {
    let others: Vec<String> = rows.iter().map(|r| r.configuration.clone()).collect();
    labelled(ui, "Configurations", |ui| {
        ui.vertical(|ui| {
            let mut remove = None;
            for (i, row) in rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    choice(
                        ui,
                        ("component", i),
                        &format!("Component {}", i + 1),
                        &mut row.configuration,
                        choices,
                    );
                    // Only a service says how something is.
                    let rules: Vec<ReadyChoice> = ReadyChoice::ALL
                        .into_iter()
                        .filter(|r| {
                            *r != ReadyChoice::Healthy
                                || *r == row.ready
                                || in_services.contains(&row.configuration)
                        })
                        .collect();
                    let mut ready = rules.iter().position(|r| *r == row.ready).unwrap_or(0);
                    let labels: Vec<&str> = rules.iter().map(|r| r.label()).collect();
                    let r = egui::ComboBox::from_id_salt(("ready", i))
                        .selected_text(labels[ready])
                        .show_index(ui, &mut ready, labels.len(), |k| labels[k]);
                    let name = format!("Component {} is ready", i + 1);
                    r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
                    row.ready = rules[ready];
                    if matches!(row.ready, ReadyChoice::Output | ReadyChoice::Delay) {
                        named(
                            ui.add(
                                egui::TextEdit::singleline(&mut row.ready_value)
                                    .desired_width(style::sizes(ui.ctx()).field_narrow * 0.6), // not a size: a share of the narrow field
                            ),
                            &format!("Component {} readiness", i + 1),
                        );
                    }
                    if icons::button(ui, Icon::Minus, &format!("Remove component {}", i + 1))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
                let waits: Vec<&String> = others
                    .iter()
                    .filter(|o| !o.is_empty() && **o != row.configuration)
                    .collect();
                if !waits.is_empty() {
                    ui.horizontal(|ui| {
                        ui.weak("Starts after:");
                        for other in waits {
                            let mut on = row.after.contains(other);
                            let shown = choices
                                .iter()
                                .find(|(id, _)| id == other)
                                .map_or(other.as_str(), |(_, name)| name.as_str());
                            if ui.checkbox(&mut on, shown).changed() {
                                row.after.retain(|a| a != other);
                                if on {
                                    row.after.push(other.clone());
                                }
                            }
                        }
                    });
                }
            }
            if let Some(i) = remove {
                rows.remove(i);
            }
            if icons::button_enabled(
                ui,
                Icon::Plus,
                "Add configuration to the compound",
                !choices.is_empty(),
            )
            .clicked()
            {
                rows.push(ComponentRow::default());
            }
        });
    });
}

/// The form's problems as typed, and what the core refused.
fn problems(ui: &mut egui::Ui, issues: &[ide_core::runconfig::Issue], errors: &[String]) {
    let c = style::colors(ui.ctx());
    for message in errors {
        ui.colored_label(c.error, message);
    }
    for issue in issues {
        match issue.severity {
            Severity::Error => ui.colored_label(c.error, &issue.message),
            Severity::Warning => ui.colored_label(c.warning, &issue.message),
        };
    }
}

/// The Run and Debug previews (`None`: the form has changes).
type Previews = (
    Option<Result<RunPreview, String>>,
    Option<Result<RunPreview, String>>,
);

/// What Run and Debug would start (a changed form after Apply).
fn previews(ui: &mut egui::Ui, preview: &Previews, acts: &mut Vec<Act>) {
    let (Some(run), Some(debug)) = preview else {
        ui.weak("Apply the changes to see what Run and Debug start.");
        return;
    };
    for (mode, p) in [("Run", run), ("Debug", debug)] {
        let confirm = p
            .as_ref()
            .is_ok_and(|p| p.components.iter().any(|c| c.confirm_endpoint.is_some()));
        egui::CollapsingHeader::new(format!("What {mode} starts"))
            .id_salt(("preview", mode))
            .default_open(mode == "Run" || confirm)
            .show(ui, |ui| match p {
                Err(e) => {
                    ui.weak(e);
                }
                Ok(p) => {
                    for c in &p.components {
                        if p.components.len() > 1 {
                            ui.strong(&c.name);
                        }
                        let mut line = c.program.clone();
                        for a in &c.args {
                            line.push(' ');
                            line.push_str(a);
                        }
                        ui.monospace(line);
                        if let Some(cwd) = &c.cwd {
                            ui.weak(format!("in {}", cwd.display()));
                        }
                        if let Some(t) = &c.toolchain {
                            ui.weak(format!("with {t}"));
                        }
                        for (k, v) in &c.env {
                            ui.monospace(format!("{k}={v}"));
                        }
                        if !c.after.is_empty() {
                            ui.weak(format!("starts after {}", c.after.join(", ")));
                        }
                        let ready = match &c.ready {
                            Readiness::Started => None,
                            Readiness::Exited => Some("ready once it exits successfully".into()),
                            Readiness::Output(t) => {
                                Some(format!("ready once its output contains “{t}”"))
                            }
                            Readiness::Delay(ms) => Some(format!("ready {ms} ms after it starts")),
                            Readiness::Healthy => {
                                Some("ready once its service says that it is well".into())
                            }
                        };
                        if let Some(ready) = ready {
                            ui.weak(ready);
                        }
                        if !c.before.is_empty() {
                            ui.weak(format!("after {}", c.before.join(", ")));
                        }
                        for n in &c.notes {
                            ui.colored_label(style::colors(ui.ctx()).warning, n);
                        }
                        for line in &c.does {
                            ui.label(line);
                        }
                        if let Some(terms) = &c.agree {
                            ui.colored_label(style::colors(ui.ctx()).warning, &terms.words);
                            if ui.button(format!("Agree for {}", c.name)).clicked() {
                                acts.push(Act::Agree(c.configuration.clone(), terms.clone()));
                            }
                        }
                        if let Some(endpoint) = &c.confirm_endpoint
                            && ui
                                .button(format!("Allow Attaching to {endpoint}"))
                                .clicked()
                        {
                            acts.push(Act::ConfirmEndpoint(c.configuration.clone()));
                        }
                    }
                }
            });
    }
}

/// What the footer shows.
struct Ask {
    confirm: Option<Confirm>,
    changed: bool,
    name: Option<String>,
    scope: Option<Scope>,
}

/// OK, Apply and Cancel; or the question the editor is asking.
fn footer(ui: &mut egui::Ui, editor: &Ask, acts: &mut Vec<Act>) {
    match &editor.confirm {
        Some(Confirm::Delete) => {
            if ui.button("Keep").clicked() {
                acts.push(Act::KeepEditing);
            }
            if ui.button("Delete").clicked() {
                acts.push(Act::Delete);
            }
            let what = editor.name.as_deref().unwrap_or("this configuration");
            let place = match editor.scope {
                Some(Scope::Shared) => " from the project's shared file",
                _ => "",
            };
            ui.label(format!("Delete {what}{place}?"));
        }
        Some(Confirm::Discard(_)) => {
            if ui.button("Keep Editing").clicked() {
                acts.push(Act::KeepEditing);
            }
            if ui.button("Discard Changes").clicked() {
                acts.push(Act::Discard);
            }
            ui.label("The configuration has changes that are not applied.");
        }
        None => {
            if ui.button("Cancel").clicked() {
                acts.push(Act::Close);
            }
            let changed = editor.changed;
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
    }
}
