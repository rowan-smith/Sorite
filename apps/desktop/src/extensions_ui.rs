//! The Extensions tool window (EM-005): draws the toolkit-free model of
//! `ide_workbench::model::extensions` over the core's extension view
//! model. The list page has the query field, chips, pickers and sort, the
//! rows and the selection's details; an extension's settings replace the
//! list in the same frame (`Extensions > Name > Settings`). Permissions
//! are granted only through the native prompt drawn here.

use eframe::egui::{self, Role, Sense, WidgetInfo};
use ide_core::extension_diagnostics::ExtensionDiagnostics as Diagnostics;
use ide_core::extension_scopes::{EnablementScope, ExtensionEnablement as EnablementView};
use ide_core::extensions::Status;
use ide_core::extensions::query::SortKey;
use ide_core::extensions::settings::{SettingControl, SettingData, SettingView};
use ide_core::extensions::view::{ExtensionDetails, Origin};
use ide_workbench::model::extension_packages::{self as packages, PackagePrompt};
use ide_workbench::model::extensions::{
    self as ext, ChipKind, Pane, contrast_note, layer_label, row_detail, sort_label, trust_label,
};
use ide_workbench::model::frames::Crumb;
use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::{components, icons, style};

/// What a frame of the list page asks for, applied after drawing.
enum Act {
    Query(String),
    Toggle(ChipKind),
    Author(String),
    Publisher(String),
    Sort(SortKey),
    Clear,
    Select(String),
    Step(isize),
    Enable(String, bool),
    Preference(String, EnablementScope, Option<bool>),
    Review(String),
    Withdraw(String),
    Settings(String),
    Install,
    Profiles,
    Remove(String),
}

/// What a frame of the settings page asks for.
enum SetAct {
    Search(String),
    Scope(Option<ide_core::extensions::settings::SettingLayer>),
    Set(String, SettingData),
    Draft(String, String),
    Commit(String),
    Reset(String),
    ResetAll,
    Enable(bool),
}

impl SoriteApp {
    /// The frame header's crumbs of a view showing a page over its root.
    pub(super) fn frame_crumbs(&self, id: &str) -> Option<Vec<Crumb>> {
        match id {
            "extensions" => Some(self.extensions.breadcrumb()),
            _ => None,
        }
    }

    /// A crumb of a view's frame header was chosen.
    pub(super) fn frame_back(&mut self, id: &str, depth: usize) {
        if id == "extensions" {
            self.extensions.back_to(depth);
        }
    }

    pub(super) fn extensions_view(&mut self, ui: &mut egui::Ui) {
        // Pages never widen the tool window (frame replacement keeps its
        // size): content lays out in the width it has.
        ui.set_max_width(ui.available_width());
        self.extensions.refresh(&self.ide);
        if let Some(err) = self.extensions.error.clone() {
            let c = style::colors(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(c.error, err);
                if icons::button(ui, Icon::Close, "Dismiss message").clicked() {
                    self.extensions.error = None;
                }
            });
        }
        if let Some((text, problem, dismiss)) = packages::progress(&self.ide) {
            let c = style::colors(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                if problem {
                    ui.colored_label(c.error, text);
                } else {
                    ui.label(text);
                }
                if dismiss && icons::button(ui, Icon::Close, "Dismiss").clicked() {
                    self.ide.dismiss_extension_package();
                }
            });
        }
        if self.extensions.settings_extension().is_some() {
            self.extension_settings_page(ui);
        } else if self.extensions.shows_profiles() {
            self.extension_profiles_page(ui);
        } else {
            self.extensions_list_page(ui);
        }
        self.consent_prompt(ui.ctx());
        self.disable_prompt(ui.ctx());
        self.package_prompts(ui.ctx());
    }

    /// Choose a package to install (P4-035); the prompt follows once it is
    /// checked.
    pub(super) fn pick_extension_package(&mut self) {
        let Some(file) = rfd::FileDialog::new()
            .set_title("Install Extension from File")
            .add_filter(
                "Sorite extension",
                &[ide_core::extensions::package::PACKAGE_EXTENSION],
            )
            .pick_file()
        else {
            return;
        };
        self.open_extension_package(&file);
    }

    pub(super) fn open_extension_package(&mut self, file: &std::path::Path) {
        self.show_view("extensions");
        if let Err(err) = self.ide.check_extension_package(file) {
            self.extensions.error = Some(err);
        }
    }

    /// The native prompts before installing and removing (P4-035).
    fn package_prompts(&mut self, ctx: &egui::Context) {
        if let Some(prompt) = packages::install_prompt(&self.ide)
            && let Some(confirm) = package_prompt(ctx, "extension-install", &prompt)
        {
            self.extensions.answer_install(&mut self.ide, confirm);
        }
        if let Some((_, prompt)) = self.extensions.remove.clone()
            && let Some(confirm) = package_prompt(ctx, "extension-remove", &prompt)
        {
            self.extensions.answer_remove(&mut self.ide, confirm);
        }
        if let Some((_, prompt)) = self.extensions.profiles.import.clone()
            && let Some(confirm) = package_prompt(ctx, "extension-profile-import", &prompt)
        {
            self.extensions
                .profiles
                .answer_import(&mut self.ide, confirm);
            self.extensions.stale();
        }
    }

    fn extensions_list_page(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let pane = &self.extensions;
        list_toolbar(ui, pane, &mut acts);
        chip_row(ui, pane, &mut acts);
        if let Some(text) = &pane.banner {
            ui.horizontal_wrapped(|ui| {
                ui.label(text);
                let r = ui.button("Review");
                r.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, true, "Review suggested extensions")
                });
                if r.clicked() {
                    acts.push(Act::Profiles);
                }
            });
        }
        if let Some(view) = &pane.view {
            let c = style::colors(ui.ctx());
            for problem in &view.problems {
                ui.colored_label(c.warning, problem);
            }
            if !view.sort_available {
                ui.weak(format!(
                    "Sorting by {} waits for a measurement; listed by name.",
                    sort_label(view.query.sort).to_lowercase()
                ));
            }
        }
        ui.separator();
        let list_height = (ui.available_height() * 0.45).max(style::sizes(ui.ctx()).list_short); // not a size: the list's share of the height
        extension_list(ui, &mut self.extensions, list_height, &mut acts);
        ui.separator();
        if let Some(details) = &self.extensions.details {
            details_pane(
                ui,
                details,
                self.extensions.enablement.as_ref(),
                self.extensions.diagnostics.as_ref(),
                &self.extensions.appearance_notes,
                self.extensions.programs.as_ref(),
                &mut acts,
            );
        } else {
            ui.weak("No extension is selected.");
        }
        self.apply_list(acts);
    }

    fn apply_list(&mut self, acts: Vec<Act>) {
        let mut install = false;
        let pane = &mut self.extensions;
        for act in acts {
            match act {
                Act::Query(text) => pane.set_query(&text),
                Act::Toggle(kind) => pane.toggle(&kind),
                Act::Author(a) => pane.toggle_author(&a),
                Act::Publisher(p) => pane.toggle_publisher(&p),
                Act::Sort(key) => pane.set_sort(key),
                Act::Clear => pane.clear_filters(),
                Act::Select(id) => pane.select(&id),
                Act::Step(step) => pane.step(step),
                Act::Enable(id, on) => pane.set_enabled(&mut self.ide, &id, on),
                Act::Preference(id, scope, value) => {
                    pane.set_preference(&mut self.ide, &id, scope, value)
                }
                Act::Review(id) => pane.review_permissions(&self.ide, &id),
                Act::Withdraw(id) => pane.withdraw(&mut self.ide, &id),
                Act::Settings(id) => pane.open_settings(&self.ide, &id),
                Act::Install => install = true,
                Act::Profiles => pane.open_profiles(&mut self.ide),
                Act::Remove(id) => pane.ask_remove(&self.ide, &id),
            }
        }
        pane.refresh(&self.ide);
        if install {
            self.pick_extension_package();
        }
    }

    pub(super) fn extension_settings_page(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let background = {
            let e = style::colors(ui.ctx()).editor;
            ide_core::theme::Rgba::rgb(e.r(), e.g(), e.b()) // not a size: the editor colour as the core's type
        };
        let pane = &self.extensions;
        let Some(view) = pane.settings.view.clone() else {
            return;
        };
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        ui.horizontal(|ui| {
            let state = if view.enabled { "Enabled" } else { "Disabled" };
            ui.label(format!("{} \u{00b7} {state}", view.name));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if view.enabled { "Disable" } else { "Enable" };
                if ui.button(label).clicked() {
                    acts.push(SetAct::Enable(!view.enabled));
                }
            });
        });
        if !view.enabled {
            ui.weak("Changes are saved and apply when the extension is enabled.");
        }
        let mut search = pane.settings.search.clone();
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut search)
                    .hint_text("Search settings")
                    .desired_width(ui.available_width()),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search settings"));
            if r.changed() {
                acts.push(SetAct::Search(search.clone()));
            }
        });
        // Scope: where new values are written.
        let scopes = pane.scopes();
        let current = pane
            .settings
            .scope
            .as_ref()
            .map_or("Each setting's own scope".to_owned(), layer_label);
        ui.horizontal(|ui| {
            ui.label("Scope");
            let combo = egui::ComboBox::from_id_salt("extension-settings-scope")
                .selected_text(&current)
                .width(t.sizes.field_narrow)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(pane.settings.scope.is_none(), "Each setting's own scope")
                        .clicked()
                    {
                        acts.push(SetAct::Scope(None));
                    }
                    for layer in &scopes {
                        let on = pane.settings.scope.as_ref() == Some(layer);
                        if ui.selectable_label(on, layer_label(layer)).clicked() {
                            acts.push(SetAct::Scope(Some(layer.clone())));
                        }
                    }
                });
            let name = format!("Settings scope: {current}");
            combo
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
        });
        for note in &view.ignored {
            ui.colored_label(c.warning, note);
        }
        if !view.search.is_empty() {
            ui.weak(format!(
                "{} of {} settings match.",
                view.matched, view.total
            ));
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("extension-settings")
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(preview) = &pane.settings.preview {
                    preview_block(ui, &self.ide, preview);
                    ui.add_space(t.spacing.m);
                }
                for group in &view.groups {
                    let fields: Vec<&SettingView> =
                        group.fields.iter().filter(|f| f.visible).collect();
                    if fields.is_empty() {
                        continue;
                    }
                    let heading = ui.strong(&group.title);
                    let title = group.title.clone();
                    heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
                    for field in fields {
                        setting_field(ui, pane, field, background, &mut acts);
                        ui.add_space(t.spacing.s);
                    }
                    ui.add_space(t.spacing.m);
                }
                if view.groups.iter().all(|g| g.fields.is_empty()) {
                    ui.weak("No settings match.");
                }
                let r = ui.button("Reset All Settings…");
                let name = format!("Reset all settings of {}", view.name);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    acts.push(SetAct::ResetAll);
                }
            });
        self.reset_all_prompt(ui.ctx());
        let pane = &mut self.extensions;
        for act in acts {
            match act {
                SetAct::Search(text) => pane.set_settings_search(&self.ide, &text),
                SetAct::Scope(scope) => pane.settings.scope = scope,
                SetAct::Set(field, value) => pane.set_setting(&mut self.ide, &field, value),
                SetAct::Draft(field, text) => {
                    pane.settings.drafts.insert(field, text);
                }
                SetAct::Commit(field) => pane.commit_draft(&mut self.ide, &field),
                SetAct::Reset(field) => pane.reset_setting(&mut self.ide, &field),
                SetAct::ResetAll => pane.ask_reset_all(),
                SetAct::Enable(on) => {
                    if let Some(id) = pane.settings_extension().map(str::to_owned) {
                        pane.set_enabled(&mut self.ide, &id, on);
                    }
                }
            }
        }
    }

    fn reset_all_prompt(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.extensions.settings.confirm.clone() else {
            return;
        };
        let mut answer = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("extension-reset-all"),
            &format!("Reset every setting of {}?", ask.name),
            |ui| {
                ui.label(
                    "Every value you set for this extension, in every scope, is removed, \
                     including colours it set in your appearance overrides. Other settings \
                     do not change.",
                );
            },
            |ui| {
                if ui.button("Reset All").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        if let Some(confirmed) = answer {
            self.extensions.answer_reset_all(&mut self.ide, confirmed);
        }
    }

    /// The native disable prompt (EM-008): what disabling stops and leaves.
    fn disable_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.extensions.disable.clone() else {
            return;
        };
        let mut answer = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("extension-disable"),
            &prompt.title,
            |ui| {
                let t = style::tokens(ui.ctx());
                if !prompt.dependents.is_empty() {
                    ui.strong("Extensions that need it are disabled too");
                    for name in &prompt.dependents {
                        ui.label(name);
                    }
                    ui.add_space(t.spacing.s);
                }
                if !prompt.operations.is_empty() {
                    ui.strong("Running work that stops");
                    for operation in &prompt.operations {
                        ui.label(operation);
                    }
                    ui.add_space(t.spacing.s);
                }
                if !prompt.unsaved.is_empty() {
                    ui.strong("Unsaved files stay open as plain text");
                    for file in &prompt.unsaved {
                        ui.label(file);
                    }
                    ui.add_space(t.spacing.s);
                }
                ui.weak("Settings and permissions are kept. You can enable it again at any time.");
            },
            |ui| {
                if ui.button("Disable").clicked() {
                    answer = Some(true);
                }
                if components::safe_button(ui, "Cancel").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        if let Some(confirm) = answer {
            self.extensions.answer_disable(&mut self.ide, confirm);
        }
    }

    /// The native consent prompt: what enabling asks the user to approve.
    fn consent_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.extensions.consent.clone() else {
            return;
        };
        let mut answer = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("extension-consent"),
            &prompt.title,
            |ui| {
                let t = style::tokens(ui.ctx());
                ui.label(&prompt.intro);
                ui.add_space(t.spacing.s);
                for (permission, summary, reason) in &prompt.permissions {
                    ui.strong(permission);
                    ui.label(summary);
                    ui.weak(format!("Reason given: {reason}"));
                    ui.add_space(t.spacing.s);
                }
                if !prompt.programs.is_empty() {
                    ui.strong("Programs it starts");
                    for program in &prompt.programs {
                        ui.label(program);
                    }
                    ui.add_space(t.spacing.s);
                }
                ui.weak(if prompt.optional {
                    "The extension works without this. You can withdraw it on the same page."
                } else {
                    "The reasons come from the extension itself. You can withdraw these \
                     permissions by turning the extension off."
                });
            },
            |ui| {
                if ui.button("Allow").clicked() {
                    answer = Some(true);
                }
                if components::safe_button(ui, "Don't Allow").clicked() {
                    answer = Some(false);
                }
            },
        );
        if shown.escape {
            answer = Some(false);
        }
        if let Some(allow) = answer {
            self.extensions.answer_consent(&mut self.ide, allow);
        }
    }
}

/// Draw one prompt; the answer, once given. A refusal offers only Close.
fn package_prompt(ctx: &egui::Context, id: &str, prompt: &PackagePrompt) -> Option<bool> {
    let mut answer = None;
    let shown = components::dialog(
        ctx,
        egui::Id::unique(id),
        &prompt.title,
        |ui| {
            let t = style::tokens(ui.ctx());
            let c = style::colors(ui.ctx());
            if let Some(reason) = &prompt.refused {
                ui.colored_label(c.error, reason);
                ui.add_space(t.spacing.s);
            }
            ui.label(&prompt.intro);
            ui.add_space(t.spacing.s);
            egui::ScrollArea::vertical()
                .max_height(t.sizes.list_short * 2.0)
                .show(ui, |ui| {
                    for (heading, lines) in &prompt.sections {
                        ui.strong(heading);
                        for line in lines {
                            ui.label(line);
                        }
                        ui.add_space(t.spacing.s);
                    }
                });
            for note in &prompt.notes {
                ui.weak(note);
            }
        },
        |ui| {
            if prompt.refused.is_some() {
                if components::safe_button(ui, "Close").clicked() {
                    answer = Some(false);
                }
                return;
            }
            if ui.button(prompt.confirm).clicked() {
                answer = Some(true);
            }
            if components::safe_button(ui, "Cancel").clicked() {
                answer = Some(false);
            }
        },
    );
    if shown.escape {
        answer = Some(false);
    }
    answer
}

fn list_toolbar(ui: &mut egui::Ui, pane: &Pane, acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    ui.horizontal(|ui| {
        let buttons = 4.0; // not a size: how many buttons follow the field
        let tools = buttons * (t.sizes.icon_button + ui.spacing().item_spacing.x);
        let mut query = pane.list.query.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut query)
                .hint_text("Search")
                .desired_width((ui.available_width() - tools).max(t.sizes.field_narrow / 2.0)),
        );
        let field = field.on_hover_text("Type @ to filter, such as @enabled");
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search extensions"));
        if field.changed() {
            acts.push(Act::Query(query));
        }
        let sort = icons::button(ui, Icon::Filter, "Sort and filter by author or publisher");
        egui::Popup::menu(&sort).show(|ui| {
            ui.weak("Sort by");
            let current = pane.sort();
            for key in ide_core::extensions::view::sort_keys() {
                if ui
                    .add(egui::Button::selectable(current == key, sort_label(key)))
                    .clicked()
                {
                    acts.push(Act::Sort(key));
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button("Author", |ui| {
                for author in &pane.authors {
                    let mut on = pane.has_author(author);
                    if ui.checkbox(&mut on, author).clicked() {
                        acts.push(Act::Author(author.clone()));
                    }
                }
            });
            ui.menu_button("Publisher", |ui| {
                for publisher in &pane.publishers {
                    let mut on = pane.has_publisher(publisher);
                    if ui.checkbox(&mut on, publisher).clicked() {
                        acts.push(Act::Publisher(publisher.clone()));
                    }
                }
            });
        });
        if icons::button_enabled(ui, Icon::Close, "Clear filters", pane.filtered()).clicked() {
            acts.push(Act::Clear);
        }
        if icons::button(ui, Icon::Layers, "Extension profiles").clicked() {
            acts.push(Act::Profiles);
        }
        if icons::button(ui, Icon::Plus, "Install extension from file").clicked() {
            acts.push(Act::Install);
        }
    });
}

fn chip_row(ui: &mut egui::Ui, pane: &Pane, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.y = style::spacing(ui.ctx()).xs;
        for chip in pane.chips() {
            let text = format!("{} {}", chip.label, chip.count);
            let r = ui.add(egui::Button::new(&text).selected(chip.on).small());
            let name = format!("Filter: {}, {} extensions", chip.label, chip.count);
            let on = chip.on;
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
            if r.clicked() {
                acts.push(Act::Toggle(chip.kind.clone()));
            }
        }
    });
}

fn extension_list(ui: &mut egui::Ui, pane: &mut Pane, height: f32, acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let rows = pane.rows().to_vec();
    if rows.is_empty() {
        ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
            ui.weak("No extensions match.");
        });
        return;
    }
    let selected = pane.selected_row().map(|r| r.id.clone());
    let anchor = pane.anchor_row().map(|r| r.id.clone());
    let restore = std::mem::take(&mut pane.scroll_to_anchor);
    let focus_key = egui::Id::unique("sorite-extensions-focus-selected");
    let focus = ui.ctx().data_mut(|d| d.remove_temp::<bool>(focus_key)) == Some(true);
    let mut first_visible = None;
    egui::ScrollArea::vertical()
        .id_salt("extensions-list")
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let clip = ui.clip_rect();
            for (i, row) in rows.iter().enumerate() {
                let is_selected = selected.as_deref() == Some(row.id.as_str());
                let tab_stop = is_selected || (selected.is_none() && i == 0);
                let status = row.status.status.label();
                let name = format!(
                    "{} {}, {}, {}",
                    row.name,
                    row.version,
                    trust_label(row.trust),
                    status
                );
                let r = components::tree_row(
                    ui,
                    ui.make_persistent_id(("extension-row", &row.id)),
                    t.sizes.row * 2.0,
                    &name,
                    1,
                    None,
                    is_selected,
                    tab_stop,
                );
                if first_visible.is_none() && r.rect.bottom() > clip.top() {
                    first_visible = Some(row.id.clone());
                }
                if restore && anchor.as_deref() == Some(row.id.as_str()) {
                    ui.scroll_to_rect(r.rect, Some(egui::Align::TOP));
                }
                if focus && is_selected {
                    r.response.request_focus();
                    ui.scroll_to_rect(r.rect, None);
                }
                let text = r.rect.shrink2(egui::vec2(t.spacing.s, t.spacing.s * 0.5));
                let painter = ui.painter_at(r.rect);
                let badge = trust_label(row.trust);
                let badge_font = egui::TextStyle::Small.resolve(ui.style());
                let badge_galley =
                    painter.layout_no_wrap(badge.to_owned(), badge_font.clone(), c.muted);
                let badge_rect = egui::Rect::from_min_size(
                    egui::pos2(text.right() - badge_galley.size().x, text.top()),
                    badge_galley.size(),
                )
                .expand2(egui::vec2(t.spacing.xs, 0.0));
                painter.rect_stroke(
                    badge_rect,
                    style::radius(t.shape.radius),
                    egui::Stroke::new(t.shape.border, c.border),
                    egui::StrokeKind::Inside,
                );
                painter.galley(
                    badge_rect.min + egui::vec2(t.spacing.xs, 0.0),
                    badge_galley,
                    c.muted,
                );
                let strong = if ext::is_problem(row.status.status) {
                    c.warning
                } else {
                    ui.visuals().text_color()
                };
                painter
                    .with_clip_rect(text.with_max_x(badge_rect.left() - t.spacing.xs))
                    .text(
                        egui::pos2(text.left(), text.top()),
                        egui::Align2::LEFT_TOP,
                        &row.name,
                        egui::TextStyle::Body.resolve(ui.style()),
                        strong,
                    );
                let below = ui.text_style_height(&egui::TextStyle::Body) + t.spacing.xs;
                painter.text(
                    egui::pos2(text.left(), text.top() + below),
                    egui::Align2::LEFT_TOP,
                    row_detail(row),
                    badge_font,
                    c.muted,
                );
                let response = match &row.status.reason {
                    Some(reason) => r.response.on_hover_text(reason),
                    None => r.response,
                };
                if response.clicked() {
                    acts.push(Act::Select(row.id.clone()));
                }
                if let Some(key) = r.key {
                    use crate::components::TreeKey as K;
                    match key {
                        K::Down => acts.push(Act::Step(1)),
                        K::Up => acts.push(Act::Step(-1)),
                        _ => {}
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(focus_key, true));
                }
            }
        });
    if !restore {
        pane.set_anchor(first_visible.as_deref());
    }
}

fn details_pane(
    ui: &mut egui::Ui,
    details: &ExtensionDetails,
    enablement: Option<&EnablementView>,
    diagnostics: Option<&Diagnostics>,
    appearance_notes: &[String],
    programs: Option<&ext::OptionalPrograms>,
    acts: &mut Vec<Act>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let row = &details.row;
    egui::ScrollArea::vertical()
        .id_salt("extension-details")
        .auto_shrink(false)
        .show(ui, |ui| {
            let heading = ui.heading(&row.name);
            let name = row.name.clone();
            heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &name));
            let mut line = vec![row.id.clone()];
            if !row.version.is_empty() {
                line.push(row.version.clone());
            }
            if !row.publisher.is_empty() {
                line.push(row.publisher.clone());
            }
            line.push(trust_label(row.trust).to_owned());
            ui.weak(line.join(" \u{00b7} "));
            let status = row.status.status;
            let colour = if ext::is_problem(status) {
                c.warning
            } else {
                ui.visuals().text_color()
            };
            ui.colored_label(colour, status.label());
            if let Some(reason) = &row.status.reason {
                ui.weak(reason);
            }
            ui.horizontal(|ui| {
                let enabled = status != Status::Disabled;
                let label = if enabled { "Disable" } else { "Enable" };
                let r = ui.button(label);
                let name = format!("{label} {}", row.name);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if r.clicked() {
                    acts.push(Act::Enable(row.id.clone(), !enabled));
                }
                if row.has_settings
                    && icons::button(ui, Icon::Settings, &format!("Settings of {}", row.name))
                        .clicked()
                {
                    acts.push(Act::Settings(row.id.clone()));
                }
                if status == Status::AwaitingPermissions
                    && ui.button("Review Permissions…").clicked()
                {
                    acts.push(Act::Review(row.id.clone()));
                }
                if !matches!(details.origin, Origin::BuiltIn) {
                    let r = ui.button("Remove…");
                    let name = format!("Remove {}", row.name);
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                    if r.clicked() {
                        acts.push(Act::Remove(row.id.clone()));
                    }
                }
            });
            if !details.description.is_empty() {
                ui.add_space(t.spacing.s);
                ui.label(&details.description);
            }
            if let Some(e) = enablement {
                section(ui, "Enablement", false, |ui| {
                    enablement_section(ui, &row.id, &row.name, e, acts);
                });
            }
            section(ui, "Permissions", details.permissions.is_empty(), |ui| {
                let granted: Vec<&String> = details
                    .granted
                    .first()
                    .map(|(_, g)| g.iter().collect())
                    .unwrap_or_default();
                for (permission, reason) in &details.permissions {
                    let state = if granted.contains(&permission) {
                        "granted here"
                    } else {
                        "not granted here"
                    };
                    ui.label(format!("{permission} ({state})"));
                    ui.weak(format!("Reason given: {reason}"));
                }
                for (workspace, permissions) in details.granted.iter().skip(1) {
                    let place = if workspace.is_empty() {
                        "with no folder open"
                    } else {
                        workspace
                    };
                    ui.weak(format!("Granted in {place}: {}", permissions.join(", ")));
                }
            });
            if let Some(programs) = programs {
                section(ui, "Optional Programs", false, |ui| {
                    optional_programs(ui, &row.id, programs, acts);
                });
            }
            let deps_empty = details.requires.is_empty()
                && details.dependents.is_empty()
                && details.conflicts.is_empty();
            section(ui, "Dependencies", deps_empty, |ui| {
                for dep in &details.requires {
                    let version = dep.version.as_deref().unwrap_or("any version");
                    let state = if dep.satisfied {
                        "enabled"
                    } else {
                        "missing or off"
                    };
                    ui.label(format!("Requires {} {version} ({state})", dep.id));
                }
                for dependent in &details.dependents {
                    ui.label(format!("Required by {dependent}"));
                }
                for conflict in &details.conflicts {
                    ui.label(format!("Conflicts with {conflict}"));
                }
            });
            section(ui, "Contributes", details.contributions.is_empty(), |ui| {
                for (kind, count) in &details.contributions {
                    ui.label(format!("{kind}: {count}"));
                }
            });
            section(ui, "Activation", details.activation.is_empty(), |ui| {
                for event in &details.activation {
                    ui.label(event);
                }
            });
            if let Some(d) = diagnostics {
                section(ui, "Diagnostics", false, |ui| {
                    for note in appearance_notes {
                        ui.colored_label(c.warning, note);
                    }
                    diagnostics_section(ui, d);
                });
            }
            section(ui, "Provenance", false, |ui| {
                components::protected_area(ui, |ui| {
                    let c = style::colors(ui.ctx());
                    match &details.origin {
                        Origin::BuiltIn => {
                            ui.label("Compiled into this build");
                        }
                        Origin::Folder {
                            location,
                            digest,
                            package,
                            ..
                        } => {
                            ui.label(format!("Folder {}", location.display()));
                            if let Some(p) = package {
                                ui.label(format!("Installed from {}", p.file));
                                ui.weak(format!("Package digest {}", p.digest));
                                if p.manifest != *digest {
                                    ui.colored_label(c.warning, "Changed since it was installed");
                                }
                            }
                            ui.weak(format!("Manifest digest {digest}"));
                        }
                        Origin::Unreadable { location } => {
                            ui.label(match location {
                                Some(l) => format!("Unreadable manifest in {}", l.display()),
                                None => "Unreadable manifest".to_owned(),
                            });
                        }
                    }
                    ui.weak(match &details.signer {
                        Some(signer) => format!("Signed by {signer}"),
                        None => "Not signed (signing is not available yet)".to_owned(),
                    });
                    if let Some(license) = &details.license {
                        ui.label(format!("Licence {license}"));
                    }
                    if let Some(repository) = &details.repository {
                        ui.weak(repository);
                    }
                    if let Some(homepage) = &details.homepage {
                        ui.weak(homepage);
                    }
                    for note in &details.notes {
                        ui.colored_label(c.warning, note);
                    }
                })
            });
        });
}

/// Programs the extension works without: what they are, and the person's
/// answer for this workspace.
fn optional_programs(
    ui: &mut egui::Ui,
    id: &str,
    programs: &ext::OptionalPrograms,
    acts: &mut Vec<Act>,
) {
    for line in &programs.lines {
        ui.label(line);
    }
    if programs.allowed {
        ui.weak("Allowed in this workspace.");
        if ui.button("Withdraw").clicked() {
            acts.push(Act::Withdraw(id.to_owned()));
        }
    } else {
        ui.weak("The extension works without it.");
        let allow = ui.add_enabled(programs.found, egui::Button::new("Allow…"));
        if allow.clicked() {
            acts.push(Act::Review(id.to_owned()));
        }
    }
}

/// What the extension runs now and its bounded history (EM-014).
fn diagnostics_section(ui: &mut egui::Ui, d: &Diagnostics) {
    let c = style::colors(ui.ctx());
    for line in ext::activity_lines(d) {
        ui.label(line);
    }
    for line in ext::usage_lines(d) {
        ui.weak(line);
    }
    let code = ext::code_lines(d);
    for (problem, line) in code.ours {
        if problem {
            ui.colored_label(c.warning, line);
        } else {
            ui.label(line);
        }
    }
    if !code.theirs.is_empty() {
        ui.weak("What the extension itself noted, in its own words:");
        for line in code.theirs {
            ui.monospace(line);
        }
    }
    let now = std::time::SystemTime::now();
    ui.weak(if d.history.is_empty() {
        "Nothing has happened to it since Sorite started."
    } else {
        "Newest first, since Sorite started:"
    });
    for event in &d.history {
        let text = ext::event_text(event, now);
        if event.kind.is_problem() {
            ui.colored_label(c.warning, text);
        } else {
            ui.label(text);
        }
    }
    if d.dropped > 0 {
        ui.weak(format!("{} older events are no longer kept.", d.dropped));
    }
}

/// Where the extension is enabled (EM-012): what decided it, any
/// restriction, and the global and workspace preferences.
fn enablement_section(
    ui: &mut egui::Ui,
    id: &str,
    name: &str,
    e: &EnablementView,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    let summary = ext::enablement_summary(e);
    if e.restriction.is_some() {
        ui.colored_label(c.warning, summary);
    } else {
        ui.label(summary);
    }
    let default = if e.default { "enabled" } else { "disabled" };
    let global_default = format!("{default} by default");
    let workspace_default = match e.global {
        Some(true) => "enabled in all workspaces".to_owned(),
        Some(false) => "disabled in all workspaces".to_owned(),
        None => global_default.clone(),
    };
    let rows = [
        (
            EnablementScope::Global,
            "All workspaces",
            e.global,
            global_default,
        ),
        (
            EnablementScope::Workspace,
            "This workspace",
            e.workspace,
            workspace_default,
        ),
    ];
    // Label above control: the pane never widens the tool window.
    for (scope, label, value, default) in rows {
        ui.label(label);
        let usable = scope == EnablementScope::Global || e.has_workspace;
        ui.add_enabled_ui(usable, |ui| {
            let combo = egui::ComboBox::from_id_salt(("extension-scope", id, label))
                .width(ui.available_width())
                .truncate()
                .selected_text(ext::preference_label(value, &default))
                .show_ui(ui, |ui| {
                    for choice in ext::PREFERENCE_CHOICES {
                        if ui
                            .selectable_label(
                                choice == value,
                                ext::preference_label(choice, &default),
                            )
                            .clicked()
                            && choice != value
                        {
                            acts.push(Act::Preference(id.to_owned(), scope, choice));
                        }
                    }
                });
            let a11y = format!("{label} preference for {name}");
            combo
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &a11y));
        });
    }
    if !e.has_workspace {
        ui.weak("Open a folder to set a preference for it.");
    }
    ui.weak("Kept in your settings, never in the workspace. Restrictions such as permissions and compatibility still apply.");
}

/// A collapsible section of the details pane (open by default).
fn section(ui: &mut egui::Ui, title: &str, empty: bool, body: impl FnOnce(&mut egui::Ui)) {
    if empty {
        return;
    }
    egui::CollapsingHeader::new(title)
        .default_open(true)
        .show(ui, body);
}

/// One setting: its title, control, description, source, reset and any
/// refusal.
fn setting_field(
    ui: &mut egui::Ui,
    pane: &Pane,
    field: &SettingView,
    background: ide_core::theme::Rgba,
    acts: &mut Vec<SetAct>,
) {
    let c = style::colors(ui.ctx());
    let writable = pane.write_layer(field).is_some();
    ui.horizontal_wrapped(|ui| {
        ui.label(&field.title);
        let source = layer_label(&field.source);
        let r = ui.weak(format!("({source})"));
        let name = format!("{} is set in: {source}", field.title);
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
        if field.source != ide_core::extensions::settings::SettingLayer::Default {
            let r = ui.small_button("Reset");
            let name = format!("Reset {}", field.title);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if r.clicked() {
                acts.push(SetAct::Reset(field.id.clone()));
            }
        }
    });
    ui.add_enabled_ui(writable, |ui| match &field.control {
        SettingControl::Toggle => {
            let mut on = matches!(field.value, SettingData::Bool(true));
            let r = ui.checkbox(&mut on, "On");
            let name = field.title.clone();
            r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &name));
            if r.changed() {
                acts.push(SetAct::Set(field.id.clone(), SettingData::Bool(on)));
            }
        }
        SettingControl::Number {
            min,
            max,
            step,
            slider,
        } => {
            let mut n = match field.value {
                SettingData::Integer(n) => n,
                _ => *min,
            };
            let r = if *slider {
                ui.add(egui::Slider::new(&mut n, *min..=*max).step_by(*step as f64))
            } else {
                ui.add(
                    egui::DragValue::new(&mut n)
                        .range(*min..=*max)
                        .speed(*step as f64),
                )
            };
            let name = field.title.clone();
            let v = n as f64;
            r.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::SpinButton, true, &name);
                info.value = Some(v);
                info
            });
            // One write when the drag ends (or per key step), not per frame.
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                acts.push(SetAct::Set(field.id.clone(), SettingData::Integer(n)));
            }
        }
        SettingControl::Text { .. } => {
            text_entry(ui, pane, field, &field.title, acts);
        }
        SettingControl::Choice { values, labels } => {
            let current = match &field.value {
                SettingData::Text(v) => v.clone(),
                _ => String::new(),
            };
            let shown = values
                .iter()
                .position(|v| *v == current)
                .and_then(|i| labels.get(i))
                .cloned()
                .unwrap_or(current.clone());
            let combo = egui::ComboBox::from_id_salt(("extension-setting", &field.key))
                .selected_text(&shown)
                .width(
                    style::sizes(ui.ctx())
                        .field_narrow
                        .min(ui.available_width()),
                )
                .show_ui(ui, |ui| {
                    for (value, label) in values.iter().zip(labels) {
                        if ui.selectable_label(*value == current, label).clicked() {
                            acts.push(SetAct::Set(
                                field.id.clone(),
                                SettingData::Text(value.clone()),
                            ));
                        }
                    }
                });
            let name = format!("{}: {shown}", field.title);
            combo
                .response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
        }
        SettingControl::List {
            max_items,
            reorderable,
            ..
        } => {
            let items = list_value(field);
            list_editor(
                ui,
                field,
                &items,
                *max_items,
                *reorderable,
                0,
                false,
                None,
                acts,
            );
        }
        SettingControl::Colour => {
            let value = match &field.value {
                SettingData::Text(v) => v.clone(),
                _ => String::new(),
            };
            let note = contrast_note(&value, background);
            ui.horizontal(|ui| {
                if let Some(colour) = colour_button(ui, &value, &field.title, note.as_deref()) {
                    acts.push(SetAct::Set(field.id.clone(), SettingData::Text(colour)));
                }
                text_entry(ui, pane, field, &format!("{} (hex)", field.title), acts);
            });
            low_contrast(ui, note.as_deref());
        }
        SettingControl::ColourSequence { min, max } => {
            let items = list_value(field);
            list_editor(
                ui,
                field,
                &items,
                *max,
                true,
                *min,
                true,
                Some(background),
                acts,
            );
        }
    });
    if !field.description.is_empty() {
        ui.weak(&field.description);
    }
    if !field.roles.is_empty() {
        ui.weak("Saved as your appearance colours for this theme's roles.");
    }
    if let Some(note) = &field.note {
        ui.colored_label(c.warning, note);
    }
    if let Some(message) = pane.settings.messages.get(&field.id) {
        let r = ui.colored_label(c.error, message);
        let text = format!("{}: {message}", field.title);
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    }
}

fn list_value(field: &SettingView) -> Vec<String> {
    match &field.value {
        SettingData::List(items) => items.clone(),
        _ => Vec::new(),
    }
}

/// A one-line text entry, committed on Enter or when focus leaves it.
fn text_entry(
    ui: &mut egui::Ui,
    pane: &Pane,
    field: &SettingView,
    name: &str,
    acts: &mut Vec<SetAct>,
) {
    let stored = match &field.value {
        SettingData::Text(v) => v.clone(),
        SettingData::Integer(n) => n.to_string(),
        _ => String::new(),
    };
    let mut text = pane
        .settings
        .drafts
        .get(&field.id)
        .cloned()
        .unwrap_or(stored);
    let width = style::sizes(ui.ctx())
        .field_narrow
        .min(ui.available_width());
    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(width));
    let label = name.to_owned();
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &label));
    if r.changed() {
        acts.push(SetAct::Draft(field.id.clone(), text));
    }
    if r.lost_focus() && pane.settings.drafts.contains_key(&field.id) {
        acts.push(SetAct::Commit(field.id.clone()));
    }
}

/// A swatch that opens a colour picker; the picked colour as `#rrggbb`.
/// Its name carries the value and, when known, the contrast note (shown
/// on hover too).
fn colour_button(ui: &mut egui::Ui, value: &str, name: &str, note: Option<&str>) -> Option<String> {
    let parsed = ide_core::theme::Rgba::parse(value).unwrap_or(ide_core::theme::Rgba::rgb(0, 0, 0)); // not a size: black when the value is not a colour
    let [r, g, b, _] = parsed.0;
    let mut colour = egui::Color32::from_rgb(r, g, b); // not a size: a setting's value
    let mut response = ui.color_edit_button_srgba(&mut colour);
    let label = match note {
        Some(note) => format!("{name}: {value}. {note}"),
        None => format!("{name}: {value}"),
    };
    response.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, &label));
    if let Some(note) = note {
        response = response.on_hover_text(note);
    }
    // Committed when the picker closes, not per drag frame.
    (response.changed() && !response.dragged())
        .then(|| format!("#{:02x}{:02x}{:02x}", colour.r(), colour.g(), colour.b()))
}

/// A low contrast note, shown below the colour (every note is in the
/// swatch's name and tooltip).
fn low_contrast(ui: &mut egui::Ui, note: Option<&str>) {
    if let Some(note) = note.filter(|n| n.ends_with("(low)")) {
        ui.colored_label(style::colors(ui.ctx()).warning, note);
    }
}

/// A list or colour sequence: each item with its entry, Move Up/Down
/// (keyboard reordering), Remove; Add at the end.
#[allow(clippy::too_many_arguments)]
fn list_editor(
    ui: &mut egui::Ui,
    field: &SettingView,
    items: &[String],
    max: usize,
    reorderable: bool,
    min: usize,
    colours: bool,
    background: Option<ide_core::theme::Rgba>,
    acts: &mut Vec<SetAct>,
) {
    let set = |items: Vec<String>| SetAct::Set(field.id.clone(), SettingData::List(items));
    for (i, item) in items.iter().enumerate() {
        let n = i + 1;
        let item_name = if colours {
            format!("{} colour {n}", field.title)
        } else {
            format!("{} item {n}", field.title)
        };
        let note = background.and_then(|b| contrast_note(item, b));
        ui.horizontal(|ui| {
            if colours && let Some(colour) = colour_button(ui, item, &item_name, note.as_deref()) {
                let mut next = items.to_vec();
                next[i] = colour;
                acts.push(set(next));
            }
            let mut text = item.clone();
            // The entry takes what the buttons leave, so the tool window
            // keeps its width.
            let buttons = if reorderable { 3.0 } else { 1.0 }; // not a size: a count
            let side = style::sizes(ui.ctx()).icon_button + ui.spacing().item_spacing.x;
            let width = (ui.available_width() - buttons * side).max(side);
            let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(width));
            let label = item_name.clone();
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &label));
            // Typed items are committed when the entry is left: the list
            // as typed is kept in egui's memory until then.
            let key = egui::Id::unique(("extension-list-item", &field.key, i));
            if r.changed() {
                ui.ctx().data_mut(|d| d.insert_temp(key, text.clone()));
            }
            if r.lost_focus()
                && let Some(typed) = ui.ctx().data_mut(|d| d.remove_temp::<String>(key))
            {
                let mut next = items.to_vec();
                next[i] = typed;
                acts.push(set(next));
            }
            if reorderable {
                if icons::button_enabled(ui, Icon::Up, &format!("Move {item_name} up"), i > 0)
                    .clicked()
                {
                    let mut next = items.to_vec();
                    next.swap(i, i - 1);
                    acts.push(set(next));
                }
                if icons::button_enabled(
                    ui,
                    Icon::Down,
                    &format!("Move {item_name} down"),
                    i + 1 < items.len(),
                )
                .clicked()
                {
                    let mut next = items.to_vec();
                    next.swap(i, i + 1);
                    acts.push(set(next));
                }
            }
            if icons::button_enabled(
                ui,
                Icon::Minus,
                &format!("Remove {item_name}"),
                items.len() > min,
            )
            .clicked()
            {
                let mut next = items.to_vec();
                next.remove(i);
                acts.push(set(next));
            }
        });
        low_contrast(ui, note.as_deref());
    }
    if items.len() < max {
        let label = if colours { "Add Colour" } else { "Add Item" };
        let r = ui.small_button(label);
        let name = format!("{label} to {}", field.title);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        if r.clicked() {
            let mut next = items.to_vec();
            next.push(if colours {
                items.last().cloned().unwrap_or_else(|| "#808080".into())
            } else {
                String::new()
            });
            acts.push(set(next));
        }
    }
}

/// The provider's sample with its decorations, in the editor font.
fn preview_block(ui: &mut egui::Ui, ide: &ide_core::Ide, preview: &ext::Preview) {
    use ide_core::contracts::decorations::ComputedKind;
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let heading = ui.strong("Preview");
    heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Preview"));
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let chars: Vec<char> = preview.text.chars().collect();
    let mut colours: Vec<Option<egui::Color32>> = vec![None; chars.len()];
    let role_colour = |name: &str| {
        ide.colour_role(name).map(|rgba| {
            let [r, g, b, a] = rgba.0;
            egui::Color32::from_rgba_unmultiplied(r, g, b, a) // not a size: a theme role's colour
        })
    };
    let mut guides = Vec::new();
    for d in &preview.decorations {
        let colour = match &d.kind {
            ComputedKind::Foreground(role) => role_colour(&role.name()),
            ComputedKind::Error => Some(c.error),
            // Settings previews show an extension's own decorations.
            ComputedKind::Syntax(_)
            | ComputedKind::MixedIndentation
            | ComputedKind::Marker { .. }
            | ComputedKind::Swatch { .. }
            | ComputedKind::Picture { .. }
            | ComputedKind::Explained { .. }
            | ComputedKind::Suspect { .. } => None,
            ComputedKind::Guide {
                column,
                role,
                opacity,
                ..
            } => {
                let line = chars[..d.range.start.min(chars.len())]
                    .iter()
                    .filter(|ch| **ch == '\n')
                    .count();
                if let Some(colour) = role_colour(&role.name()) {
                    guides.push((
                        line,
                        *column,
                        colour.gamma_multiply(f32::from(*opacity) / 100.0), // not a size: percent
                    ));
                }
                None
            }
        };
        if let Some(colour) = colour {
            for slot in colours
                .iter_mut()
                .take(d.range.end.min(chars.len()))
                .skip(d.range.start)
            {
                *slot = Some(colour);
            }
        }
    }
    let mut job = egui::text::LayoutJob::default();
    for (ch, colour) in chars.iter().zip(&colours) {
        let mut buf = [0u8; 4];
        job.append(
            ch.encode_utf8(&mut buf),
            0.0,
            egui::TextFormat::simple(font.clone(), colour.unwrap_or(c.text)),
        );
    }
    let frame = egui::Frame::new()
        .fill(c.editor)
        .stroke(egui::Stroke::new(t.shape.border, c.border))
        .inner_margin(t.spacing.s);
    // The sample scrolls sideways in a narrow tool window rather than
    // widening it.
    egui::ScrollArea::horizontal()
        .id_salt("extension-settings-preview")
        .show(ui, |ui| {
            frame.show(ui, |ui| {
                let galley = ui.painter().layout_job(job);
                let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
                let char_w = ui.fonts_mut(|f| f.glyph_width(&font, 'x'));
                let line_h = ui.fonts_mut(|f| f.row_height(&font));
                for (line, column, colour) in guides {
                    let x = rect.left() + column as f32 * char_w;
                    let y = rect.top() + line as f32 * line_h;
                    ui.painter().line_segment(
                        [egui::pos2(x, y), egui::pos2(x, y + line_h)],
                        egui::Stroke::new(t.shape.border, colour),
                    );
                }
                ui.painter().galley(rect.min, galley, c.text);
                response.widget_info(|| {
                    WidgetInfo::labeled(
                        Role::Image,
                        true,
                        "Preview of the sample with these settings",
                    )
                });
            })
        });
    ui.weak(format!(
        "Sample {} code; it updates as you change settings.",
        preview.language
    ));
}
