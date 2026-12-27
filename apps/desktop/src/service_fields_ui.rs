//! Filling in what an action in Services needs, or how a file of the
//! workspace is read (DS-011). Every field comes from what the service
//! declares.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::contracts::{RunFieldKind, ServiceRunField};

use super::SoriteApp;
use super::services_ui::said;
use crate::components;
use crate::style;

/// Lines of a field with several values.
const LINES: usize = 2;

impl SoriteApp {
    pub(super) fn service_fields(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.services.view.form.take() else {
            return;
        };
        let (mut go, mut close) = (false, false);
        let labels = &mut self.labels;
        let shown = components::dialog(
            ctx,
            // Another form has another size.
            egui::Id::unique(("services-fields", &form.title)),
            &form.title.clone(),
            |ui| {
                let t = style::tokens(ui.ctx());
                let c = style::colors(ui.ctx());
                labels
                    .show(ui, &form.about, c.muted)
                    .on_hover_text(&form.about);
                for (i, f) in form.fields.clone().iter().enumerate() {
                    ui.add_space(t.spacing.s);
                    let value = form.values.entry(f.id.clone()).or_default();
                    let r = field(ui, f, value);
                    if i == 0 && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                }
                if let Some(why) = &form.error {
                    ui.add_space(t.spacing.s);
                    said(ui, why, c.error);
                }
            },
            |ui| {
                if ui.button(&form.button).clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            },
        );
        if go {
            close = form.submit(&mut self.ide);
            self.services.view.stale();
            ctx.request_repaint();
        }
        if !(close || shown.escape) {
            self.services.view.form = Some(form);
        }
    }
}

/// One field: its name, the control and what it is for.
fn field(ui: &mut egui::Ui, f: &ServiceRunField, value: &mut String) -> egui::Response {
    let named = |r: egui::Response, role: Role| {
        r.widget_info(|| WidgetInfo::labeled(role, true, &f.title));
        r
    };
    if f.kind == RunFieldKind::Flag {
        let mut on = value == "true";
        let r = ui.checkbox(&mut on, &f.title);
        *value = if on { "true".into() } else { String::new() };
        return r;
    }
    let optional = if f.required { "" } else { " (optional)" };
    ui.weak(format!("{}{optional}", f.title));
    let hint = f.hint.as_deref().unwrap_or_default();
    match f.kind {
        RunFieldKind::Choice => {
            let shown = f.values.iter().find(|v| v.id == *value);
            let r = egui::ComboBox::from_id_salt(("services-field", &f.id))
                .selected_text(shown.map_or("Not set", |v| v.title.as_str()))
                .show_ui(ui, |ui| {
                    if !f.required {
                        ui.selectable_value(value, String::new(), "Not set");
                    }
                    for v in &f.values {
                        ui.selectable_value(value, v.id.clone(), &v.title);
                    }
                })
                .response;
            named(r, Role::ComboBox)
        }
        RunFieldKind::Lines | RunFieldKind::Files => {
            let r = ui.add(
                egui::TextEdit::multiline(value)
                    .id_salt(("services-field", &f.id))
                    .desired_rows(LINES)
                    .desired_width(f32::INFINITY),
            );
            // Longer than a line, so not inside the field.
            if !hint.is_empty() {
                ui.weak(hint);
            }
            named(r, Role::TextInput)
        }
        _ => {
            let r = ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt(("services-field", &f.id))
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            named(r, Role::TextInput)
        }
    }
}
