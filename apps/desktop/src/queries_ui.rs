//! The LINQ Inspector tool window (ADR 0108 stage 2): draws the
//! toolkit-free model of `ide_workbench::model::queries` and forwards
//! clicks. Drawing asks no server for anything.

use eframe::egui;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::queries::{Go, Model};

use crate::icons;
use crate::style;

/// Draw the window. Returns what the person asked for.
pub fn show(ui: &mut egui::Ui, model: &Model) -> Option<Go> {
    let c = style::colors(ui.ctx());
    let mut go = None;
    ui.horizontal(|ui| {
        ui.strong(&model.file);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::button(ui, Icon::Close, "Close LINQ Inspector").clicked() {
                go = Some(Go::Close);
            }
            if icons::button(ui, Icon::Refresh, "Refresh Queries").clicked() {
                go = Some(Go::Refresh);
            }
            if model.waiting {
                ui.spinner();
            }
        });
    });
    if model.approximate {
        ui.colored_label(c.warning, &model.basis);
    } else {
        ui.weak(&model.basis);
    }
    for warning in &model.warnings {
        ui.colored_label(c.warning, warning);
    }
    if let Some(empty) = model.empty {
        ui.weak(empty);
    }
    egui::ScrollArea::vertical()
        .id_salt("queries")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, row) in model.rows.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(&row.title).clicked() {
                            go = Some(Go::Open(row.at.clone()));
                        }
                        if !row.source.is_empty() {
                            ui.weak(&row.source);
                        }
                    });
                    ui.strong(row.outcome);
                    ui.indent("steps", |ui| {
                        for step in &row.steps {
                            ui.horizontal_wrapped(|ui| {
                                if ui.link(&step.name).on_hover_text(&step.basis).clicked() {
                                    go = Some(Go::Open(step.at.clone()));
                                }
                                ui.label(step.execution);
                                if !step.result.is_empty() {
                                    ui.weak(&step.result);
                                }
                            });
                        }
                    });
                    for note in &row.notes {
                        ui.weak(*note);
                    }
                });
            }
        });
    go
}
