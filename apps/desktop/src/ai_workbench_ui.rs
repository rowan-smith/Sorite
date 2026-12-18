//! The AI workbench's first-party views and commands in the native window
//! (AW-004): drawn by renderers chosen by id, offered only while the core
//! registers them (AI on). Drawing one of the views or running one of the
//! commands is the workbench's first use and activates it; restoring a
//! layout does not, because a view hidden in a restored layout is never
//! drawn.
//!
//! The Sessions window (AW-007) lists conversations from the core's
//! store; opening one opens or focuses its conversation tab and never
//! starts a run. The Agents window's contents arrive with AW-009.

use std::path::Path;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::ai_workbench::{self, ActivationCause};
use ide_core::conversation_store::{ConversationId, ExportFormat, TurnKind};
use ide_workbench::model::sessions::{self, Indicator, SessionRow};

use super::{Dialog, SoriteApp};
use crate::style;

/// Turns a conversation tab shows (the newest; AW-008 pages further).
const TAB_TURNS: usize = 50;

/// What the person asked for in the Sessions list this frame.
enum SessionAct {
    Open(ConversationId),
    Rename(ConversationId, String),
    StartRename(ConversationId, String),
    CancelRename,
    Archive(ConversationId, bool),
    Export(ConversationId, String, ExportFormat),
    Delete(ConversationId, String),
    Filters(String, bool, bool, bool),
    New,
}

fn indicator_color(ui: &egui::Ui, indicator: Indicator) -> egui::Color32 {
    let c = style::colors(ui.ctx());
    match indicator {
        Indicator::Active => c.accent,
        Indicator::NeedsApproval => c.warning,
        Indicator::Failed => c.error,
        Indicator::Interrupted | Indicator::Idle | Indicator::Completed => c.muted,
    }
}

impl SoriteApp {
    /// Draw `sorite.ai.sessions` or `sorite.ai.agents`.
    pub(super) fn ai_workbench_view(&mut self, ui: &mut egui::Ui, id: &str) {
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::View(id.to_owned()))
        {
            ui.weak(err);
            return;
        }
        if id == ai_workbench::SESSIONS_VIEW {
            self.sessions_view(ui);
            return;
        }
        ui.weak("Agent runs and their controls will be listed here.");
        if ui.button("Open AI Assistant").clicked() {
            self.show_view("ai");
        }
    }

    /// Once per frame: read the list only while it is shown.
    pub(super) fn follow_sessions(&mut self) {
        let shown = self.ide.conversations_open().is_some()
            && self.shell_view_shown(ai_workbench::SESSIONS_VIEW);
        self.sessions.follow(&mut self.ide, shown);
    }

    fn sessions_view(&mut self, ui: &mut egui::Ui) {
        self.sessions.follow(&mut self.ide, true);
        let mut acts = Vec::new();
        sessions_toolbar(ui, &self.sessions, &mut acts);
        if let Some(problem) = &self.sessions.problem {
            ui.colored_label(style::colors(ui.ctx()).warning, problem);
        }
        if self.sessions.partial {
            ui.weak("Not every conversation was searched; narrow the search.");
        }
        if self.sessions.rows.is_empty() {
            ui.add_space(style::spacing(ui.ctx()).l);
            ui.vertical_centered(|ui| {
                ui.weak(if self.sessions.query.is_empty() {
                    "No conversations yet."
                } else {
                    "No conversation matches."
                });
            });
        } else {
            let renaming = self.session_rename.clone();
            sessions_list(ui, &self.sessions.rows, renaming, &mut acts);
        }
        for act in acts {
            self.session_act(act);
        }
    }

    fn session_act(&mut self, act: SessionAct) {
        match act {
            SessionAct::Open(id) => {
                if let Err(err) =
                    self.open_contributed_tab(ai_workbench::CONVERSATION_TAB, id.as_str())
                {
                    self.notify(Notice::Info(err));
                }
            }
            SessionAct::StartRename(id, title) => self.session_rename = Some((id, title)),
            SessionAct::CancelRename => self.session_rename = None,
            SessionAct::Rename(id, title) => {
                self.session_rename = None;
                if let Err(err) = self.ide.conversation_rename(&id, &title) {
                    self.notify(Notice::Warning(err));
                }
            }
            SessionAct::Archive(id, archived) => {
                if let Err(err) = self.ide.conversation_archive(&id, archived) {
                    self.notify(Notice::Warning(err));
                }
            }
            SessionAct::Export(id, title, format) => {
                let extension = if format == ExportFormat::Json {
                    "json"
                } else {
                    "md"
                };
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(sessions::export_name(&title, extension))
                    .save_file()
                {
                    self.export_conversation_to(&id, format, &path);
                }
            }
            SessionAct::Delete(id, title) => {
                self.dialog = Some(Dialog::ConfirmDeleteConversation { id, title });
            }
            SessionAct::Filters(query, text, all, archived) => {
                self.sessions
                    .set_filters(&mut self.ide, query, text, all, archived);
            }
            SessionAct::New => {
                self.run_ai_workbench_command("sorite.ai.newConversation");
            }
        }
    }

    /// Write an export of conversation `id` to `path` (the person chose
    /// it in the save dialog).
    pub(super) fn export_conversation_to(
        &mut self,
        id: &ConversationId,
        format: ExportFormat,
        path: &Path,
    ) {
        match self.ide.conversation_export_to(id, format, path) {
            Ok(()) => self.notify(Notice::Info(format!("Exported to {}", path.display()))),
            Err(err) => self.notify(Notice::Warning(format!("Could not export: {err}"))),
        }
    }

    /// The person confirmed deleting conversation `id`.
    pub(super) fn delete_conversation(&mut self, id: &ConversationId) {
        if let Err(err) = self.ide.conversation_delete(id) {
            self.notify(Notice::Warning(err));
        }
    }

    /// Draw a conversation tab: the newest turns, read-only text (the
    /// composer, model picker and paging come with AW-008).
    pub(super) fn conversation_tab(&mut self, ui: &mut egui::Ui, token: &str) {
        let Some(id) = ConversationId::parse(token) else {
            ui.weak("This conversation does not exist.");
            return;
        };
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::ConversationTab)
        {
            ui.weak(err);
            return;
        }
        let Some(summary) = self.ide.conversation(&id) else {
            ui.weak("This conversation was deleted.");
            return;
        };
        let start = summary.turns.saturating_sub(TAB_TURNS as u32);
        let page = match self.ide.conversation_turns(&id, start, TAB_TURNS) {
            Ok(page) => page,
            Err(err) => {
                ui.colored_label(style::colors(ui.ctx()).warning, err);
                return;
            }
        };
        let heading = ui.heading(&summary.title);
        let title = summary.title.clone();
        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
        if page.start > 0 {
            ui.weak(format!("{} earlier messages not shown", page.start));
        }
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for turn in &page.turns {
                    let who = match turn.kind {
                        TurnKind::Prompt => "You",
                        TurnKind::Answer => "Assistant",
                        TurnKind::Plan => "Plan",
                        TurnKind::RunSummary => "Agent run",
                        TurnKind::Note => "Note",
                    };
                    ui.strong(who);
                    // Plain text: nothing in a turn is a control or link.
                    ui.add(egui::Label::new(turn.text.as_str()).selectable(true));
                    ui.add_space(style::spacing(ui.ctx()).s);
                }
            });
    }

    /// Carry out an AI workbench command (the core lists them only while
    /// AI is on). Returns whether `id` was one.
    pub(super) fn run_ai_workbench_command(&mut self, id: &str) -> bool {
        if !ai_workbench::COMMANDS.iter().any(|(c, _)| *c == id) {
            return false;
        }
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::Command(id.to_owned()))
        {
            self.notify(Notice::Info(err));
            return true;
        }
        match id {
            "sorite.ai.showSessions" => self.show_view(ai_workbench::SESSIONS_VIEW),
            "sorite.ai.showAgents" => self.show_view(ai_workbench::AGENTS_VIEW),
            // The conversation tab's composer arrives with AW-008; until
            // then a new conversation starts in the assistant view.
            _ => self.show_view("ai"),
        }
        true
    }
}

fn sessions_toolbar(ui: &mut egui::Ui, s: &sessions::Sessions, acts: &mut Vec<SessionAct>) {
    let (mut query, mut text, mut all, mut archived) =
        (s.query.clone(), s.search_text, s.all_workspaces, s.archived);
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.button("New Conversation").clicked() {
            acts.push(SessionAct::New);
        }
    });
    let field = ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text("Search conversations")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Search conversations"));
    changed |= field.changed();
    ui.horizontal_wrapped(|ui| {
        changed |= ui.checkbox(&mut text, "Search text").changed();
        changed |= ui.checkbox(&mut all, "All workspaces").changed();
        changed |= ui.checkbox(&mut archived, "Archived").changed();
    });
    if changed {
        acts.push(SessionAct::Filters(query, text, all, archived));
    }
    ui.separator();
}

fn sessions_list(
    ui: &mut egui::Ui,
    rows: &[SessionRow],
    renaming: Option<(ConversationId, String)>,
    acts: &mut Vec<SessionAct>,
) {
    let height = crate::components::row_height(ui) * 2.0 + style::spacing(ui.ctx()).s;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, height, rows.len(), |ui, range| {
            for row in &rows[range] {
                if let Some((id, title)) = renaming.as_ref().filter(|(id, _)| *id == row.id) {
                    let mut title = title.clone();
                    let edit = ui.add(egui::TextEdit::singleline(&mut title));
                    edit.widget_info(|| {
                        WidgetInfo::labeled(Role::TextInput, true, "Conversation title")
                    });
                    // Read the focus before keeping it: `lost_focus` reads
                    // the focus memory that `request_focus` changes.
                    let committed =
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        acts.push(SessionAct::CancelRename);
                    } else if committed {
                        acts.push(SessionAct::Rename(id.clone(), title));
                    } else {
                        edit.request_focus();
                        if edit.changed() {
                            acts.push(SessionAct::StartRename(id.clone(), title));
                        }
                    }
                    continue;
                }
                session_row(ui, row, acts);
            }
        });
}

fn session_row(ui: &mut egui::Ui, row: &SessionRow, acts: &mut Vec<SessionAct>) {
    let color = indicator_color(ui, row.indicator);
    let response = ui
        .vertical(|ui| {
            ui.horizontal(|ui| {
                // A painted dot: the bundled fonts carry no bullet glyph.
                let size = ui.text_style_height(&egui::TextStyle::Body);
                let (rect, dot) =
                    ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), size / 4.0, color);
                dot.widget_info(|| WidgetInfo::labeled(Role::Label, true, row.indicator.label()));
                let title = ui.add(
                    egui::Label::new(egui::RichText::new(&row.title).strong())
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if row.indicator == Indicator::NeedsApproval {
                    ui.colored_label(style::colors(ui.ctx()).warning, "Needs approval");
                }
                title
            })
            .inner
        })
        .inner;
    ui.weak(sessions::detail(row));
    let name = format!("{}, {}", row.title, row.indicator.label());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if response.clicked() || response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        acts.push(SessionAct::Open(row.id.clone()));
    }
    // Keyboard: Delete asks to delete; the menu opens with Shift+F10 or
    // the menu key (F2 is the editor's Rename Symbol everywhere).
    if response.has_focus()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
    {
        acts.push(SessionAct::Delete(row.id.clone(), row.title.clone()));
    }
    crate::components::context_menu(ui, &response, |ui| {
        if ui.button("Open").clicked() {
            acts.push(SessionAct::Open(row.id.clone()));
            ui.close();
        }
        if ui.button("Rename").clicked() {
            acts.push(SessionAct::StartRename(row.id.clone(), row.title.clone()));
            ui.close();
        }
        let archive = if row.archived { "Reopen" } else { "Archive" };
        if ui.button(archive).clicked() {
            acts.push(SessionAct::Archive(row.id.clone(), !row.archived));
            ui.close();
        }
        ui.menu_button("Export", |ui| {
            for (label, format) in [
                ("Markdown…", ExportFormat::Markdown),
                ("JSON…", ExportFormat::Json),
                ("Redacted Markdown…", ExportFormat::Redacted),
            ] {
                if ui.button(label).clicked() {
                    acts.push(SessionAct::Export(
                        row.id.clone(),
                        row.title.clone(),
                        format,
                    ));
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui.button("Delete…").clicked() {
            acts.push(SessionAct::Delete(row.id.clone(), row.title.clone()));
            ui.close();
        }
    });
    ui.add_space(style::spacing(ui.ctx()).s);
}

/// Menu actions for tests (the menu itself opens on a secondary click).
#[cfg(test)]
pub(super) enum TestAct {
    Rename(ConversationId, String),
    Archive(ConversationId, bool),
    Delete(ConversationId),
}

#[cfg(test)]
impl SoriteApp {
    pub(super) fn session_act_for_test(&mut self, act: TestAct) {
        let act = match act {
            TestAct::Rename(id, title) => SessionAct::Rename(id, title),
            TestAct::Archive(id, archived) => SessionAct::Archive(id, archived),
            TestAct::Delete(id) => {
                let title = self
                    .ide
                    .conversation(&id)
                    .map(|c| c.title)
                    .unwrap_or_default();
                SessionAct::Delete(id, title)
            }
        };
        self.session_act(act);
    }
}
