//! The Profiles page of the Extensions tool window (P4-035), drawn over
//! `ide_workbench::model::extension_profiles`: what suits the workspace
//! with why, every profile, and the person's own profile files.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::extension_scopes::EnablementScope;
use ide_workbench::model::extension_profiles::{ProfilesPage, Row};
use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::{icons, style};

/// What a frame of the page asks for, applied after drawing.
enum Act {
    Choose(String, bool),
    Scope(EnablementScope),
    TurnOn,
    PutAway(String, bool),
    ShowAgain,
    Permissions(String),
    Refresh,
    Import,
    Export,
    Dismiss,
}

impl SoriteApp {
    pub(super) fn show_extension_profiles(&mut self) {
        self.show_view("extensions");
        self.extensions.open_profiles(&mut self.ide);
    }

    pub(super) fn extension_profiles_page(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        draw(ui, &self.extensions.profiles, &mut acts);
        let pane = &mut self.extensions;
        let changed = !acts.is_empty();
        for act in acts {
            match act {
                Act::Choose(id, on) => pane.profiles.choose(&id, on),
                Act::Scope(scope) => pane.profiles.scope = scope,
                Act::TurnOn => pane.turn_on_profiles(&mut self.ide),
                Act::PutAway(id, for_good) => {
                    pane.profiles.put_away(&mut self.ide, &id, for_good);
                }
                Act::ShowAgain => pane.profiles.show_again(&mut self.ide),
                Act::Permissions(id) => pane.review_permissions(&self.ide, &id),
                Act::Refresh => self.ide.request_extension_suggestions(),
                Act::Import => {
                    if let Some(file) = rfd::FileDialog::new()
                        .set_title("Import Extension Profile")
                        .add_filter("Extension profile", &["toml"])
                        .pick_file()
                    {
                        pane.profiles.check_import(&self.ide, &file);
                    }
                }
                Act::Export => {
                    if let Some(file) = rfd::FileDialog::new()
                        .set_title("Export Extensions as Profile")
                        .add_filter("Extension profile", &["toml"])
                        .set_file_name("My Extensions.toml")
                        .save_file()
                    {
                        pane.profiles.export(&self.ide, &file);
                    }
                }
                Act::Dismiss => pane.profiles.message = None,
            }
        }
        if changed {
            pane.stale();
            pane.refresh(&self.ide);
        }
    }
}

fn draw(ui: &mut egui::Ui, page: &ProfilesPage, acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let view = &page.view;
    if let Some((text, problem)) = &page.message {
        ui.horizontal_wrapped(|ui| {
            if *problem {
                ui.colored_label(c.error, text);
            } else {
                ui.label(text);
            }
            if icons::button(ui, Icon::Close, "Dismiss message").clicked() {
                acts.push(Act::Dismiss);
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Import…").clicked() {
            acts.push(Act::Import);
        }
        let export = ui.button("Export…").on_hover_text(
            "Write the names of the extensions you turned on to a file others can import",
        );
        if export.clicked() {
            acts.push(Act::Export);
        }
        if icons::button_enabled(ui, Icon::Refresh, "Look again", !view.reading).clicked() {
            acts.push(Act::Refresh);
        }
        if view.reading {
            ui.spinner();
            ui.weak("Reading the workspace…");
        }
    });
    ui.separator();
    // The choice and its button stay in sight below the lists.
    egui::Panel::bottom("extension-profiles-confirm")
        .resizable(false)
        .show(ui, |ui| {
            ui.add_space(t.spacing.s);
            confirm_row(ui, page, acts);
            ui.add_space(t.spacing.s);
        });
    egui::ScrollArea::vertical()
        .id_salt("extension-profiles")
        .auto_shrink(false)
        .show(ui, |ui| {
            for_workspace(ui, page, acts);
            for (kind, profiles) in &view.groups {
                ui.add_space(t.spacing.m);
                heading(ui, kind);
                for p in profiles {
                    let title = format!("{} \u{00b7} {}", p.name, p.summary);
                    egui::CollapsingHeader::new(title)
                        .id_salt(("extension-profile", &p.id))
                        .show(ui, |ui| {
                            if !p.purpose.is_empty() {
                                ui.weak(&p.purpose);
                            }
                            for row in &p.rows {
                                extension_row(ui, page, row, false, acts);
                            }
                        });
                }
            }
        });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    let r = ui.strong(text);
    let text = text.to_owned();
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &text));
}

fn for_workspace(ui: &mut egui::Ui, page: &ProfilesPage, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    let view = &page.view;
    if !view.has_workspace {
        ui.weak("Open a folder to see which extensions suit it.");
        return;
    }
    heading(ui, "For this workspace");
    if !view.ready {
        return;
    }
    if view.suggested.is_empty() {
        ui.weak("Nothing to turn on: what suits this workspace is on, or was put away.");
    }
    for row in &view.suggested {
        extension_row(ui, page, row, true, acts);
    }
    if !view.gaps.is_empty() {
        egui::CollapsingHeader::new(format!("Not known ({})", view.gaps.len()))
            .id_salt("extension-profiles-gaps")
            .show(ui, |ui| {
                for gap in &view.gaps {
                    ui.colored_label(c.warning, gap);
                }
            });
    }
    if !view.found.is_empty() {
        egui::CollapsingHeader::new(format!("What was found ({})", view.found.len()))
            .id_salt("extension-profiles-found")
            .show(ui, |ui| {
                for line in &view.found {
                    ui.label(line);
                }
            });
    }
    if !view.others.is_empty() {
        egui::CollapsingHeader::new(format!("On, optional or missing ({})", view.others.len()))
            .id_salt("extension-profiles-others")
            .show(ui, |ui| {
                for row in &view.others {
                    extension_row(ui, page, row, false, acts);
                }
            });
    }
    if !view.excluded.is_empty() {
        ui.weak(format!(
            "This repository asks not to suggest: {}.",
            view.excluded.join(", ")
        ));
    }
    if !view.put_away.is_empty() {
        egui::CollapsingHeader::new(format!("Put away ({})", view.put_away.len()))
            .id_salt("extension-profiles-away")
            .show(ui, |ui| {
                for row in &view.put_away {
                    extension_row(ui, page, row, false, acts);
                }
                if ui.button("Suggest Them Again").clicked() {
                    acts.push(Act::ShowAgain);
                }
            });
    }
}

fn extension_row(
    ui: &mut egui::Ui,
    page: &ProfilesPage,
    row: &Row,
    suggestion: bool,
    acts: &mut Vec<Act>,
) {
    let t = style::tokens(ui.ctx());
    ui.horizontal(|ui| {
        if row.can_turn_on {
            let mut on = page.chosen.contains(&row.id);
            let r = ui.checkbox(&mut on, egui::RichText::new(&row.name).strong());
            let name = format!("Select {}, {}", row.name, row.summary);
            r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &name));
            if r.clicked() {
                acts.push(Act::Choose(row.id.clone(), on));
            }
        } else {
            ui.strong(&row.name);
        }
        ui.weak(&row.summary);
        if suggestion {
            let more = icons::button(ui, Icon::More, &format!("More for {}", row.name));
            egui::Popup::menu(&more).show(|ui| {
                if ui.button("Dismiss").clicked() {
                    acts.push(Act::PutAway(row.id.clone(), false));
                }
                if ui.button("Don't Suggest Here Again").clicked() {
                    acts.push(Act::PutAway(row.id.clone(), true));
                }
            });
        }
    });
    ui.indent(("extension-row", &row.id), |ui| {
        for reason in &row.reasons {
            ui.label(reason);
        }
        for note in &row.notes {
            ui.weak(note);
        }
        if row.awaiting && ui.button("Review Permissions…").clicked() {
            acts.push(Act::Permissions(row.id.clone()));
        }
    });
    ui.add_space(t.spacing.s);
}

fn confirm_row(ui: &mut egui::Ui, page: &ProfilesPage, acts: &mut Vec<Act>) {
    let t = style::tokens(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        let label = |scope| match scope {
            EnablementScope::Workspace => "This workspace",
            _ => "All workspaces",
        };
        let combo = egui::ComboBox::from_id_salt("extension-profiles-scope")
            .selected_text(label(page.scope))
            .width(t.sizes.field_narrow)
            .show_ui(ui, |ui| {
                for scope in [EnablementScope::Workspace, EnablementScope::Global] {
                    let usable = scope == EnablementScope::Global || page.view.has_workspace;
                    let choice = egui::Button::selectable(page.scope == scope, label(scope));
                    if ui.add_enabled(usable, choice).clicked() {
                        acts.push(Act::Scope(scope));
                    }
                }
            });
        let name = format!("Turn on for: {}", label(page.scope));
        combo
            .response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &name));
        if ui
            .add_enabled(
                !page.chosen.is_empty(),
                egui::Button::new(page.confirm_label()),
            )
            .clicked()
        {
            acts.push(Act::TurnOn);
        }
    });
}
