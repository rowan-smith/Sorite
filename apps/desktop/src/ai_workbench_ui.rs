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
use ide_core::conversation_store::{ConversationId, ExportFormat};
use ide_workbench::model::sessions::{self, Indicator, SessionRow};

use super::{Dialog, SoriteApp};
use crate::style;

/// The instance token of the new-conversation tab.
pub(crate) const DRAFT: &str = "new";

/// What the person asked for in a conversation tab this frame.
enum TabAct {
    Send,
    Earlier,
    Open(ide_workbench::model::ai::AnswerLink),
    Model(Option<String>),
    Reference,
    Run(ide_core::ai::run::RunId, RunAct),
}

/// A run button: each opens or answers first-party chrome.
#[derive(Clone, Copy)]
enum RunAct {
    Approve,
    Decline,
    Review,
    Stop,
}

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

    /// Draw conversation tab `token` (a conversation id, or [`DRAFT`] for
    /// a new conversation) in editor pane `pane`.
    pub(super) fn conversation_tab(&mut self, ui: &mut egui::Ui, token: &str, pane: usize) {
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::ConversationTab)
        {
            ui.weak(err);
            return;
        }
        if token == DRAFT {
            self.draft_tab(ui);
            return;
        }
        let Some(id) = ConversationId::parse(token) else {
            ui.weak("This conversation does not exist.");
            return;
        };
        let tab = self.conversations.tab(&id);
        tab.refresh(&mut self.ide, &id);
        if tab.gone {
            ui.weak("This conversation was deleted.");
            return;
        }
        let cost = tab_cost(&mut self.ide, tab.model.as_deref());
        let mut acts = Vec::new();
        let c = style::colors(ui.ctx());
        // Header: title and model.
        ui.horizontal(|ui| {
            let heading = ui.heading(&tab.title);
            let title = tab.title.clone();
            heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                model_picker(ui, &self.ide, tab.model.as_deref(), &mut acts);
            });
        });
        if let Some(problem) = &tab.problem {
            ui.colored_label(c.warning, problem);
        }
        // The run: its state, and buttons that open first-party dialogs.
        if let (Some(run), Some(agent)) = (tab.run, tab.agent.as_ref()) {
            run_panel(ui, run, agent, tab.live, &mut acts);
        }
        // The composer at the bottom.
        egui::Panel::bottom(egui::IdSalt::new(("conversation-composer", token)))
            .resizable(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                ui.separator();
                composer(ui, &mut tab.composer, cost, tab.live, &mut acts);
            });
        if tab.loaded_from > 0 && ui.small_button("Show earlier messages").clicked() {
            acts.push(TabAct::Earlier);
        }
        if !tab.links.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Files:").color(c.muted));
                for link in &tab.links {
                    if ui.link(&link.label).clicked() {
                        acts.push(TabAct::Open(link.clone()));
                    }
                }
            });
        }
        let theme = self.ide.theme().clone();
        let font_size = self.ide.settings().font_size;
        let (view, follow) = self
            .conversation_texts
            .entry(token.to_owned())
            .or_insert_with(|| {
                let mut v = crate::text_view::new_view();
                v.set_wrap(true);
                (v, true)
            });
        let mut shown = Some(std::mem::replace(view, crate::text_view::new_view()));
        let opened = super::ai_ui::transcript(
            ui,
            &mut self.editor,
            &mut shown,
            &tab.transcript,
            "Conversation",
            pane,
            follow,
            &theme,
            font_size,
        );
        if let Some(v) = shown {
            *view = v;
        }
        // Ctrl+click on a path: only a link the core offers opens.
        if let Some(ide_workbench::model::terminal::LinkTarget::File { path, line, .. }) = opened {
            let wanted = path.trim_start_matches("./");
            if let Some(link) = tab.links.iter().find(|l| {
                l.label.split(':').next() == Some(wanted)
                    && (line.is_none() || l.line == line.map(|n| n as usize))
            }) {
                acts.push(TabAct::Open(link.clone()));
            }
        }
        for act in acts {
            self.tab_act(&id, act);
        }
    }

    /// A new conversation: it exists once its first prompt is sent.
    fn draft_tab(&mut self, ui: &mut egui::Ui) {
        let heading = ui.heading("New Conversation");
        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "New Conversation"));
        ui.label("Describe what the agent should do. It first proposes a plan; nothing from your workspace is sent until you approve it. Changes are proposals you review.");
        let cost = tab_cost(&mut self.ide, None);
        let mut acts = Vec::new();
        composer(ui, &mut self.conversations.draft, cost, false, &mut acts);
        for act in acts {
            match act {
                TabAct::Send => self.send_draft(),
                TabAct::Reference => {
                    let ide = &self.ide;
                    if let Err(err) = self.conversations.draft.insert_reference(ide) {
                        self.notify(Notice::Info(err));
                    }
                }
                _ => {}
            }
        }
    }

    fn send_draft(&mut self) {
        let draft = &self.conversations.draft;
        let Some(prompt) = draft.prompt() else {
            return;
        };
        let (writes, accept) = (draft.writes, draft.accept_unknown_cost);
        match self.ide.conversation_new_run(&prompt, writes, accept) {
            Ok((id, _)) => {
                self.conversations.draft = Default::default();
                self.close_draft_tabs();
                if let Err(err) =
                    self.open_contributed_tab(ai_workbench::CONVERSATION_TAB, id.as_str())
                {
                    self.notify(Notice::Info(err));
                }
            }
            Err(refusal) => self.notify(Notice::Info(refusal.to_string())),
        }
    }

    /// Close the new-conversation tab wherever it is open.
    fn close_draft_tabs(&mut self) {
        let drafts: Vec<_> = self
            .contributed_tabs
            .open_tabs()
            .filter(|t| {
                self.contributed_tabs.type_of(*t) == Some(ai_workbench::CONVERSATION_TAB)
                    && self.contributed_tabs.token_of(*t) == Some(DRAFT)
            })
            .collect();
        for tab in drafts {
            for group in 0..self.shell.groups.groups.len() {
                if self.shell.groups.groups[group]
                    .tabs
                    .contains(&ide_workbench::model::shell::TabKey::Contributed(tab))
                {
                    self.close_contributed_tab(group, tab, true);
                    break;
                }
            }
        }
    }

    fn tab_act(&mut self, id: &ConversationId, act: TabAct) {
        use super::ai_ui::Act;
        match act {
            TabAct::Send => self.send_in_conversation(id),
            TabAct::Earlier => {
                let tab = self.conversations.tab(id);
                tab.earlier(&mut self.ide, id);
            }
            TabAct::Open(link) => self.ai_act(Act::Open(link)),
            TabAct::Model(model) => {
                if let Err(err) = self.ide.conversation_set_model(id, model.as_deref()) {
                    self.notify(Notice::Warning(err));
                }
            }
            TabAct::Reference => {
                let ide = &self.ide;
                let result = self.conversations.tab(id).composer.insert_reference(ide);
                if let Err(err) = result {
                    self.notify(Notice::Info(err));
                }
            }
            TabAct::Run(run, what) => {
                // The run's dialogs act on the focused run: focus it first.
                // Each dialog checks again that what it shows is current.
                if let Err(err) = self.ide.ai_mut().agent_focus(run) {
                    self.notify(Notice::Info(err));
                    return;
                }
                self.ai_act(match what {
                    RunAct::Approve => Act::AgentApprove,
                    RunAct::Decline => Act::AgentDecline,
                    RunAct::Review => Act::AgentReview,
                    RunAct::Stop => Act::AgentStop,
                });
            }
        }
    }

    fn send_in_conversation(&mut self, id: &ConversationId) {
        let composer = &self.conversations.tab(id).composer;
        let Some(prompt) = composer.prompt() else {
            return;
        };
        let (writes, accept) = (composer.writes, composer.accept_unknown_cost);
        match self.ide.conversation_run(id, &prompt, writes, accept) {
            Ok(_) => {
                let tab = self.conversations.tab(id);
                tab.composer.input.clear();
                if let Some((_, follow)) = self.conversation_texts.get_mut(id.as_str()) {
                    *follow = true;
                }
            }
            Err(ide_core::ai_session::agent_runs::StartRefusal::History { destination, turns }) => {
                self.dialog = Some(Dialog::ConfirmConversationHistory {
                    id: id.clone(),
                    destination,
                    turns,
                });
            }
            Err(refusal) => self.notify(Notice::Info(refusal.to_string())),
        }
    }

    /// The person agreed in the dialog: remember it and send.
    pub(super) fn allow_conversation_history(&mut self, id: &ConversationId, destination: &str) {
        match self.ide.conversation_allow_history(id, destination) {
            Ok(()) => self.send_in_conversation(id),
            Err(err) => self.notify(Notice::Warning(err)),
        }
    }

    /// The strip title of a conversation tab, while its state is known.
    pub(super) fn conversation_strip_title(
        &self,
        tab: ide_workbench::model::contributed_tabs::ContributedTab,
    ) -> Option<String> {
        if self.contributed_tabs.type_of(tab) != Some(ai_workbench::CONVERSATION_TAB) {
            return None;
        }
        let token = self.contributed_tabs.token_of(tab)?;
        if token == DRAFT {
            return Some("New Conversation".into());
        }
        let id = ConversationId::parse(token)?;
        let state = self.conversations.get(&id)?;
        (!state.title.is_empty()).then(|| state.strip_title())
    }

    /// A conversation tab closed: forget what it showed. Its runs go on.
    pub(super) fn conversation_tab_closed(
        &mut self,
        tab: ide_workbench::model::contributed_tabs::ContributedTab,
    ) {
        if self.contributed_tabs.type_of(tab) != Some(ai_workbench::CONVERSATION_TAB) {
            return;
        }
        if let Some(token) = self.contributed_tabs.token_of(tab).map(str::to_owned) {
            self.conversation_texts.remove(&token);
            if let Some(id) = ConversationId::parse(&token) {
                self.conversations.close(&id);
            }
        }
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
            _ => {
                if let Err(err) = self.open_contributed_tab(ai_workbench::CONVERSATION_TAB, DRAFT) {
                    self.notify(Notice::Info(err));
                }
            }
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

/// Whether the cost of a run with `model` can be calculated (`None`: no
/// model for agents is set up).
fn tab_cost(ide: &mut ide_core::Ide, model: Option<&str>) -> Option<bool> {
    ide.with_ai(|ai, ide| ai.agent_cost_known_to(ide, model))
}

/// The conversation's model: the agent route, or a configured model.
fn model_picker(
    ui: &mut egui::Ui,
    ide: &ide_core::Ide,
    current: Option<&str>,
    acts: &mut Vec<TabAct>,
) {
    let shown = current.unwrap_or("Agent model (default)");
    let r = egui::ComboBox::from_id_salt("conversation-model")
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(current.is_none(), "Agent model (default)")
                .clicked()
                && current.is_some()
            {
                acts.push(TabAct::Model(None));
            }
            for choice in ide.ai_models().unwrap_or_default() {
                let name = format!("{}/{}", choice.provider, choice.model);
                let on = current == Some(name.as_str());
                if ui.selectable_label(on, &name).clicked() && !on {
                    acts.push(TabAct::Model(Some(name)));
                }
            }
        });
    r.response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Model"));
}

/// The newest run's state, with buttons that open first-party chrome.
/// The run's own text (plan, activity) is in the transcript, never here.
fn run_panel(
    ui: &mut egui::Ui,
    run: ide_core::ai::run::RunId,
    agent: &ide_workbench::model::ai::AgentView,
    live: bool,
    acts: &mut Vec<TabAct>,
) {
    use ide_workbench::model::ai::Waiting;
    let c = style::colors(ui.ctx());
    let r = ui.label(format!("Agent: {}", agent.step));
    let step = agent.step.clone();
    r.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, "Agent state");
        info.current_text_value = Some(step.clone());
        info
    });
    ui.label(egui::RichText::new(&agent.progress).color(c.muted));
    ui.horizontal(|ui| {
        match &agent.waiting {
            Waiting::Plan => {
                ui.colored_label(c.warning, "Waiting for your approval");
                if ui.button("Review Plan…").clicked() {
                    acts.push(TabAct::Run(run, RunAct::Approve));
                }
            }
            Waiting::Task { .. } => {
                ui.colored_label(c.warning, "Waiting for your approval");
                if ui.button("Review Task…").clicked() {
                    acts.push(TabAct::Run(run, RunAct::Approve));
                }
                if ui.button("Decline").clicked() {
                    acts.push(TabAct::Run(run, RunAct::Decline));
                }
            }
            Waiting::Review => {
                ui.colored_label(c.warning, "Changes proposed");
                if ui.button("Review Proposal").clicked() {
                    acts.push(TabAct::Run(run, RunAct::Review));
                }
            }
            Waiting::Working => {
                ui.spinner();
            }
            Waiting::Nothing => {}
        }
        if live && ui.button("Stop").clicked() {
            acts.push(TabAct::Run(run, RunAct::Stop));
        }
    });
    ui.separator();
}

/// The prompt, its options and Send (Ctrl+Enter).
fn composer(
    ui: &mut egui::Ui,
    composer: &mut ide_workbench::model::conversation::Composer,
    cost: Option<bool>,
    live: bool,
    acts: &mut Vec<TabAct>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut composer.reference)
                .hint_text("path/in/folder")
                .desired_width(style::sizes(ui.ctx()).field_narrow),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "File to reference"));
        if ui.small_button("Reference File").clicked() || enter {
            acts.push(TabAct::Reference);
        }
    });
    let r = ui.add(
        egui::TextEdit::multiline(&mut composer.input)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text("Ask the agent…"),
    );
    let send_keys = r.has_focus()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
    r.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Message"));
    match cost {
        Some(false) => {
            ui.checkbox(
                &mut composer.accept_unknown_cost,
                "I accept that the cost of this run cannot be calculated",
            );
        }
        Some(true) => {}
        None => {
            ui.colored_label(
                c.warning,
                "The agent needs an `agent` route in the [ai] settings, or a model marked as supporting tools.",
            );
        }
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut composer.writes, "May propose changes");
        let can = composer.prompt().is_some()
            && !live
            && cost.is_some_and(|known| known || composer.accept_unknown_cost);
        let send = ui.add_enabled(can, egui::Button::new("Send"));
        if send.clicked() || (send_keys && can) {
            acts.push(TabAct::Send);
        }
        if live {
            ui.weak("A run of this conversation is working.");
        }
    });
}
