//! The Paste Special dialog (P4E-051): the ways to paste what the
//! clipboard holds, with a look at each before it is chosen.

use std::sync::Arc;

use eframe::egui;
use ide_core::smart_paste::{PASTE, Way, Ways};

use super::regex_play_ui::said;
use super::{Dialog, Notice, SoriteApp};
use crate::style;
use crate::workflows::{self, Picked, Picker};

/// Lines and characters of a way that are shown.
const MAX_LINES: usize = 200;
const MAX_CHARS: usize = 400;

impl SoriteApp {
    /// Carry out the command of Smart Paste. Returns whether `id` was it.
    pub(super) fn run_smart_paste_command(&mut self, id: &str) -> bool {
        if id != PASTE {
            return false;
        }
        match crate::clipboard::system_text() {
            Ok(text) => self.paste_special(text),
            Err(why) => self.notify(Notice::Warning(format!(
                "Could not read the clipboard: {why}"
            ))),
        }
        true
    }

    pub(super) fn paste_special(&mut self, text: String) {
        let asked = match self.active() {
            Some(doc) => self.ide.ask_paste(doc, text),
            None => Err("There is no open file.".into()),
        };
        if let Err(why) = asked {
            self.notify(Notice::Info(why));
        }
    }

    /// Show the ways to paste once they are there.
    pub(super) fn follow_smart_paste(&mut self) {
        if let Some(ways) = self.ide.paste_ways()
            && self.dialog.is_none()
        {
            let ways = Arc::clone(ways);
            self.dialog = Some(Dialog::Paste(ways, Picker::default()));
        }
    }

    pub(super) fn paste_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        ways: Arc<Ways>,
        mut picker: Picker,
    ) -> Option<Dialog> {
        let fits = |way: &&Way| {
            picker.query.is_empty()
                || ide_core::search::fuzzy_score(&picker.query, &way.name).is_some()
        };
        let all = ways.ways.iter().enumerate();
        let shown: Vec<(usize, &Way)> = all.filter(|(_, way)| fits(way)).collect();
        let names: Vec<String> = shown.iter().map(|(_, way)| way.name.clone()).collect();
        let mut picked = Picked::Nothing;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.strong("Paste Special");
            picked = workflows::picker(ui, &mut picker, "Filter ways to paste", &names);
            let c = style::colors(ui.ctx());
            for why in &ways.missing {
                said(ui, c.warning, why);
            }
            if let Some((_, way)) = shown.get(picker.selected) {
                ui.separator();
                for note in &way.notes {
                    said(ui, c.warning, note);
                }
                look(ui, &ways.before, way.text());
            }
        });
        match picked {
            Picked::Chosen(at) => {
                match self.ide.paste_way(shown[at].0) {
                    Ok(()) => self.views.entry(ways.doc).or_default().scroll_to_caret = true,
                    Err(why) => self.notify(Notice::Warning(why)),
                }
                self.views.entry(ways.doc).or_default().request_focus = true;
                None
            }
            Picked::Cancelled => {
                self.ide.forget_paste();
                self.views.entry(ways.doc).or_default().request_focus = true;
                None
            }
            Picked::Nothing => Some(Dialog::Paste(ways, picker)),
        }
    }
}

/// The beginning of a text that can be pasted, after `before`.
pub(super) fn look(ui: &mut egui::Ui, before: &str, text: &str) {
    let c = style::colors(ui.ctx());
    egui::ScrollArea::both()
        .id_salt("paste-look")
        .max_height(style::sizes(ui.ctx()).list)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut lines = text.split('\n');
            for (number, line) in lines.by_ref().take(MAX_LINES).enumerate() {
                let before = if number == 0 { before } else { "" };
                let short: String = line.chars().take(MAX_CHARS).collect();
                let cut = short.len() < line.len();
                let short = format!("{before}{short}");
                let text = if cut { short + "…" } else { short };
                let text = text.replace('\t', "    ");
                ui.add(egui::Label::new(egui::RichText::new(text).monospace()).extend());
            }
            let more = lines.count();
            if more > 0 {
                ui.colored_label(c.muted, format!("{more} more lines"));
            }
        });
}
