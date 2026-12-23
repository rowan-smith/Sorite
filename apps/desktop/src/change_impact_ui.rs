//! Change impact (P4-030) in the native workbench: a collapsible Impact
//! section in the Version Control tool window (before a commit) and in
//! the Refactoring Preview tab (before applying). The rows come from
//! `ide_workbench::model::change_impact`; the buttons run the same
//! commands as the palette. Nothing runs until the person asks, and the
//! section is offered only while the experiment is on.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::commands::ids;
use ide_workbench::model::change_impact::{ImpactRows, rows};

use super::SoriteApp;

/// Where the section is drawn: each place shows its own kind of
/// analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    VersionControl,
    Refactoring,
    /// An upgrade's impact (no Analyze button: a package's Upgrade
    /// Impact starts it).
    Dependencies,
}

/// What a click asks for (carried out after drawing).
enum Ask {
    Command(&'static str),
    Open(std::path::PathBuf, u32),
    Clear,
}

impl SoriteApp {
    /// The Impact section at `place`.
    pub(super) fn change_impact_section(&mut self, ui: &mut egui::Ui, place: Place) {
        if !self.ide.change_impact_enabled() {
            return;
        }
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let shown: Option<ImpactRows> = self.ide.change_impact().and_then(|view| {
            use ide_core::change_impact::ImpactSource as S;
            let mine = match &view.source {
                S::Refactoring => place == Place::Refactoring,
                S::Upgrade { .. } => place == Place::Dependencies,
                S::WorkingChanges | S::Revision { .. } => place == Place::VersionControl,
            };
            mine.then(|| rows(view, self.ide.affected_tests().as_ref(), root.as_deref()))
        });
        let mut ask = None;
        if place == Place::Dependencies && shown.is_none() {
            return;
        }
        let id = match place {
            Place::VersionControl => "impact-vcs",
            Place::Refactoring => "impact-refactoring",
            Place::Dependencies => "impact-dependencies",
        };
        egui::CollapsingHeader::new("Impact")
            .id_salt(id)
            .default_open(shown.is_some())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let computing = shown.as_ref().is_some_and(|s| s.computing);
                    if computing {
                        ui.spinner();
                        if ui.button("Cancel").clicked() {
                            ask = Some(Ask::Command(ids::CANCEL_CHANGE_IMPACT));
                        }
                    } else {
                        let start = match place {
                            Place::Refactoring => Some(("Analyze Impact", ids::REFACTORING_IMPACT)),
                            Place::VersionControl => {
                                Some(("Analyze Impact of Changes", ids::CHANGE_IMPACT))
                            }
                            Place::Dependencies => None,
                        };
                        if let Some((label, command)) = start
                            && ui
                            .button(label)
                            .on_hover_text("What this change may affect: changed declarations, dependents and tests. Approximate.")
                            .clicked()
                        {
                            ask = Some(Ask::Command(command));
                        }
                        if shown.is_some() && ui.button("Clear").clicked() {
                            ask = Some(Ask::Clear);
                        }
                    }
                });
                let Some(rows) = &shown else {
                    ui.weak("Not analysed. Nothing runs until you ask.");
                    return;
                };
                let heading = ui.label(&rows.heading);
                let name = rows.heading.clone();
                heading.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
                if let Some(problem) = &rows.problem {
                    ui.colored_label(crate::style::colors(ui.ctx()).warning, problem);
                }
                egui::ScrollArea::vertical()
                    .id_salt((id, "rows"))
                    .max_height(ui.available_height().max(120.0))
                    .show(ui, |ui| {
                        for section in &rows.sections {
                            ui.add_space(crate::style::spacing(ui.ctx()).s);
                            ui.strong(&section.title);
                            for row in &section.rows {
                                ui.horizontal_wrapped(|ui| {
                                    let text = if row.warn {
                                        egui::RichText::new(&row.text)
                                            .color(crate::style::colors(ui.ctx()).warning)
                                    } else {
                                        egui::RichText::new(&row.text)
                                    };
                                    if let Some((path, line)) = &row.place {
                                        if ui.link(text).clicked() {
                                            ask = Some(Ask::Open(path.clone(), *line));
                                        }
                                    } else if let Some(url) = &row.link {
                                        if ui.link(text).on_hover_text(url).clicked() {
                                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                                        }
                                    } else {
                                        ui.label(text);
                                    }
                                    if !row.basis.is_empty() {
                                        ui.weak(&row.basis);
                                    }
                                });
                            }
                            if section.more > 0 {
                                ui.weak(format!("{} more", section.more));
                            }
                        }
                    });
            });
        match ask {
            Some(Ask::Command(command)) => self.run_command(command, &ui.ctx().clone()),
            Some(Ask::Open(path, line)) => self.open_at(&path, Some(line as usize + 1)),
            Some(Ask::Clear) => self.ide.clear_change_impact(),
            None => {}
        }
    }
}
