//! Explain Number (P4E-040): the popup that opens at a number's hint, or
//! with the command at the caret. What a number can mean is
//! `ide_workbench::model::numbers`.

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::numbers::{EXTENSION, Explained, explain};

use super::SoriteApp;
use crate::{icons, style};

/// The open popup.
pub(crate) struct Popup {
    pub number: Explained,
    /// None until the editor has said where the caret is.
    pub at: Option<egui::Pos2>,
    /// The first Copy has the focus once, when the popup opens.
    focused: bool,
}

impl SoriteApp {
    /// Explain Number: what stands at the caret.
    pub(super) fn explain_number_at_caret(&mut self) {
        let on = self
            .ide
            .extensions()
            .get(EXTENSION)
            .is_some_and(|r| r.is_enabled());
        if !on {
            self.notify(Notice::Info(
                "Turn on Literal Hints in Extensions to have numbers explained".into(),
            ));
            return;
        }
        let caret = self
            .active()
            .and_then(|doc| Some((doc, self.ide.document(doc)?.selection.head)));
        let shown = caret.is_some_and(|(doc, offset)| self.explain_number_at(doc, offset, None));
        if !shown {
            self.notify(Notice::Info(
                "There is no whole number or date with a time at the caret".into(),
            ));
        }
    }

    /// Open the popup for the number at `offset` of `doc`.
    pub(super) fn explain_number_at(
        &mut self,
        doc: DocumentId,
        offset: usize,
        at: Option<egui::Pos2>,
    ) -> bool {
        self.number_popup = explain(&self.ide, doc, offset).map(|number| Popup {
            number,
            at,
            focused: false,
        });
        self.number_popup.is_some()
    }

    /// The open popup: a line for each reading, with Copy. Escape and Close
    /// close it.
    pub(super) fn show_number_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.number_popup.as_mut() else {
            return;
        };
        let doc = popup.number.doc;
        if active != Some(doc) {
            self.number_popup = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        egui::Area::new(egui::Id::unique("sorite-number"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let title = ui.strong(&popup.number.source);
                        title.widget_info(|| {
                            WidgetInfo::labeled(Role::Heading, true, &popup.number.source)
                        });
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    egui::Grid::new("sorite-number-readings").show(ui, |ui| {
                        for (name, text) in &popup.number.readings {
                            ui.weak(*name);
                            ui.label(text);
                            let copy = ui.small_button("Copy");
                            copy.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, format!("Copy {text}"))
                            });
                            if !popup.focused {
                                copy.request_focus();
                                popup.focused = true;
                            }
                            if copy.clicked() {
                                ui.copy_text(text.clone());
                            }
                            ui.end_row();
                        }
                    });
                });
            });
        if close {
            self.number_popup = None;
            self.views.entry(doc).or_default().request_focus = true;
        }
    }
}
