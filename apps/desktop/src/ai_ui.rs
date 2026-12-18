//! The AI tool window (NF-020): the chat and the agent on one window,
//! drawn from `ide_workbench::model::ai`, and the AI dialogs.
//!
//! The orchestration lives in the core (`ide_core::ai_session`), shared
//! with the WebView workbench: requests are prepared and previewed exactly,
//! sent only after the person's approval (or under their scoped inline
//! opt-in), and answers are text. Edit answers and agent proposals become
//! a normal review; nothing is applied or saved without the person. Every
//! approval is a first-party dialog worded by the model, Cancel first.
//! Conversation, plans, activity and requests are documents the editor
//! view lays out; paths in answers become links only when the core's file
//! list has them.

use std::time::Instant;

use eframe::egui::{self, Key, Modifiers, Role, WidgetInfo};
use ide_ai::commands::AiCommand;
use ide_ai::registry::Purpose;
use ide_core::Notice;
use ide_core::ai_session::{AttachKind, InlineRefused, Setup};
use ide_core::keybindings::KeyChord;
use ide_editor_view::View;
use ide_workbench::model::ai::{
    self as model, AgentView, AiView, AnswerLink, Confirmation, Inputs, Look, PreviewView, Tab,
    Transcript, TranscriptSource, Waiting,
};
use ide_workbench::model::terminal::LinkTarget;

use super::{Dialog, SoriteApp, to_shortcut};
use crate::components;
use crate::editor_host::GhostText;
use crate::labels::Labels;
use crate::present::{AI_CHAT_SLOT, AI_DIALOG_SLOT, AI_LOG_SLOT};
use crate::style;
use crate::text_view;
use crate::workflows;

/// The window's text views (the conversation, the agent's log, the open
/// dialog's text), made when first shown. The conversation and the log
/// keep their end in view until the person scrolls up.
pub(crate) struct AiTexts {
    conversation: Option<View>,
    log: Option<View>,
    dialog: Option<(u64, View)>,
    follow_conversation: bool,
    follow_log: bool,
}

impl Default for AiTexts {
    fn default() -> Self {
        Self {
            conversation: None,
            log: None,
            dialog: None,
            follow_conversation: true,
            follow_log: true,
        }
    }
}

/// What an approval dialog approves. Each is checked again when confirmed:
/// a request or a step that changed meanwhile is not approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Approval {
    /// The agent's plan or the task it waits to run.
    Agent,
    Inline,
    /// Debugger sharing; the command that asked for it runs once allowed.
    Debugger(Option<AiCommand>),
}

pub(crate) enum Act {
    Send,
    Cancel,
    Retry,
    Clear,
    Attach(AttachKind),
    AttachFile,
    Remove(usize),
    Open(AnswerLink),
    EnableAi,
    DisableAi,
    AllowInline,
    StopInline,
    StopDebugger,
    AgentStart,
    AgentApprove,
    AgentDecline,
    AgentReview,
    AgentStop,
    AgentRevoke,
    AgentNew,
}

/// One accessible line of user or model text, laid out by the editor view.
fn text_line(ui: &mut egui::Ui, labels: &mut Labels, text: &str, color: egui::Color32) {
    let room = ui.available_width().max(1.0);
    let laid = labels.lay(ui.ctx(), text, color, room);
    let size = Labels::size(ui.ctx(), &laid);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    labels.paint(ui.painter(), rect.min, &laid);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
}

fn status(ui: &mut egui::Ui, text: &str, color: egui::Color32, name: &str) {
    let r = ui.label(egui::RichText::new(text).color(color));
    let name = name.to_owned();
    let text = text.to_owned();
    r.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, &name);
        info.current_text_value = Some(text.clone());
        info
    });
}

fn tab(ui: &mut egui::Ui, title: &str, on: bool) -> bool {
    let r = ui.add(egui::Button::selectable(on, title));
    r.widget_info(|| WidgetInfo::labeled(Role::Tab, true, title));
    components::mark_selected(ui, &r, on);
    r.clicked()
}

/// A transcript in the rest of `ui`, laid out by the editor view.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transcript(
    ui: &mut egui::Ui,
    host: &mut crate::editor_host::Host,
    view: &mut Option<View>,
    text: &Transcript,
    name: &str,
    slot: usize,
    follow: &mut bool,
    theme: &ide_core::theme::Theme,
    font_size: f32,
) -> Option<LinkTarget> {
    let ppp = ui.ctx().pixels_per_point();
    host.prepare(
        ppp,
        font_size,
        &ide_workbench::model::tokens::editor_theme(theme),
    );
    let t = style::tokens(ui.ctx());
    let src = TranscriptSource {
        text,
        heading: t.palette.text_strong.0,
        muted: t.palette.text_muted.0,
        code: t.palette.accent.0,
        added: t.palette.success.0,
        removed: t.palette.error.0,
    };
    let view = view.get_or_insert_with(|| {
        let mut v = text_view::new_view();
        v.set_wrap(true);
        v
    });
    let line_text = |i: usize| text.line(i).to_owned();
    text_view::show(ui, host, view, &src, &line_text, name, slot, follow)
}

// ---- the window -------------------------------------------------------------

/// The tabs (the shell draws the window's title and Close).
fn header(ui: &mut egui::Ui, inputs: &mut Inputs) {
    ui.horizontal(|ui| {
        if tab(ui, "Chat", inputs.tab == Tab::Chat) {
            inputs.tab = Tab::Chat;
        }
        if tab(ui, "Agent", inputs.tab == Tab::Agent) {
            inputs.tab = Tab::Agent;
        }
    });
}

/// Setup problems instead of the tabs' content; true when shown.
fn setup(ui: &mut egui::Ui, view: &AiView, acts: &mut Vec<Act>) -> bool {
    let c = style::colors(ui.ctx());
    match &view.setup {
        Setup::Ready => false,
        Setup::NotConfigured(message) => {
            ui.strong("AI is not set up");
            ui.label(message);
            ui.label(
                egui::RichText::new("The rest of the editor works without it.").color(c.muted),
            );
            true
        }
        Setup::Disabled => {
            ui.strong("AI is turned off");
            if ui.button("Turn AI On").clicked() {
                acts.push(Act::EnableAi);
            }
            true
        }
    }
}

/// The chat's controls under the conversation.
fn chat_controls(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &AiView,
    inputs: &mut Inputs,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    if !view.links.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Files:").color(c.muted));
            for link in &view.links {
                if ui.link(&link.label).clicked() {
                    acts.push(Act::Open(link.clone()));
                }
            }
        });
    }
    if !view.attachments.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (i, a) in view.attachments.iter().enumerate() {
                let r = ui
                    .small_button(format!("× {a}"))
                    .on_hover_text("Remove this attachment");
                if workflows::named(r, &format!("Remove {a}")).clicked() {
                    acts.push(Act::Remove(i));
                }
            }
        });
    }
    // Fixed rows, not wrapped: the layout must not depend on how wide the
    // system font sets the buttons.
    let kinds = [
        (AttachKind::Selection, "Selection"),
        (AttachKind::Symbol, "Symbol"),
        (AttachKind::Diagnostics, "Diagnostics"),
        (AttachKind::Search, "Search results"),
    ];
    for (row, pair) in kinds.chunks(2).enumerate() {
        ui.horizontal(|ui| {
            ui.label(if row == 0 { "Attach:" } else { "" });
            for (kind, label) in pair {
                if ui.small_button(*label).clicked() {
                    acts.push(Act::Attach(*kind));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut inputs.file_input)
                .hint_text("path/in/folder")
                .desired_width(style::sizes(ui.ctx()).field_narrow),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        workflows::named(r, "File to attach");
        if ui.small_button("Attach File").clicked() || enter {
            acts.push(Act::AttachFile);
        }
    });
    let hint = match inputs.purpose {
        Purpose::Edit => "Describe the change…",
        _ => "Ask about the attached code…",
    };
    let r = ui.add(
        egui::TextEdit::multiline(&mut inputs.input)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    let send_keys =
        r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
    workflows::named(r, "Message to AI");
    ui.horizontal(|ui| {
        if view.busy {
            if ui.button("Cancel").clicked() {
                acts.push(Act::Cancel);
            }
        } else {
            let can = inputs.message().is_some();
            if ui
                .add_enabled(can, egui::Button::new("Preview and Send…"))
                .clicked()
                || (send_keys && can)
            {
                acts.push(Act::Send);
            }
            if view.can_retry && ui.button("Retry").clicked() {
                acts.push(Act::Retry);
            }
        }
    });
    ui.horizontal(|ui| {
        if view.inline_allowed {
            if ui.small_button("Stop inline suggestions").clicked() {
                acts.push(Act::StopInline);
            }
        } else if ui.small_button("Allow inline suggestions…").clicked() {
            acts.push(Act::AllowInline);
        }
        if view.debugger_shared && ui.small_button("Stop sharing debugger state").clicked() {
            acts.push(Act::StopDebugger);
        }
        if ui.small_button("Turn AI Off").clicked() {
            acts.push(Act::DisableAi);
        }
    });
    let _ = labels;
}

/// The chat's lines above the conversation.
fn chat_top(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &AiView,
    inputs: &mut Inputs,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let r = ui.radio_value(&mut inputs.purpose, Purpose::Chat, "Ask");
        workflows::named(r, "Ask");
        let r = ui.radio_value(&mut inputs.purpose, Purpose::Edit, "Propose edits");
        workflows::named(r, "Propose edits");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can = !view.busy && view.turns > 0;
            if ui
                .add_enabled(can, egui::Button::new("Clear"))
                .on_hover_text("Clear the conversation")
                .clicked()
            {
                acts.push(Act::Clear);
            }
        });
    });
    if !view.sent_to.is_empty() {
        text_line(ui, labels, &view.sent_to, c.muted);
    }
    if let Some(note) = &view.debugger_note {
        status(ui, note, c.warning, "Debugger note");
    }
    if !view.status.is_empty() {
        status(ui, &view.status, c.text, "AI status");
    }
    if let Some(usage) = &view.usage {
        text_line(ui, labels, usage, c.muted);
    }
}

fn agent_start(ui: &mut egui::Ui, view: &AiView, inputs: &mut Inputs, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    ui.label("Describe what the agent should do. It first proposes a plan; nothing from your workspace is sent until you approve it. Changes are proposals you review, and build or test tasks run only when you approve each one.");
    let r = ui.add(
        egui::TextEdit::multiline(&mut inputs.objective)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    workflows::named(r, "Agent objective");
    ui.label(egui::RichText::new(&view.agent_limits).color(c.muted));
    match view.agent_cost_known {
        Some(false) => {
            ui.checkbox(
                &mut inputs.accept_unknown_cost,
                "I accept that the cost of this run cannot be calculated (no prices configured, or usage not reported)",
            );
        }
        Some(true) => {}
        None => {
            ui.label(egui::RichText::new("The agent needs an `agent` route in the [ai] settings, with a model marked as supporting tools.").color(c.warning));
        }
    }
    let can = inputs.agent_objective(view.agent_cost_known).is_some();
    if ui.add_enabled(can, egui::Button::new("Start")).clicked() {
        acts.push(Act::AgentStart);
    }
}

fn agent_top(ui: &mut egui::Ui, labels: &mut Labels, agent: &AgentView, acts: &mut Vec<Act>) {
    let c = style::colors(ui.ctx());
    text_line(ui, labels, &agent.objective, c.strong);
    text_line(
        ui,
        labels,
        &format!("Sent to {}", agent.destination),
        c.muted,
    );
    status(ui, &format!("State: {}", agent.step), c.text, "Agent state");
    text_line(ui, labels, &agent.progress, c.muted);
    match &agent.waiting {
        Waiting::Plan => {
            ui.label("Approving lets the agent read files in this folder (not ignored or secret files) and send what it reads to the provider above.");
            ui.horizontal(|ui| {
                if ui.button("Approve Plan…").clicked() {
                    acts.push(Act::AgentApprove);
                }
                if ui.button("Stop").clicked() {
                    acts.push(Act::AgentStop);
                }
            });
        }
        Waiting::Task { label, details } => {
            text_line(ui, labels, &format!("Run “{label}”?"), c.strong);
            for d in details {
                text_line(ui, labels, &format!("• {d}"), c.text);
            }
            ui.label("It runs with your workspace trust. Its actual exit status and test results are reported back.");
            ui.horizontal(|ui| {
                if ui.button("Run Task…").clicked() {
                    acts.push(Act::AgentApprove);
                }
                if ui.button("Decline").clicked() {
                    acts.push(Act::AgentDecline);
                }
                if ui.button("Stop").clicked() {
                    acts.push(Act::AgentStop);
                }
            });
        }
        Waiting::Review => {
            ui.label("The agent proposed changes. Nothing changes until you apply them.");
            ui.horizontal(|ui| {
                if ui.button("Review Proposal").clicked() {
                    acts.push(Act::AgentReview);
                }
                if ui.button("Stop").clicked() {
                    acts.push(Act::AgentStop);
                }
            });
        }
        Waiting::Working => {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button("Stop").clicked() {
                    acts.push(Act::AgentStop);
                }
            });
        }
        Waiting::Nothing => {}
    }
    ui.horizontal(|ui| {
        if !agent.terminal
            && ui
                .small_button("Revoke agent permission")
                .on_hover_text("Withdraw the permission you gave this run; it stops at once")
                .clicked()
        {
            acts.push(Act::AgentRevoke);
        }
        if agent.terminal && ui.button("New Run").clicked() {
            acts.push(Act::AgentNew);
        }
    });
    if !agent.files.is_empty() {
        text_line(
            ui,
            labels,
            &format!("Files: {}", agent.files.join(", ")),
            c.muted,
        );
    }
}

impl SoriteApp {
    pub(super) fn ensure_ai_service(&mut self) -> Result<(), String> {
        self.ide.with_ai(|ai, ide| ai.ensure_service(ide))
    }

    /// The global AI switch: off cancels running requests and drops
    /// suggestions at once.
    pub(super) fn set_ai_enabled(&mut self, enabled: bool) {
        self.ide.with_ai(|ai, ide| ai.set_enabled(ide, enabled));
        if !enabled && matches!(self.dialog, Some(Dialog::AiPreview { .. })) {
            self.dialog = None;
        }
    }

    /// Show the preview the core prepared, or say why there is none.
    fn show_preview(&mut self, prepared: Result<u64, String>) {
        match prepared {
            Ok(id) => self.dialog = Some(Dialog::AiPreview { id }),
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    /// Run a contextual command: build its context and open the preview.
    pub(super) fn ai_command(&mut self, command: AiCommand) {
        if model::needs_debugger(command) {
            return self.debugger_command(command);
        }
        let active = self.active();
        let prepared = self.ide.with_ai(|ai, ide| ai.command(ide, active, command));
        self.show_preview(prepared);
    }

    /// Inline edit of the selection, from an instruction.
    pub(super) fn ai_edit_selection(&mut self, instruction: String) {
        let active = self.active();
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.edit_selection(ide, active, instruction));
        self.show_preview(prepared);
    }

    /// The person approved the preview.
    pub(super) fn send_prepared(&mut self, id: u64) {
        match self.ide.with_ai(|ai, ide| ai.send(ide, id)) {
            Ok(()) => {
                self.ai.inputs.tab = Tab::Chat;
                self.show_view("ai");
            }
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    pub(super) fn toggle_agent(&mut self) {
        if self.shell_view_shown("ai") && self.ai.inputs.tab == Tab::Agent {
            self.hide_view("ai");
        } else {
            self.ai.inputs.tab = Tab::Agent;
            self.show_view("ai");
        }
    }

    /// The AI tool window.
    pub(super) fn ai_panel(&mut self, ui: &mut egui::Ui) {
        self.ai.refresh(&mut self.ide);
        let theme = self.ide.theme().clone();
        let font_size = self.ide.settings().font_size;
        let mut acts = Vec::new();
        let mut opened = None;
        let Some((view, inputs)) = self.ai.parts() else {
            return;
        };
        let labels = &mut self.labels;
        let texts = &mut self.ai_texts;
        let host = &mut self.editor;
        header(ui, inputs);
        ui.separator();
        if !setup(ui, view, &mut acts) {
            match inputs.tab {
                Tab::Chat => {
                    chat_top(ui, labels, view, inputs, &mut acts);
                    egui::Panel::bottom("ai-chat-controls")
                        .resizable(false)
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            ui.separator();
                            chat_controls(ui, labels, view, inputs, &mut acts);
                        });
                    if view.conversation.is_empty() {
                        ui.label(
                            egui::RichText::new("Ask about your code, or attach context first.")
                                .color(style::colors(ui.ctx()).muted),
                        );
                    } else {
                        opened = transcript(
                            ui,
                            host,
                            &mut texts.conversation,
                            &view.conversation,
                            "Conversation",
                            AI_CHAT_SLOT,
                            &mut texts.follow_conversation,
                            &theme,
                            font_size,
                        );
                    }
                }
                Tab::Agent => match &view.agent {
                    None => agent_start(ui, view, inputs, &mut acts),
                    Some(agent) => {
                        agent_top(ui, labels, agent, &mut acts);
                        ui.separator();
                        let _ = transcript(
                            ui,
                            host,
                            &mut texts.log,
                            &agent.log,
                            "Agent activity",
                            AI_LOG_SLOT,
                            &mut texts.follow_log,
                            &theme,
                            font_size,
                        );
                    }
                },
            }
        }
        // Ctrl+click on a path: only a link the answer offers opens.
        if let Some(LinkTarget::File { path, line, .. }) = opened {
            let wanted = path.trim_start_matches("./");
            if let Some(link) = view.links.iter().find(|l| {
                l.label.split(':').next() == Some(wanted)
                    && (line.is_none() || l.line == line.map(|n| n as usize))
            }) {
                acts.push(Act::Open(link.clone()));
            }
        }
        for act in acts {
            self.ai_act(act);
        }
    }

    pub(crate) fn ai_act(&mut self, act: Act) {
        let result = match act {
            Act::Send => {
                let Some(text) = self.ai.inputs.message() else {
                    return;
                };
                let active = self.active();
                let purpose = self.ai.inputs.purpose;
                let prepared = self
                    .ide
                    .with_ai(|ai, ide| ai.ask(ide, active, purpose, &text));
                if prepared.is_ok() {
                    self.ai.inputs.input.clear();
                }
                self.show_preview(prepared);
                Ok(())
            }
            Act::Cancel => {
                self.ide.ai_mut().cancel();
                Ok(())
            }
            Act::Retry => {
                if let Some(prepared) = self.ide.with_ai(|ai, ide| ai.retry(ide)).transpose() {
                    self.show_preview(prepared);
                }
                Ok(())
            }
            Act::Clear => self.ide.with_ai(|ai, ide| ai.clear(ide)),
            Act::Attach(kind) => {
                let active = self.active();
                self.ide.with_ai(|ai, ide| ai.attach(ide, active, kind))
            }
            Act::AttachFile => {
                let input = self.ai.inputs.file_input.clone();
                let done = self.ide.with_ai(|ai, ide| ai.attach_file(ide, &input));
                if done.is_ok() {
                    self.ai.inputs.file_input.clear();
                }
                done
            }
            Act::Remove(i) => {
                self.ide.ai_mut().remove_attachment(i);
                Ok(())
            }
            Act::Open(link) => {
                match self.ide.open_file(&link.path) {
                    Ok(doc) => {
                        self.show_document(doc);
                        if let Some(line) = link.line {
                            self.ide.go_to_line(doc, line, None);
                        }
                        self.views.entry(doc).or_default().scroll_to_caret = true;
                    }
                    Err(err) => self.notify(Notice::Warning(err.to_string())),
                }
                Ok(())
            }
            Act::EnableAi => {
                self.set_ai_enabled(true);
                Ok(())
            }
            Act::DisableAi => {
                self.set_ai_enabled(false);
                Ok(())
            }
            Act::AllowInline => {
                self.offer_inline_opt_in();
                Ok(())
            }
            Act::StopInline => {
                self.stop_inline();
                Ok(())
            }
            Act::StopDebugger => {
                self.stop_debugger_sharing();
                Ok(())
            }
            Act::AgentStart => {
                let cost = self.ai.view().and_then(|v| v.agent_cost_known);
                let Some(objective) = self.ai.inputs.agent_objective(cost) else {
                    return;
                };
                let accept = self.ai.inputs.accept_unknown_cost;
                let started = self
                    .ide
                    .with_ai(|ai, ide| ai.agent_start(ide, &objective, accept));
                if started.is_ok() {
                    self.ai.inputs.objective.clear();
                }
                started
            }
            Act::AgentApprove => {
                self.ask_approval(Approval::Agent);
                Ok(())
            }
            Act::AgentDecline => self.ide.with_ai(|ai, ide| ai.agent_decline_task(ide)),
            Act::AgentReview => {
                if let Some((proposal, preview)) = self.ide.with_ai(|ai, ide| ai.agent_review(ide))
                {
                    self.dialog = Some(Dialog::Review(Box::new(workflows::Review::new(
                        proposal, preview,
                    ))));
                }
                Ok(())
            }
            Act::AgentStop => {
                self.stop_agent("stopped by you");
                Ok(())
            }
            Act::AgentRevoke => {
                self.ide.with_ai(|ai, ide| ai.agent_revoke(ide));
                Ok(())
            }
            Act::AgentNew => {
                self.ide.ai_mut().agent_new();
                Ok(())
            }
        };
        if let Err(message) = result {
            self.notify(Notice::Info(message));
        }
    }

    pub(super) fn stop_agent(&mut self, reason: &str) {
        self.ide.with_ai(|ai, ide| ai.agent_stop(ide, reason));
    }

    /// The person finished reviewing an agent proposal.
    pub(super) fn agent_review_done(&mut self, applied: Option<Vec<String>>) {
        self.ide.ai_mut().agent_review_done(applied);
    }

    // ---- approvals ---------------------------------------------------------------

    /// What approving `what` says now, or why there is nothing to approve.
    fn approval_text(&mut self, what: &Approval) -> Result<Confirmation, String> {
        match what {
            Approval::Agent => self
                .ide
                .ai()
                .agent()
                .and_then(|a| a.run.as_ref())
                .and_then(model::agent_confirmation)
                .ok_or_else(|| "Nothing waits for approval".to_owned()),
            Approval::Inline => self
                .ide
                .with_ai(|ai, ide| ai.inline_offer(ide))
                .map(|o| model::inline_confirmation(&o.destination, o.remote)),
            Approval::Debugger(_) => self
                .ide
                .with_ai(|ai, ide| ai.debugger_destinations(ide))
                .map(|d| model::debugger_confirmation(&d)),
        }
    }

    /// Open the first-party confirmation for `what`.
    pub(super) fn ask_approval(&mut self, what: Approval) {
        match self.approval_text(&what) {
            Ok(confirmation) => {
                self.dialog = Some(Dialog::AiApproval {
                    what,
                    confirmation: Box::new(confirmation),
                });
            }
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    /// The person confirmed `shown`: approve it only if it still says the
    /// same (the plan, the task, the destination did not change).
    fn approve(&mut self, what: Approval, shown: &Confirmation) {
        match self.approval_text(&what) {
            Ok(now) if now == *shown => {}
            _ => {
                self.notify(Notice::Warning(
                    "Not approved: what was asked changed. Look at it again.".into(),
                ));
                return;
            }
        }
        let result = match what {
            Approval::Agent => {
                use ide_ai::agent::AgentState;
                let state = self
                    .ide
                    .ai()
                    .agent()
                    .and_then(|a| a.run.as_ref())
                    .map(|r| r.state().clone());
                match state {
                    Some(AgentState::PlanReady { .. }) => {
                        self.ide.with_ai(|ai, ide| ai.agent_approve_plan(ide))
                    }
                    Some(AgentState::NeedsApproval { .. }) => {
                        self.ide.with_ai(|ai, ide| ai.agent_approve_task(ide))
                    }
                    _ => Err("Nothing waits for approval".into()),
                }
            }
            Approval::Inline => {
                self.allow_inline();
                Ok(())
            }
            Approval::Debugger(then) => {
                self.allow_debugger_sharing();
                if let Some(command) = then {
                    self.ai_command(command);
                }
                Ok(())
            }
        };
        if let Err(message) = result {
            self.notify(Notice::Info(message));
        }
    }

    /// The approval dialog. Cancel is first and focused; Escape cancels.
    pub(super) fn approval_dialog(
        &mut self,
        ctx: &egui::Context,
        what: Approval,
        confirmation: Box<Confirmation>,
    ) -> Option<Dialog> {
        let mut text = Transcript::default();
        text.push(&confirmation.body, Look::Plain);
        let (confirm, cancel) = self.confirm_dialog(
            ctx,
            "ai-approval",
            &confirmation.title,
            &text,
            hash(&confirmation.body),
            &confirmation.confirm,
            "Approval",
            true,
        );
        if confirm {
            self.approve(what, &confirmation);
            None
        } else if cancel {
            None
        } else {
            Some(Dialog::AiApproval { what, confirmation })
        }
    }

    /// The exact request and what sending it means, in one first-party
    /// dialog: Send sends the sealed request the core holds under `id`.
    pub(super) fn preview_dialog(&mut self, ctx: &egui::Context, id: u64) -> Option<Dialog> {
        let (shown, confirmation) = self
            .ide
            .ai()
            .preview()
            .filter(|p| p.id == id)
            .map(|p| (PreviewView::of(p), model::send_confirmation(p)))?;
        let mut text = Transcript::default();
        text.push(&confirmation.body, Look::Heading);
        text.push("", Look::Plain);
        text.push("Request as sent:", Look::Muted);
        for i in 0..shown.text.lines() {
            text.push(shown.text.line(i), Look::Plain);
        }
        let (send, cancel) = self.confirm_dialog(
            ctx,
            "ai-preview",
            &format!("Preview: {}", shown.title),
            &text,
            id,
            "Send",
            "Request as sent",
            false,
        );
        if send {
            self.send_prepared(id);
            None
        } else if cancel {
            self.ide.ai_mut().dismiss_preview(id);
            None
        } else {
            Some(Dialog::AiPreview { id })
        }
    }

    /// A confirmation: the title, `text` laid out by the editor view, and
    /// Cancel (focused first) and `confirm`. Returns (confirmed, cancelled).
    #[allow(clippy::too_many_arguments)]
    fn confirm_dialog(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        title: &str,
        text: &Transcript,
        key: u64,
        confirm: &str,
        name: &str,
        short: bool,
    ) -> (bool, bool) {
        let theme = self.ide.theme().clone();
        let font_size = self.ide.settings().font_size;
        let fresh = self.ai_texts.dialog.as_ref().is_none_or(|(k, _)| *k != key);
        if fresh {
            let mut v = text_view::new_view();
            v.set_wrap(true);
            self.ai_texts.dialog = Some((key, v));
        }
        let host = &mut self.editor;
        let texts = &mut self.ai_texts;
        let (mut yes, mut no) = (false, false);
        let mut send_at = None;
        let shown = components::dialog(
            ctx,
            egui::Id::unique(id),
            title,
            |ui| {
                let sizes = style::sizes(ui.ctx());
                ui.set_width(sizes.dialog_wide);
                let height = if short {
                    sizes.list_short
                } else {
                    sizes.list_max
                };
                ui.allocate_ui(egui::vec2(sizes.dialog_wide, height), |ui| {
                    let mut view = texts.dialog.take().map(|(_, v)| v);
                    let mut follow = false;
                    let _ = transcript(
                        ui,
                        host,
                        &mut view,
                        text,
                        name,
                        AI_DIALOG_SLOT,
                        &mut follow,
                        &theme,
                        font_size,
                    );
                    texts.dialog = view.map(|v| (key, v));
                });
            },
            |ui| {
                // Right to left: the confirming button, then Cancel.
                let button = ui.button(confirm);
                if button.clicked() {
                    yes = true;
                }
                send_at = Some(button.rect.center() * ui.ctx().pixels_per_point());
                let cancel = ui.button("Cancel");
                if fresh {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    no = true;
                }
            },
        );
        if let (Some(at), Some(w), "Request as sent") = (send_at, self.perf.workload.as_mut(), name)
        {
            // Where a benchmark driver clicks, as a person would.
            w.send_button = Some(at);
        }
        (yes, no || shown.escape)
    }

    // ---- reviews -----------------------------------------------------------------

    /// A proposal's review (the reviewed-edit flow every proposal takes):
    /// each file and edit can be left out; the proposal itself is a
    /// document the editor view lays out. Nothing changes until Apply.
    pub(super) fn review_dialog(
        &mut self,
        ctx: &egui::Context,
        review: &mut workflows::Review,
    ) -> Option<workflows::ReviewAction> {
        use workflows::ReviewAction;
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let shown = |p: &std::path::Path| {
            root.as_deref()
                .and_then(|r| p.strip_prefix(r).ok())
                .unwrap_or(p)
                .display()
                .to_string()
        };
        if review.text.is_none() {
            review.text = Some(model::review_text(
                &review.proposal.explanation,
                &review.proposal.evidence,
                &review.preview,
                shown,
            ));
        }
        let theme = self.ide.theme().clone();
        let font_size = self.ide.settings().font_size;
        let host = &mut self.editor;
        let labels = &mut self.labels;
        let mut action = None;
        let mut reveal = None;
        let title = review.proposal.title.clone();
        // As the last frame left it: the footer cannot borrow the review.
        let any = review.accepted.iter().flatten().any(|a| *a);
        let response = components::dialog(
            ctx,
            egui::Id::unique("review"),
            &title,
            |ui| {
                let sizes = style::sizes(ui.ctx());
                let c = style::colors(ui.ctx());
                ui.set_width(sizes.dialog_wide);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(sizes.field_narrow);
                        egui::ScrollArea::vertical()
                            .id_salt("review-files")
                            .max_height(sizes.list_max)
                            .show(ui, |ui| {
                                for (i, file) in review.preview.iter().enumerate() {
                                    let name = shown(&file.path);
                                    let all = review.accepted[file.change].iter().all(|a| *a);
                                    let mut toggle = all;
                                    ui.horizontal(|ui| {
                                        let r = ui.checkbox(&mut toggle, "");
                                        let name = if file.is_new {
                                            format!("{name} (new file)")
                                        } else {
                                            name.clone()
                                        };
                                        if workflows::named(r, &name).changed() {
                                            for a in &mut review.accepted[file.change] {
                                                *a = toggle;
                                            }
                                        }
                                        text_line(ui, labels, &name, c.strong);
                                    });
                                    for (j, edit) in file.edits.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(style::spacing(ui.ctx()).xl);
                                            let line = format!("line {}", edit.line + 1);
                                            let r = ui.checkbox(
                                                &mut review.accepted[file.change][edit.edit],
                                                "",
                                            );
                                            workflows::named(r, &format!("{line} of {name}"));
                                            if ui.link(&line).clicked() {
                                                reveal = Some((i, j));
                                            }
                                        });
                                    }
                                }
                            });
                    });
                    let room = egui::vec2(
                        (ui.available_width()).max(sizes.field_narrow),
                        sizes.list_max,
                    );
                    ui.allocate_ui(room, |ui| {
                        if let Some((text, starts)) = &review.text {
                            if let Some(line) = reveal.and_then(|(i, j)| starts.get(i)?.get(j))
                                && let Some(v) = review.view.as_mut()
                            {
                                v.scroll_to_line(*line);
                            }
                            let mut follow = false;
                            let _ = transcript(
                                ui,
                                host,
                                &mut review.view,
                                text,
                                "Proposed changes",
                                AI_DIALOG_SLOT,
                                &mut follow,
                                &theme,
                                font_size,
                            );
                        }
                    });
                });
            },
            |ui| {
                if ui
                    .add_enabled(any, egui::Button::new("Apply selected"))
                    .clicked()
                {
                    action = Some(ReviewAction::Apply);
                }
                if ui.button("Cancel").clicked() {
                    action = Some(ReviewAction::Cancel);
                }
            },
        );
        if response.escape {
            action = Some(ReviewAction::Cancel);
        }
        action
    }

    // ---- events ------------------------------------------------------------------

    /// Deliver AI events to the window, the inline suggestion and the
    /// agent.
    pub(super) fn process_ai_events(&mut self, ctx: &egui::Context) {
        use ide_core::ai_session::AiOutput;
        let now = Instant::now();
        for output in self.ide.take_ai_outputs() {
            match output {
                AiOutput::Notice(notice) => self.notify(notice),
                AiOutput::Review(proposal) => self.review(proposal),
            }
        }
        if let Some(deadline) = self.ide.ai().next_deadline(now) {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    // ---- inline suggestions ----------------------------------------------------

    pub(super) fn drop_ghost(&mut self) {
        self.ide.ai_mut().drop_ghost();
    }

    /// The ghost text to draw in the active editor, if it is current.
    pub(super) fn ghost_view(&mut self) -> Option<GhostText> {
        let active = self.active();
        let (offset, text) = self.ide.with_ai(|ai, ide| ai.current_ghost(ide, active))?;
        let settings = ide_core::ai_session::AiSession::inline_settings(&self.ide);
        let accept = KeyChord::parse(&settings.accept_key)
            .ok()
            .and_then(|c| to_shortcut(&c))
            .unwrap_or(egui::KeyboardShortcut::new(Modifiers::NONE, Key::Tab));
        let dismiss = KeyChord::parse(&settings.dismiss_key)
            .ok()
            .and_then(|c| to_shortcut(&c))
            .unwrap_or(egui::KeyboardShortcut::new(Modifiers::NONE, Key::Escape));
        Some(GhostText {
            offset,
            text,
            accept,
            dismiss,
        })
    }

    /// After the editor ran: accept, dismiss, or schedule an automatic
    /// request after a typing pause. No polling: one repaint is scheduled
    /// for the end of the pause.
    pub(super) fn inline_after_editor(
        &mut self,
        output: &crate::editor_host::EditorOutput,
        ctx: &egui::Context,
    ) {
        if output.ghost_accept {
            self.accept_ghost();
            return;
        }
        if output.ghost_dismiss {
            self.drop_ghost();
            return;
        }
        let now = Instant::now();
        let active = self.active();
        if let Some(at) = self
            .ide
            .with_ai(|ai, ide| ai.after_typing(ide, active, output.typed, now))
        {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
    }

    /// Ask for a suggestion at the caret. `manual` is the person's
    /// explicit trigger; it still needs the folder's inline opt-in.
    pub(super) fn request_inline(&mut self, manual: bool) {
        let active = self.active();
        match self
            .ide
            .with_ai(|ai, ide| ai.request_inline(ide, active, manual))
        {
            Ok(()) => {}
            Err(InlineRefused::NeedsOptIn) => self.offer_inline_opt_in(),
            Err(InlineRefused::Unavailable(message)) if manual => {
                if message.starts_with("No inline suggestion") {
                    self.notify(Notice::Info(message));
                }
            }
            Err(InlineRefused::Unavailable(message)) => {
                log::debug!("inline suggestion not requested: {message}");
            }
        }
    }

    /// Insert the suggestion as one undoable change through the common
    /// transaction flow, checked against the revision it was made for.
    /// Nothing is saved.
    fn accept_ghost(&mut self) {
        let active = self.active();
        match self.ide.with_ai(|ai, ide| ai.accept_ghost(ide, active)) {
            Ok(Some((doc, _))) => self.views.entry(doc).or_default().scroll_to_caret = true,
            Ok(None) => {}
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    pub(super) fn offer_inline_opt_in(&mut self) {
        self.ask_approval(Approval::Inline);
    }

    /// Record the folder's inline opt-in (until the app closes, at most
    /// [`ide_core::ai_session::INLINE_GRANT`]).
    fn allow_inline(&mut self) {
        match self.ide.with_ai(|ai, ide| ai.allow_inline(ide)) {
            Ok(message) => {
                if let Some(doc) = self.active() {
                    // Back to typing where the person was.
                    self.views.entry(doc).or_default().request_focus = true;
                }
                self.notify(Notice::Info(message));
            }
            Err(message) => self.notify(Notice::Warning(message)),
        }
    }

    /// Stop inline suggestions: drop the opt-in and any suggestion.
    pub(super) fn stop_inline(&mut self) {
        self.ide.ai_mut().stop_inline();
        self.notify(Notice::Info(
            "Inline suggestions are off for this session".into(),
        ));
    }

    // ---- debugger sharing ------------------------------------------------------

    /// Ask before any debugger state is shared; `then` runs afterwards.
    pub(super) fn offer_debugger_sharing(&mut self, then: Option<AiCommand>) {
        self.ask_approval(Approval::Debugger(then));
    }

    fn allow_debugger_sharing(&mut self) {
        match self.ide.with_ai(|ai, ide| ai.allow_debugger(ide)) {
            Ok(message) => self.notify(Notice::Info(message)),
            Err(message) => self.notify(Notice::Warning(message)),
        }
    }

    pub(super) fn stop_debugger_sharing(&mut self) {
        self.ide.ai_mut().stop_debugger();
        self.notify(Notice::Info(
            "Debugger state is no longer shared with AI".into(),
        ));
    }

    /// A debugger command: ask for the separate permission first.
    fn debugger_command(&mut self, command: AiCommand) {
        use ide_core::ai_session::DebuggerGate;
        match self.ide.with_ai(|ai, ide| ai.debugger_gate(ide, command)) {
            DebuggerGate::NotPaused(message) => self.notify(Notice::Info(message)),
            DebuggerGate::NeedsConsent => self.offer_debugger_sharing(Some(command)),
            DebuggerGate::Ready => {
                let active = self.active();
                let prepared = self.ide.with_ai(|ai, ide| ai.command(ide, active, command));
                self.show_preview(prepared);
            }
        }
    }
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}
