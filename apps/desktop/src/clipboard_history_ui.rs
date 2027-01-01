//! Paste from History (P4E-043): the texts that were copied in an editor,
//! with a look at each before it is pasted.

use eframe::egui::{self, Key, Modifiers};
use ide_core::clipboard_history::{CLEAR, Clip, PASTE};

use super::regex_play_ui::said;
use super::{Dialog, Notice, SoriteApp, editor_host};
use crate::style;
use crate::workflows::{self, Picked, Picker};

/// Characters of a text in the list.
const MAX_NAME: usize = 80;

const PIN: egui::KeyboardShortcut = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const REMOVE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Delete);

/// The row of a text: its first line, or only how long it is.
fn name(clip: &Clip, hidden: bool) -> String {
    let lines = clip.text.lines().count();
    let mut all = Vec::new();
    if clip.pinned {
        all.push("Pinned".to_owned());
    }
    if hidden {
        all.push(format!("{} characters", clip.text.chars().count()));
    } else {
        let line = clip.text.lines().map(str::trim).find(|l| !l.is_empty());
        let line = line.unwrap_or_default();
        let short: String = line.chars().take(MAX_NAME).collect();
        let more = if short.len() < line.len() { "…" } else { "" };
        all.push(format!("{short}{more}"));
    }
    if lines > 1 {
        all.push(format!("{lines} lines"));
    }
    all.push(clip.from.clone());
    all.join(" · ")
}

impl SoriteApp {
    /// Carry out a command of Clipboard History. Returns whether `id` was
    /// one.
    pub(super) fn run_clipboard_history_command(&mut self, id: &str) -> bool {
        match id {
            CLEAR => self.ide.clear_clips(),
            PASTE if self.active().is_none() => {
                self.notify(Notice::Info("There is no open file.".into()));
            }
            PASTE => self.dialog = Some(Dialog::ClipboardHistory(Picker::default())),
            _ => return false,
        }
        true
    }

    pub(super) fn clipboard_history_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut picker: Picker,
    ) -> Option<Dialog> {
        let doc = self.active()?;
        let hide = self.ide.clips_are_hidden();
        let hidden = hide && !ctx.input(|i| i.modifiers.alt);
        let query = picker.query.to_lowercase();
        // Pinned ones first, then the newest.
        let mut clips: Vec<Clip> = self.ide.clips().cloned().collect();
        clips.sort_by_key(|c| !c.pinned);
        let fits = |c: &Clip| {
            let text = c.text.to_lowercase();
            query.split_whitespace().all(|w| text.contains(w))
        };
        clips.retain(|c| query.trim().is_empty() || fits(c));
        let names: Vec<String> = clips.iter().map(|c| name(c, hidden)).collect();
        picker.selected = picker.selected.min(clips.len().saturating_sub(1));
        let chosen = clips.get(picker.selected).cloned();
        let (mut pin, mut remove) =
            ctx.input_mut(|i| (i.consume_shortcut(&PIN), i.consume_shortcut(&REMOVE)));
        let (mut clear, mut picked) = (false, Picked::Nothing);
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.strong("Paste from History");
            let c = style::colors(ui.ctx());
            if self.ide.clips().len() == 0 {
                said(
                    ui,
                    c.muted,
                    "Nothing yet. Copy or cut something in an editor.",
                );
            }
            picked = workflows::picker(ui, &mut picker, "Filter copied texts", &names);
            if let Some(why) = self.ide.clip_left_out() {
                said(ui, c.warning, why.says());
            }
            let Some(clip) = &chosen else {
                return;
            };
            ui.separator();
            if hidden {
                said(ui, c.muted, "Hold Alt to see the text.");
            } else {
                super::smart_paste_ui::look(ui, "", &clip.text);
            }
            ui.horizontal(|ui| {
                let keys = |k: &egui::KeyboardShortcut| ui.ctx().format_shortcut(k);
                let (pin_keys, remove_keys) = (keys(&PIN), keys(&REMOVE));
                let what = if clip.pinned { "Unpin" } else { "Pin" };
                pin |= ui.button(what).on_hover_text(pin_keys).clicked();
                remove |= ui.button("Remove").on_hover_text(remove_keys).clicked();
                clear = ui.button("Clear All").clicked();
            });
        });
        if let Some(clip) = &chosen {
            if remove {
                self.ide.remove_clip(clip.id);
            } else if pin && let Err(why) = self.ide.pin_clip(clip.id, !clip.pinned) {
                self.notify(Notice::Info(why));
            }
        }
        if clear {
            self.ide.clear_clips();
        }
        if matches!(picked, Picked::Nothing) {
            return Some(Dialog::ClipboardHistory(picker));
        }
        let view = self.views.entry(doc).or_default();
        view.request_focus = true;
        if let Picked::Chosen(at) = picked {
            // As a paste from the system's clipboard, which stays as it is.
            view.clipboard = Some(editor_host::Clip::Paste(clips[at].text.to_string()));
            view.scroll_to_caret = true;
        }
        None
    }
}
