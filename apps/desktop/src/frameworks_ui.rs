//! The Frameworks tool window (P4-020): draws the toolkit-free model of
//! `ide_workbench::model::frameworks` over the core's report, and
//! forwards clicks. Nothing is scanned from here except when the person
//! presses Scan Again.

use std::path::Path;

use eframe::egui;
use ide_core::frameworks::FrameworkReport;
use ide_workbench::model::frameworks::{FrameworksView, Go, LinkRow};
use ide_workbench::model::icons::Icon;

use crate::icons;
use crate::style;

/// Draw the window. Returns what the person asked for.
pub fn show(
    ui: &mut egui::Ui,
    view: &mut FrameworksView,
    report: &FrameworkReport,
    root: Option<&Path>,
) -> Option<Go> {
    let c = style::colors(ui.ctx());
    let model = view.model(report, root);
    let mut go = None;
    ui.horizontal(|ui| {
        ui.strong(&model.project);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::button(ui, Icon::Close, "Close Frameworks").clicked() {
                go = Some(Go::Close);
            }
            if model.running {
                if ui.button("Cancel").clicked() {
                    go = Some(Go::Cancel);
                }
            } else if ui.button("Scan Again").clicked() {
                go = Some(Go::Rescan);
            }
        });
    });
    ui.weak(&model.status);
    if let Some(why) = &model.truncated {
        ui.colored_label(c.warning, why);
    }
    for f in &model.frameworks {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&f.title);
            ui.weak(&f.detail);
        });
        if let Some(w) = &f.warning {
            ui.colored_label(c.warning, w);
        }
    }
    for finding in &model.findings {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(c.warning, &finding.message);
            ui.weak(format!("{} ({})", finding.rule, finding.basis));
            for &fact in &finding.facts {
                if let Some(f) = report.facts.get(fact)
                    && ui
                        .link(format!("{}:{}", f.name, f.place.line + 1))
                        .clicked()
                {
                    go = Some(Go::OpenFact(fact));
                }
            }
        });
    }
    if model.sections.is_empty() {
        return go;
    }
    ui.add(
        egui::TextEdit::singleline(&mut view.filter)
            .hint_text("Filter facts")
            .desired_width(f32::INFINITY),
    );
    let mut toggle = None;
    egui::ScrollArea::vertical()
        .id_salt("frameworks")
        .auto_shrink(false)
        .show(ui, |ui| {
            for section in &model.sections {
                let title = format!("{} ({})", section.title, section.count);
                let button = egui::Button::new(egui::RichText::new(title).strong()).frame(false);
                let response =
                    ui.add(button)
                        .on_hover_text(if section.collapsed { "Show" } else { "Hide" });
                if response.clicked() {
                    toggle = Some(section.kind);
                }
                for row in &section.rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(ui.spacing().indent);
                        if ui
                            .link(&row.name)
                            .on_hover_text(format!("Open {}", row.place))
                            .clicked()
                        {
                            go = Some(Go::OpenFact(row.fact));
                        }
                        if !row.detail.is_empty() {
                            ui.weak(&row.detail);
                        }
                        ui.weak(&row.place);
                        ui.weak(row.basis);
                        if row.runnable
                            && ui
                                .button("Add Run Configuration")
                                .on_hover_text("Fill in a run configuration to check and save")
                                .clicked()
                        {
                            go = Some(Go::AddRunConfiguration(row.fact));
                        }
                        match &row.link {
                            LinkRow::None => {}
                            LinkRow::Go { label, place } => {
                                if ui.button(label).on_hover_text(place).clicked() {
                                    go = Some(Go::OpenLink {
                                        fact: row.fact,
                                        candidate: 0,
                                    });
                                }
                            }
                            LinkRow::Ambiguous { label, places } => {
                                ui.weak(format!("{label}: {} candidates", places.len()));
                                for (i, place) in places.iter().enumerate() {
                                    if ui.link(place).clicked() {
                                        go = Some(Go::OpenLink {
                                            fact: row.fact,
                                            candidate: i,
                                        });
                                    }
                                }
                            }
                            LinkRow::Unresolved(why) => {
                                ui.weak(why);
                            }
                        }
                    });
                }
            }
        });
    if let Some(kind) = toggle {
        view.toggle(kind);
    }
    go
}
