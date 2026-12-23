//! The chat's controls (NF-020; drawn in conversation tabs since AW-009,
//! when the AI tool window was retired), the agent's approvals and the AI
//! dialogs, drawn from `ide_workbench::model::ai`.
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
    self as model, AiView, AnswerLink, Confirmation, Inputs, Look, PreviewView, Transcript,
    TranscriptSource,
};
use ide_workbench::model::terminal::LinkTarget;

use super::{Dialog, SoriteApp, to_shortcut};
use crate::components;
use crate::editor_host::GhostText;
use crate::labels::Labels;
use crate::present::AI_DIALOG_SLOT;
use crate::style;
use crate::text_view;
use crate::workflows;

/// The open AI dialog's text view, made when first shown.
#[derive(Default)]
pub(crate) struct AiTexts {
    dialog: Option<(u64, View)>,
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
    FindContext,
    AddSuggestion(usize),
    DismissSuggestions,
    Open(AnswerLink),
    EnableAi,
    DisableAi,
    AllowInline,
    StopInline,
    StopDebugger,
    AgentApprove,
    AgentDecline,
    AgentReview,
    AgentStop,
    AgentRevoke,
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

// ---- the chat ----------------------------------------------------------------

/// Setup problems instead of the chat; true when shown.
pub(crate) fn setup(ui: &mut egui::Ui, view: &AiView, acts: &mut Vec<Act>) -> bool {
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

/// The chat's controls under the conversation (its links are the tab's).
pub(crate) fn chat_controls(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &AiView,
    inputs: &mut Inputs,
    acts: &mut Vec<Act>,
) {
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
    suggestions(ui, view, inputs, acts);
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

/// "Find Context in Index" and what it found: declarations the person may
/// add, each with why it was chosen (P4-033). Nothing is attached until
/// Add is pressed.
fn suggestions(ui: &mut egui::Ui, view: &AiView, inputs: &Inputs, acts: &mut Vec<Act>) {
    use ide_workbench::model::ai::Suggestions;
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let can = !inputs.input.trim().is_empty();
        let r = ui
            .add_enabled(can, egui::Button::new("Find Context in Index").small())
            .on_hover_text(
                "Look up the names in your question in the symbol index; \
                 no language server is started and nothing is sent",
            );
        if r.clicked() {
            acts.push(Act::FindContext);
        }
        if view.suggestions.is_some() && ui.small_button("Hide").clicked() {
            acts.push(Act::DismissSuggestions);
        }
    });
    match &view.suggestions {
        None => {}
        Some(Suggestions::Looking) => {
            status(
                ui,
                "Looking in the symbol index…",
                c.muted,
                "Context suggestions",
            );
        }
        Some(Suggestions::Stale) => status(
            ui,
            "The index or folder changed; find again.",
            c.warning,
            "Context suggestions",
        ),
        Some(Suggestions::Failed(e)) => status(ui, e, c.warning, "Context suggestions"),
        Some(Suggestions::Ready(list)) if list.is_empty() => status(
            ui,
            "No declaration in the index matches the question.",
            c.muted,
            "Context suggestions",
        ),
        Some(Suggestions::Ready(list)) => {
            ui.label(
                egui::RichText::new("Suggested by the symbol index (derived):").color(c.muted),
            );
            for (i, (line, reason)) in list.iter().enumerate() {
                ui.horizontal(|ui| {
                    let r = ui.small_button("Add").on_hover_text(reason);
                    if workflows::named(r, &format!("Add {line}")).clicked() {
                        acts.push(Act::AddSuggestion(i));
                    }
                    ui.label(line).on_hover_text(reason);
                });
            }
        }
    }
}

/// The chat's lines above the conversation; its status only where the
/// chat answers (`here`).
pub(crate) fn chat_top(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &AiView,
    inputs: &mut Inputs,
    here: bool,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let r = ui.radio_value(&mut inputs.purpose, Purpose::Chat, "Ask");
        workflows::named(r, "Ask");
        let r = ui.radio_value(&mut inputs.purpose, Purpose::Edit, "Propose edits");
        workflows::named(r, "Propose edits");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can = here && !view.busy && view.turns > 0;
            if ui
                .add_enabled(can, egui::Button::new("New Chat"))
                .on_hover_text("Ask in a new conversation; this one is kept in Sessions")
                .clicked()
            {
                acts.push(Act::Clear);
            }
        });
    });
    if !here {
        return;
    }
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
    // P4-034: what the answer may rest on, and what its citations are.
    if !view.evidence.is_empty() {
        text_line(
            ui,
            labels,
            &format!("Evidence shared: {}", view.evidence.join("; ")),
            c.muted,
        );
    }
    if let Some(summary) = &view.citation_summary {
        status(ui, summary, c.text, "Citations");
        for (line, flagged) in &view.citations {
            text_line(ui, labels, line, if *flagged { c.warning } else { c.muted });
        }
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
        // A contextual question starts a new conversation.
        let _ = self.ide.chat_bind(None);
        self.chat_in_tab = false;
        let active = self.active();
        let prepared = self.ide.with_ai(|ai, ide| ai.command(ide, active, command));
        self.show_preview(prepared);
    }

    /// Inline edit of the selection, from an instruction.
    pub(super) fn ai_edit_selection(&mut self, instruction: String) {
        let _ = self.ide.chat_bind(None);
        self.chat_in_tab = false;
        let active = self.active();
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.edit_selection(ide, active, instruction));
        self.show_preview(prepared);
    }

    /// The person approved the preview: it is sent in the chat's
    /// conversation (made now if the chat has none), shown in its tab.
    pub(super) fn send_prepared(&mut self, id: u64) {
        let edit = self
            .ide
            .ai()
            .preview()
            .is_some_and(|p| p.id == id && p.pending.purpose == Purpose::Edit);
        let show = self.chat_in_tab || !edit;
        match self.ide.chat_send(id) {
            Ok(conversation) if show => self.show_chat(conversation),
            Ok(_) => {}
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    /// AI > Agent: the Agents window (AW-009; the agent's own tool
    /// window was retired).
    pub(super) fn toggle_agent(&mut self) {
        let agents = ide_core::ai_workbench::AGENTS_VIEW;
        if self.shell_view_shown(agents) {
            self.hide_view(agents);
        } else {
            self.run_ai_workbench_command("sorite.ai.showAgents");
        }
    }

    pub(crate) fn ai_act(&mut self, act: Act) {
        let result = match act {
            Act::Send => {
                let Some(text) = self.ai.inputs.message() else {
                    return;
                };
                let active = self.chat_document();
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
            Act::Clear => {
                self.new_chat();
                Ok(())
            }
            Act::Attach(kind) => {
                let active = self.chat_document();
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
            Act::FindContext => {
                let question = self.ai.inputs.input.clone();
                self.ide.with_ai(|ai, ide| ai.find_context(ide, &question))
            }
            Act::AddSuggestion(i) => self.ide.with_ai(|ai, ide| ai.add_suggestion(ide, i)),
            Act::DismissSuggestions => {
                self.ide.ai_mut().dismiss_suggestions();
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
        let (shown, confirmation, sources) =
            self.ide.ai().preview().filter(|p| p.id == id).map(|p| {
                (
                    PreviewView::of(p),
                    model::send_confirmation(p),
                    model::shared_sources(p),
                )
            })?;
        let mut text = Transcript::default();
        text.push(&confirmation.body, Look::Heading);
        text.push("", Look::Plain);
        if !sources.is_empty() {
            text.push("Context shared (source, class):", Look::Muted);
            for line in &sources {
                text.push(&format!("• {line}"), Look::Plain);
            }
            text.push("", Look::Plain);
        }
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
