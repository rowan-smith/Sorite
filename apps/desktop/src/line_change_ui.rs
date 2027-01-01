//! Who changed a line last (Git Lens, P4E-034): the popup that opens from
//! the note at the end of the line, or with the command at the caret. What
//! it says is `ide_workbench::model::line_change`.

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_workbench::model::diff::Page as DiffPage;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::line_change::{EXTENSION, LineChange, line_change};
use ide_workbench::model::vcs_history::{format_time, full_time};

use super::SoriteApp;
use crate::{icons, style};

/// The open popup.
pub(crate) struct Popup {
    pub doc: DocumentId,
    /// 0-based.
    line: usize,
    /// The text it was opened for: an edit closes it.
    revision: u64,
    /// None until the editor has said where the caret is.
    pub at: Option<egui::Pos2>,
    /// Its first button has the focus once, when it can be pressed.
    focused: bool,
}

enum Do {
    Compare,
    History,
    SymbolHistory,
    Copy,
    Open(String),
}

impl SoriteApp {
    /// Show Who Changed the Line, for the line of the caret.
    pub(super) fn show_line_change_at_caret(&mut self) {
        let extension = self.ide.extensions().get(EXTENSION);
        if !extension.is_some_and(|r| r.is_enabled()) {
            self.notify(Notice::Info(
                "Turn on Git Lens in Extensions to see who changed a line".into(),
            ));
            return;
        }
        if let Some(doc) = self.active() {
            self.show_line_change(doc, None);
        }
    }

    /// Open the popup for the line of the caret of `doc`.
    pub(super) fn show_line_change(&mut self, doc: DocumentId, at: Option<egui::Pos2>) {
        self.ide.follow_last_change(doc);
        self.line_change = self.ide.document(doc).map(|d| Popup {
            doc,
            line: d
                .text
                .char_to_line(d.selection.head.min(d.text.len_chars())),
            revision: d.revision().0,
            at,
            focused: false,
        });
    }

    /// The open popup. Escape and Close close it.
    pub(super) fn show_line_change_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.line_change.as_mut() else {
            return;
        };
        let (doc, line) = (popup.doc, popup.line);
        let current = self.ide.document(doc).map(|d| d.revision().0);
        if active != Some(doc) || current != Some(popup.revision) {
            self.line_change = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let change = line_change(&self.ide, doc, line);
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut action = None;
        egui::Area::new(egui::Id::unique("sorite-line-change"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(t.sizes.left_panel * 2.0);
                    ui.horizontal(|ui| {
                        let title = format!("Last change of line {}", line + 1);
                        let heading = ui.strong(&title);
                        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    ui.separator();
                    body(ui, &change, &mut popup.focused, &mut action);
                });
            });
        match (action, change) {
            (
                Some(action),
                LineChange::Revision {
                    repo_root,
                    revision,
                    ..
                },
            ) => match action {
                Do::Compare => {
                    close = true;
                    match self.ide.vcs_compare_last_change(&revision) {
                        Ok(id) => {
                            let title = format!("{} change", revision.short_id);
                            self.show_fixed_comparison(
                                id,
                                DiffPage::fixed(revision.path.clone(), title),
                            );
                        }
                        Err(why) => {
                            self.notify(Notice::Warning(format!("Could not compare: {why}")));
                        }
                    }
                }
                Do::History => {
                    close = true;
                    self.show_revision(&repo_root, revision.id.clone());
                }
                Do::SymbolHistory => {
                    close = true;
                    self.show_symbol_history();
                }
                Do::Copy => ctx.copy_text(revision.id.clone()),
                Do::Open(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            },
            _ if close => self.views.entry(doc).or_default().request_focus = true,
            _ => {}
        }
        if close {
            self.line_change = None;
        }
    }
}

/// What is known, and what can be done with it.
fn body(ui: &mut egui::Ui, change: &LineChange, focused: &mut bool, action: &mut Option<Do>) {
    let (revision, reviews) = match change {
        LineChange::Revision {
            revision, reviews, ..
        } => (revision, reviews),
        LineChange::Uncommitted => {
            ui.label("Saved, and in no commit yet.");
            return;
        }
        LineChange::Unsaved => {
            ui.label("Not saved yet.");
            return;
        }
        LineChange::Reading => {
            ui.label("Reading the history…");
            return;
        }
        LineChange::Unknown(why) => {
            ui.label(format!("Nothing is known of this line: {why}."));
            return;
        }
    };
    if revision.cut_off {
        ui.label("The history of this copy begins with this commit. The line is from it or from an earlier one, perhaps by someone else.");
    }
    ui.label(&revision.subject);
    let now = super::vcs_history_ui::now();
    ui.weak(format!(
        "{}, {} ({})",
        revision.author,
        format_time(revision.time, now),
        full_time(revision.time),
    ));
    ui.horizontal(|ui| {
        ui.monospace(&revision.short_id);
        let copy = ui.small_button("Copy");
        copy.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Copy the commit's id"));
        if copy.clicked() {
            *action = Some(Do::Copy);
        }
        for (label, url) in reviews {
            if ui.link(label).on_hover_text(url).clicked() {
                *action = Some(Do::Open(url.clone()));
            }
        }
    });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let compare = ui.button("Show the Change");
        if !*focused {
            compare.request_focus();
            *focused = true;
        }
        if compare.clicked() {
            *action = Some(Do::Compare);
        }
        if ui.button("Show in History").clicked() {
            *action = Some(Do::History);
        }
        if ui.button("History of the Symbol").clicked() {
            *action = Some(Do::SymbolHistory);
        }
    });
}
