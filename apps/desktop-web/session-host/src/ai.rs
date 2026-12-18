//! AI for the workbench, through the core's `AiSession` (shared with the
//! egui app): the chat, previews, inline suggestions, debugger sharing and
//! the agent.
//!
//! The page never sees provider settings or secrets and never contacts a
//! provider: it asks for a preview, shows the exact request the core
//! prepared, and approves it by id. The Tauri host confirms each approval
//! natively (send, inline opt-in, debugger sharing, agent plan and task)
//! before calling the `*_approved` methods here, so page content alone
//! cannot send anything. Edit answers open the normal review. `aiChanged`
//! (coalesced) follows any change; the page pulls `ai_state`.

use ide_ai::commands::AiCommand;
use ide_ai::registry::Purpose;
use ide_core::Notice;
use ide_core::ai_session::{AiOutput, AttachKind, DebuggerGate, InlineRefused, Role, Setup};
use ide_core::documents::DocumentId;
use serde::{Deserialize, Serialize};

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Conversation turns sent (the newest).
pub const MAX_TURNS: usize = 200;
/// Longest turn text sent; longer answers are cut with a note.
pub const MAX_TURN_BYTES: usize = 256 * 1024;
/// Longest preview text sent (the exact request is bounded by the
/// core's context budget well below this).
pub const MAX_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
/// Longest message, instruction or objective accepted.
pub const MAX_INPUT_BYTES: usize = 32 * 1024;
/// Agent activity lines sent (the newest).
pub const MAX_ACTIVITY: usize = 300;

fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… (cut: {} more bytes)", &text[..end], text.len() - end)
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireSetup {
    Ready,
    NotConfigured { message: String },
    Disabled,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireRole {
    User,
    Assistant,
    Note,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTurn {
    pub role: WireRole,
    pub text: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireChat {
    pub turns: Vec<WireTurn>,
    /// Earlier turns not sent.
    pub dropped: usize,
    pub attachments: Vec<String>,
    pub sent_to: String,
    pub status: String,
    pub usage: Option<String>,
    pub debugger_note: Option<String>,
    /// An answer is arriving (Cancel is offered).
    pub busy: bool,
    pub can_retry: bool,
}

/// The exact request waiting for approval.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WirePreview {
    pub id: String,
    pub title: String,
    pub destination: String,
    /// Earlier messages of the conversation included.
    pub history: usize,
    /// Secret-looking values replaced with [REDACTED].
    pub redactions: usize,
    /// Destination, what was left out, and the body as sent.
    pub text: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireActivity {
    pub seconds: u32,
    /// model, tool, you or note.
    pub kind: String,
    pub text: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireAgentStep {
    Working { label: String },
    PlanReady { plan: String },
    NeedsApproval { label: String, details: Vec<String> },
    ReviewingProposal,
    Finished { summary: String },
    Ended { label: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireAgent {
    pub objective: String,
    pub destination: String,
    pub step: WireAgentStep,
    pub terminal: bool,
    /// Steps, tool calls, files and usage against the limits.
    pub progress: String,
    pub activity: Vec<WireActivity>,
    pub files: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiStateReply {
    pub setup: WireSetup,
    pub chat: WireChat,
    pub preview: Option<WirePreview>,
    /// Inline suggestions are allowed in this folder.
    pub inline_allowed: bool,
    pub debugger_shared: bool,
    pub agent: Option<WireAgent>,
    /// None: no agent route; false: its cost cannot be calculated.
    pub agent_cost_known: Option<bool>,
    /// The limits a new run gets, for the panel.
    pub agent_limits: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireAiCommand {
    ExplainSelection,
    ExplainSymbol,
    ExplainDiagnostic,
    SuggestFix,
    GenerateTests,
    ReviewChanges,
    ExplainBuildFailure,
    ExplainTestFailure,
    ExplainDebuggerState,
    ExplainPrediction,
    DebugFix,
}

impl From<WireAiCommand> for AiCommand {
    fn from(c: WireAiCommand) -> Self {
        match c {
            WireAiCommand::ExplainSelection => Self::ExplainSelection,
            WireAiCommand::ExplainSymbol => Self::ExplainSymbol,
            WireAiCommand::ExplainDiagnostic => Self::ExplainDiagnostic,
            WireAiCommand::SuggestFix => Self::SuggestFix,
            WireAiCommand::GenerateTests => Self::GenerateTests,
            WireAiCommand::ReviewChanges => Self::ReviewChanges,
            WireAiCommand::ExplainBuildFailure => Self::ExplainBuildFailure,
            WireAiCommand::ExplainTestFailure => Self::ExplainTestFailure,
            WireAiCommand::ExplainDebuggerState => Self::ExplainDebuggerState,
            WireAiCommand::ExplainPrediction => Self::ExplainPrediction,
            WireAiCommand::DebugFix => Self::DebugFix,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WirePurpose {
    Chat,
    Edit,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireAttachKind {
    Selection,
    Symbol,
    Diagnostics,
    Search,
}

/// What starting a request led to.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiStart {
    /// A preview to show (in `ai_state`).
    Preview { id: String },
    /// Debugger state needs its own permission first.
    NeedsDebuggerConsent { destinations: Vec<String> },
    /// Nothing was prepared; the message says why.
    Refused { message: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InlineReply {
    Requested,
    /// The folder's opt-in is needed (shown natively).
    NeedsOptIn {
        destination: String,
        remote: bool,
    },
    Refused {
        message: String,
    },
}

/// The suggestion for a document, in UTF-16 units of its core text.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireGhost {
    pub revision: String,
    pub at: usize,
    pub text: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireAgentAction {
    DeclineTask,
    Stop,
    Revoke,
    New,
    Review,
}

fn preview_id(id: &str) -> Result<u64, BridgeError> {
    if id.len() > 20 {
        return Err(BridgeError::invalid("preview id"));
    }
    id.parse().map_err(|_| BridgeError::invalid("preview id"))
}

fn input(text: &str, what: &str) -> Result<(), BridgeError> {
    if text.len() > MAX_INPUT_BYTES {
        return Err(BridgeError::invalid(what));
    }
    Ok(())
}

impl Owner {
    fn optional_doc(&self, doc: Option<&str>) -> Result<Option<DocumentId>, BridgeError> {
        doc.map(|d| self.document_id(d)).transpose()
    }

    fn started(&self, prepared: Result<u64, String>) -> AiStart {
        match prepared {
            Ok(id) => AiStart::Preview { id: id.to_string() },
            Err(message) => AiStart::Refused { message },
        }
    }

    pub fn ai_state(&mut self) -> AiStateReply {
        let setup = match self.ide.with_ai(|ai, ide| ai.setup(ide)) {
            Setup::Ready => WireSetup::Ready,
            Setup::NotConfigured(message) => WireSetup::NotConfigured { message },
            Setup::Disabled => WireSetup::Disabled,
        };
        self.ide.with_ai(|ai, ide| ai.refresh_debugger_note(ide));
        let chat = &self.ide.ai().chat;
        let skip = chat.turns.len().saturating_sub(MAX_TURNS);
        let chat_reply = WireChat {
            turns: chat.turns[skip..]
                .iter()
                .map(|t| WireTurn {
                    role: match t.role {
                        Role::User => WireRole::User,
                        Role::Assistant => WireRole::Assistant,
                        Role::Note => WireRole::Note,
                    },
                    text: cut(&t.text, MAX_TURN_BYTES),
                })
                .collect(),
            dropped: skip,
            attachments: chat.attachments.iter().map(|a| a.label.clone()).collect(),
            sent_to: chat.sent_to.clone(),
            status: chat.status.clone(),
            usage: chat
                .usage
                .as_ref()
                .map(|u| u.summary(chat.pricing.as_ref())),
            debugger_note: chat.debugger_note.clone(),
            busy: chat.job.is_some(),
            can_retry: chat.job.is_none() && chat.can_retry,
        };
        let preview = self.ide.ai().preview().map(|p| WirePreview {
            id: p.id.to_string(),
            title: p.prepared.title.clone(),
            destination: p.prepared.destination(),
            history: p.prepared.request.messages.len().saturating_sub(1),
            redactions: p.prepared.bundle.redactions(),
            text: cut(&p.prepared.preview(), MAX_PREVIEW_BYTES),
        });
        let agent = self
            .ide
            .ai()
            .agent()
            .and_then(|a| a.run.as_ref())
            .map(|run| {
                use ide_ai::agent::{ActivityKind, AgentState};
                let state = run.state();
                let step = match state {
                    AgentState::PlanReady { plan } => WireAgentStep::PlanReady {
                        plan: cut(plan, MAX_TURN_BYTES),
                    },
                    AgentState::NeedsApproval { plan, .. } => WireAgentStep::NeedsApproval {
                        label: plan.label.clone(),
                        details: plan.details.clone(),
                    },
                    AgentState::ReviewingProposal { .. } => WireAgentStep::ReviewingProposal,
                    AgentState::Finished { summary } => WireAgentStep::Finished {
                        summary: cut(summary, MAX_TURN_BYTES),
                    },
                    s if s.is_terminal() => WireAgentStep::Ended { label: s.label() },
                    s => WireAgentStep::Working { label: s.label() },
                };
                let limits = run.limits();
                let activity = run.activity();
                let skip = activity.len().saturating_sub(MAX_ACTIVITY);
                WireAgent {
                    objective: run.objective().to_owned(),
                    destination: run.destination(),
                    step,
                    terminal: state.is_terminal(),
                    progress: format!(
                        "Steps {}/{} · tool calls {}/{} · files {}/{} · {}",
                        run.iterations(),
                        limits.max_iterations,
                        run.tool_calls(),
                        limits.max_tool_calls,
                        run.files().count(),
                        limits.max_files,
                        run.usage().summary(run.pricing())
                    ),
                    activity: activity[skip..]
                        .iter()
                        .map(|a| WireActivity {
                            seconds: u32::try_from(a.at.as_secs()).unwrap_or(u32::MAX),
                            kind: match a.kind {
                                ActivityKind::Model => "model",
                                ActivityKind::Tool => "tool",
                                ActivityKind::Decision => "you",
                                ActivityKind::Note => "note",
                            }
                            .into(),
                            text: cut(&a.text, MAX_TURN_BYTES),
                        })
                        .collect(),
                    files: run.files().map(str::to_owned).collect(),
                }
            });
        let limits = ide_ai::agent::AgentLimits::default();
        AiStateReply {
            setup,
            chat: chat_reply,
            preview,
            inline_allowed: self.ide.ai().inline_granted(&self.ide),
            debugger_shared: self.ide.ai().debugger_shared(&self.ide),
            agent,
            agent_cost_known: self.ide.with_ai(|ai, ide| ai.agent_cost_known(ide)),
            agent_limits: format!(
                "Limits: {} steps, {} tool calls, {} tokens, {} files, {} minutes.",
                limits.max_iterations,
                limits.max_tool_calls,
                limits.max_tokens,
                limits.max_files,
                limits.max_wall.as_secs() / 60
            ),
        }
    }

    /// The global AI switch (off cancels requests and drops suggestions).
    pub fn ai_set_enabled(&mut self, enabled: bool) {
        self.ide.with_ai(|ai, ide| ai.set_enabled(ide, enabled));
    }

    /// A chat message with the attachments, asked or as an edit proposal.
    pub fn ai_ask(
        &mut self,
        purpose: WirePurpose,
        text: &str,
        doc: Option<&str>,
    ) -> Result<AiStart, BridgeError> {
        input(text, "message")?;
        let active = self.optional_doc(doc)?;
        let purpose = match purpose {
            WirePurpose::Chat => Purpose::Chat,
            WirePurpose::Edit => Purpose::Edit,
        };
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.ask(ide, active, purpose, text));
        Ok(self.started(prepared))
    }

    /// A contextual command; debugger commands need their own permission
    /// first.
    pub fn ai_command(
        &mut self,
        command: WireAiCommand,
        doc: Option<&str>,
    ) -> Result<AiStart, BridgeError> {
        let active = self.optional_doc(doc)?;
        let command = AiCommand::from(command);
        let debugger = matches!(
            command,
            AiCommand::ExplainDebuggerState | AiCommand::ExplainPrediction | AiCommand::DebugFix
        );
        if debugger {
            match self.ide.with_ai(|ai, ide| ai.debugger_gate(ide, command)) {
                DebuggerGate::NotPaused(message) => return Ok(AiStart::Refused { message }),
                DebuggerGate::NeedsConsent => {
                    return Ok(
                        match self.ide.with_ai(|ai, ide| ai.debugger_destinations(ide)) {
                            Ok(destinations) => AiStart::NeedsDebuggerConsent { destinations },
                            Err(message) => AiStart::Refused { message },
                        },
                    );
                }
                DebuggerGate::Ready => {}
            }
        }
        let prepared = self.ide.with_ai(|ai, ide| ai.command(ide, active, command));
        Ok(self.started(prepared))
    }

    pub fn ai_edit_selection(
        &mut self,
        instruction: &str,
        doc: Option<&str>,
    ) -> Result<AiStart, BridgeError> {
        input(instruction, "instruction")?;
        if instruction.trim().is_empty() {
            return Err(BridgeError::invalid("instruction"));
        }
        let active = self.optional_doc(doc)?;
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.edit_selection(ide, active, instruction.trim().to_owned()));
        Ok(self.started(prepared))
    }

    /// What the native confirmation for sending preview `id` says. Fails
    /// when that preview is no longer the open one.
    pub fn ai_send_summary(&self, id: &str) -> Result<String, BridgeError> {
        let id = preview_id(id)?;
        let preview = self
            .ide
            .ai()
            .preview()
            .filter(|p| p.id == id)
            .ok_or_else(|| BridgeError::NotFound("preview".into()))?;
        let prepared = &preview.prepared;
        let files: Vec<String> = prepared
            .shared_files()
            .iter()
            .filter_map(|(path, _)| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        let mut text = format!(
            "“{}” will be sent to {}, exactly as the preview shows.",
            prepared.title,
            prepared.destination()
        );
        if !files.is_empty() {
            text.push_str(&format!("\n\nFiles shared: {}.", files.join(", ")));
        }
        let history = prepared.request.messages.len().saturating_sub(1);
        if history > 0 {
            text.push_str(&format!(
                "\nIt includes {history} earlier message(s) of this conversation."
            ));
        }
        let redactions = prepared.bundle.redactions();
        if redactions > 0 {
            text.push_str(&format!(
                "\n{redactions} secret-looking value(s) were replaced with [REDACTED]."
            ));
        }
        text.push_str(&format!(
            "\n\nInput size: {}. No file changes without your review.",
            prepared.estimated_input.label()
        ));
        Ok(text)
    }

    /// Send preview `id`. Only after the user confirmed it natively; the
    /// core checks the request's seal, permissions and sources again.
    pub fn ai_send_approved(&mut self, id: &str) -> Result<(), BridgeError> {
        let id = preview_id(id)?;
        self.ide
            .with_ai(|ai, ide| ai.send(ide, id))
            .map_err(BridgeError::Refused)
    }

    pub fn ai_dismiss(&mut self, id: &str) -> Result<(), BridgeError> {
        self.ide.ai_mut().dismiss_preview(preview_id(id)?);
        Ok(())
    }

    pub fn ai_cancel(&mut self) {
        self.ide.ai_mut().cancel();
    }

    pub fn ai_retry(&mut self) -> AiStart {
        match self.ide.with_ai(|ai, ide| ai.retry(ide)) {
            Ok(Some(id)) => AiStart::Preview { id: id.to_string() },
            Ok(None) => AiStart::Refused {
                message: "Nothing to retry".into(),
            },
            Err(message) => AiStart::Refused { message },
        }
    }

    pub fn ai_clear(&mut self) -> Result<(), BridgeError> {
        self.ide
            .with_ai(|ai, ide| ai.clear(ide))
            .map_err(BridgeError::Refused)
    }

    pub fn ai_attach(
        &mut self,
        kind: WireAttachKind,
        doc: Option<&str>,
    ) -> Result<(), BridgeError> {
        let active = self.optional_doc(doc)?;
        let kind = match kind {
            WireAttachKind::Selection => AttachKind::Selection,
            WireAttachKind::Symbol => AttachKind::Symbol,
            WireAttachKind::Diagnostics => AttachKind::Diagnostics,
            WireAttachKind::Search => AttachKind::Search,
        };
        self.ide
            .with_ai(|ai, ide| ai.attach(ide, active, kind))
            .map_err(BridgeError::Refused)
    }

    /// Attach a file by its workspace-relative path (the core resolves it
    /// inside the folder and refuses ignored and secret files).
    pub fn ai_attach_file(&mut self, path: &str) -> Result<(), BridgeError> {
        // Checked like any wire path; the core resolves the label (several
        // folders) or the primary root (one) itself.
        let path = self.workspace_path(path)?;
        let relative = self.relative_of(&path);
        self.ide
            .with_ai(|ai, ide| ai.attach_file(ide, &relative))
            .map_err(BridgeError::Refused)
    }

    pub fn ai_remove_attachment(&mut self, index: usize) {
        self.ide.ai_mut().remove_attachment(index);
    }

    // ---- inline -----------------------------------------------------------

    /// Ask for a suggestion at the caret of `doc` (the user's trigger).
    pub fn ai_inline_request(&mut self, doc: &str) -> Result<InlineReply, BridgeError> {
        let id = self.document_id(doc)?;
        self.inline_doc = Some(id);
        if let Err(message) = self.ide.with_ai(|ai, ide| ai.ensure_service(ide)) {
            return Ok(InlineReply::Refused { message });
        }
        Ok(
            match self
                .ide
                .with_ai(|ai, ide| ai.request_inline(ide, Some(id), true))
            {
                Ok(()) => InlineReply::Requested,
                Err(InlineRefused::NeedsOptIn) => {
                    match self.ide.with_ai(|ai, ide| ai.inline_offer(ide)) {
                        Ok(offer) => InlineReply::NeedsOptIn {
                            destination: offer.destination,
                            remote: offer.remote,
                        },
                        Err(message) => InlineReply::Refused { message },
                    }
                }
                Err(InlineRefused::Unavailable(message)) => InlineReply::Refused { message },
            },
        )
    }

    /// What the native inline opt-in says.
    pub fn ai_inline_offer(&mut self) -> Result<(String, bool), BridgeError> {
        self.ide
            .with_ai(|ai, ide| ai.inline_offer(ide))
            .map(|o| (o.destination, o.remote))
            .map_err(BridgeError::Refused)
    }

    /// The folder's inline opt-in, after the user confirmed it natively.
    pub fn ai_allow_inline_approved(&mut self) -> Result<(), BridgeError> {
        let message = self
            .ide
            .with_ai(|ai, ide| ai.allow_inline(ide))
            .map_err(BridgeError::Refused)?;
        self.emit_notice(&Notice::Info(message));
        Ok(())
    }

    pub fn ai_stop_inline(&mut self) {
        self.ide.ai_mut().stop_inline();
        self.emit_notice(&Notice::Info(
            "Inline suggestions are off for this session".into(),
        ));
    }

    /// The current suggestion for `doc`, if any (stale ones are dropped).
    pub fn ai_ghost(&mut self, doc: &str) -> Result<Option<WireGhost>, BridgeError> {
        let id = self.document_id(doc)?;
        let Some((caret, text)) = self.ide.with_ai(|ai, ide| ai.current_ghost(ide, Some(id)))
        else {
            return Ok(None);
        };
        let document = self.ide.document(id).expect("exists");
        Ok(Some(WireGhost {
            revision: document.revision().0.to_string(),
            at: document.text.char_to_utf16_offset(caret),
            text,
        }))
    }

    /// Insert the suggestion as one undoable change (nothing is saved).
    pub fn ai_accept_ghost(&mut self, doc: &str) -> Result<bool, BridgeError> {
        let id = self.document_id(doc)?;
        match self.ide.with_ai(|ai, ide| ai.accept_ghost(ide, Some(id))) {
            Ok(done) => Ok(done.is_some()),
            Err(message) => Err(BridgeError::Refused(message)),
        }
    }

    pub fn ai_dismiss_ghost(&mut self) {
        self.ide.ai_mut().drop_ghost();
    }

    /// The user typed in `doc`: schedule an automatic suggestion after the
    /// pause, where the folder allows it.
    pub(crate) fn ai_typed(&mut self, id: DocumentId) {
        if self.ide.ai().service().is_none() {
            return;
        }
        self.inline_doc = Some(id);
        self.ide
            .with_ai(|ai, ide| ai.after_typing(ide, Some(id), true, std::time::Instant::now()));
    }

    // ---- debugger sharing ---------------------------------------------------

    /// The routes debugger state could go to, for the native confirmation.
    pub fn ai_debugger_destinations(&mut self) -> Result<Vec<String>, BridgeError> {
        self.ide
            .with_ai(|ai, ide| ai.debugger_destinations(ide))
            .map_err(BridgeError::Refused)
    }

    /// Debugger sharing, after the user confirmed it natively.
    pub fn ai_allow_debugger_approved(&mut self) -> Result<(), BridgeError> {
        let message = self
            .ide
            .with_ai(|ai, ide| ai.allow_debugger(ide))
            .map_err(BridgeError::Refused)?;
        self.emit_notice(&Notice::Info(message));
        Ok(())
    }

    pub fn ai_stop_debugger(&mut self) {
        self.ide.ai_mut().stop_debugger();
        self.emit_notice(&Notice::Info(
            "Debugger state is no longer shared with AI".into(),
        ));
    }

    // ---- agent ------------------------------------------------------------

    pub fn ai_agent_start(
        &mut self,
        objective: &str,
        accept_unknown_cost: bool,
    ) -> Result<(), BridgeError> {
        input(objective, "objective")?;
        self.ide
            .with_ai(|ai, ide| ai.agent_start(ide, objective, accept_unknown_cost))
            .map_err(BridgeError::Refused)
    }

    /// What the native confirmation of the plan or the task says.
    pub fn ai_agent_approval(&self) -> Result<(String, String), BridgeError> {
        use ide_ai::agent::AgentState;
        let run = self
            .ide
            .ai()
            .agent()
            .and_then(|a| a.run.as_ref())
            .ok_or_else(|| BridgeError::NotFound("agent run".into()))?;
        match run.state() {
            AgentState::PlanReady { .. } => Ok((
                "Approve the agent's plan?".into(),
                format!(
                    "The agent may then read files in this folder (not ignored or secret files) and send what it reads to {}. Changes are proposals you review, and each task needs your approval.",
                    run.destination()
                ),
            )),
            AgentState::NeedsApproval { plan, .. } => Ok((
                format!("Run “{}”?", plan.label),
                format!(
                    "{}\n\nIt runs with your workspace trust. Its actual exit status and test results are reported back.",
                    plan.details
                        .iter()
                        .map(|d| format!("• {d}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            )),
            _ => Err(BridgeError::Refused("nothing waits for approval".into())),
        }
    }

    /// Approve the plan or the task waiting, after the native confirmation.
    pub fn ai_agent_approve_approved(&mut self) -> Result<(), BridgeError> {
        use ide_ai::agent::AgentState;
        let state = self
            .ide
            .ai()
            .agent()
            .and_then(|a| a.run.as_ref())
            .map(|r| r.state().clone());
        let result = match state {
            Some(AgentState::PlanReady { .. }) => {
                self.ide.with_ai(|ai, ide| ai.agent_approve_plan(ide))
            }
            Some(AgentState::NeedsApproval { .. }) => {
                self.ide.with_ai(|ai, ide| ai.agent_approve_task(ide))
            }
            _ => return Err(BridgeError::Refused("nothing waits for approval".into())),
        };
        result.map_err(BridgeError::Refused)
    }

    pub fn ai_agent_action(&mut self, action: WireAgentAction) -> Result<(), BridgeError> {
        match action {
            WireAgentAction::DeclineTask => self
                .ide
                .with_ai(|ai, ide| ai.agent_decline_task(ide))
                .map_err(BridgeError::Refused)?,
            WireAgentAction::Stop => self
                .ide
                .with_ai(|ai, ide| ai.agent_stop(ide, "stopped by you")),
            WireAgentAction::Revoke => self.ide.with_ai(|ai, ide| ai.agent_revoke(ide)),
            WireAgentAction::New => self.ide.ai_mut().agent_new(),
            WireAgentAction::Review => {
                if let Some((proposal, _)) = self.ide.with_ai(|ai, ide| ai.agent_review(ide)) {
                    self.start_agent_review(proposal);
                }
            }
        }
        Ok(())
    }

    /// Deliver AI events, advance the agent and announce changes.
    pub(crate) fn report_ai_changes(&mut self) {
        let now = std::time::Instant::now();
        if self.ide.ai().inline.due.is_some() {
            let doc = self.inline_doc;
            self.ide
                .with_ai(|ai, ide| ai.after_typing(ide, doc, false, now));
        }
        for output in self.ide.take_ai_outputs() {
            match output {
                AiOutput::Notice(notice) => self.emit_notice(&notice),
                AiOutput::Review(proposal) => self.start_review(proposal),
            }
        }
        if self.ide.ai().version() != self.ai_seen {
            self.ai_seen = self.ide.ai().version();
            self.emit(Event::AiChanged);
        }
    }
}
