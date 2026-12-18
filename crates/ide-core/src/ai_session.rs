//! AI orchestration shared by every front end: the chat conversation,
//! previews awaiting approval, inline (ghost text) suggestions, the agent
//! run and debugger sharing.
//!
//! Front ends only draw this state and forward the user's choices. Every
//! request is prepared through `ide_ai::service::AiService` with the core
//! as `AiHost` and kept here, sealed, under a preview id: a front end
//! approves a preview by id and never holds or rebuilds the request. Edit
//! answers become proposals the front end opens for review; nothing is
//! applied or saved without the user. Provider settings and secrets stay
//! in the service.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_ai::agent::{AgentRun, AgentState};
use ide_ai::agents::{AgentDriver, Agents, BUILT_IN_AGENT};
use ide_ai::commands::{AiCommand, CommandSite};
use ide_ai::context::ContextBudget;
use ide_ai::conversation::Conversation;
use ide_ai::edit::parse_edit_plan;
use ide_ai::host::{AiHost, ContextRequest};
use ide_ai::inline::{GhostKey, InlineLimits, clean_suggestion};
use ide_ai::permission::{Operation, PathScope};
use ide_ai::registry::{AiRegistry, Purpose, ResolvedRoute, factory_for};
use ide_ai::run::{RunId, RunKind, RunLimits, RunState, Runs, RunsLimits};
use ide_ai::service::{AiJobId, AiService, Answer, Instruction, Prepared, SchedulerLimits};
use ide_ai::workflows::{TaskKind, Workflows};
use ide_ai::{AiError, AiEvent, ChatMessage};

use crate::ai_tools::{AgentTools, ToolSession};

#[path = "ai_interop.rs"]
mod interop;
use crate::config::{AI_HISTORY_BYTES, AI_HISTORY_TURNS, AiInlineSettings};
use crate::documents::DocumentId;
use crate::languages::provider::TaskAction;
use crate::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};
use crate::{Ide, Notice};
pub use interop::{ExternalToolInfo, Interop, MAX_ACTIVITY};

/// How long an inline opt-in lasts.
pub const INLINE_GRANT: Duration = Duration::from_secs(12 * 60 * 60);
/// How long a debugger sharing permission lasts at most.
pub const DEBUGGER_GRANT: Duration = Duration::from_secs(8 * 60 * 60);
/// While an agent tool runs (language server, tasks), poll this often.
const TOOL_POLL: Duration = Duration::from_millis(100);

/// A request the user started, kept so it can be retried (prepared again,
/// with fresh context, and previewed again).
#[derive(Debug, Clone)]
pub struct Pending {
    pub instruction: Instruction,
    pub requests: Vec<ContextRequest>,
    pub purpose: Purpose,
    /// Send earlier turns of the conversation with it.
    pub with_history: bool,
    /// What the conversation shows for the user's turn.
    pub shown: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Note,
}

#[derive(Debug, Clone)]
pub struct ChatTurn {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Attachment {
    pub label: String,
    pub request: ContextRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachKind {
    Selection,
    Symbol,
    Diagnostics,
    Search,
}

/// Why AI cannot be used right now, if it cannot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    Ready,
    NotConfigured(String),
    Disabled,
}

/// The conversation and the request being answered.
#[derive(Debug)]
pub struct Chat {
    pub attachments: Vec<Attachment>,
    pub turns: Vec<ChatTurn>,
    /// Earlier questions and answers sent as history; bounded.
    pub history: Conversation,
    pub history_loaded: bool,
    pub job: Option<AiJobId>,
    /// The request being answered (and retried on demand).
    pub pending: Option<Pending>,
    pub answer: Answer,
    /// Files shared with the running request, with their revisions.
    pub shared: Vec<(PathBuf, u64)>,
    pub model: String,
    pub sent_to: String,
    pub status: String,
    pub usage: Option<ide_ai::Usage>,
    pub pricing: Option<ide_ai::Pricing>,
    pub can_retry: bool,
    /// The paused debugger state the last answer was based on.
    pub debugger_revision: Option<u64>,
    /// Shown when that state is no longer current.
    pub debugger_note: Option<String>,
}

impl Default for Chat {
    fn default() -> Self {
        Self {
            attachments: Vec::new(),
            turns: Vec::new(),
            history: Conversation::new(AI_HISTORY_TURNS, AI_HISTORY_BYTES),
            history_loaded: false,
            job: None,
            pending: None,
            answer: Answer::Prose,
            shared: Vec::new(),
            model: String::new(),
            sent_to: String::new(),
            status: String::new(),
            usage: None,
            pricing: None,
            can_retry: false,
            debugger_revision: None,
            debugger_note: None,
        }
    }
}

/// A prepared request waiting for the user's approval. Only one is open;
/// preparing another replaces it.
#[derive(Debug)]
pub struct Preview {
    pub id: u64,
    pub prepared: Prepared,
    pub pending: Pending,
    /// The run waiting for the person's approval of this request.
    pub run: Option<RunId>,
}

#[derive(Debug)]
pub struct Ghost {
    pub key: GhostKey,
    pub job: Option<AiJobId>,
    pub raw: String,
    /// Shown text, once complete and cleaned.
    pub text: Option<String>,
}

/// Inline suggestion state for the active editor.
#[derive(Debug, Default)]
pub struct InlineState {
    pub ghost: Option<Ghost>,
    /// An automatic request due after the typing pause, for this state.
    pub due: Option<(Instant, GhostKey)>,
    /// The saved opt-ins (loaded once) and where they are saved.
    saved: Option<(crate::config::ConfigPaths, Vec<crate::config::InlineOptIn>)>,
}

/// Why a manual inline request did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineRefused {
    /// The folder's opt-in is needed first.
    NeedsOptIn,
    /// Not set up, nothing open, or refused; the message says why.
    Unavailable(String),
}

/// What the inline opt-in asks the user to allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineOffer {
    pub destination: String,
    pub remote: bool,
}

/// What a debugger command needs before it can be prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebuggerGate {
    Ready,
    /// The separate debugger sharing permission is needed first.
    NeedsConsent,
    NotPaused(String),
}

/// The agent run and the tools it acts through.
#[derive(Debug, Default)]
pub struct Agent {
    pub run: Option<AgentRun>,
    pub tools: AgentTools,
    /// The proposal call the open review belongs to.
    pub reviewing: Option<u64>,
}

/// Most outputs held for the frontend.
pub const MAX_OUTPUTS: usize = 64;

/// Something the front end shows, from [`Ide::take_ai_outputs`].
#[derive(Debug)]
pub enum AiOutput {
    Notice(Notice),
    /// An edit answer became a proposal: open it for review.
    Review(EditProposal),
}

pub struct AiSession {
    service: Option<AiService>,
    /// Called from the service's worker threads when there is news.
    wake: Arc<dyn Fn() + Send + Sync>,
    pub chat: Chat,
    preview: Option<Preview>,
    next_preview: u64,
    pub inline: InlineState,
    pub agent: Agent,
    /// Registered workflows (the built-in commands are entries).
    workflows: Workflows,
    /// Registered agents (Sorite's own loop is an entry).
    agents: Agents,
    /// Every run: one state machine for chat, workflows, edits, inline
    /// suggestions and agents.
    runs: Runs,
    /// The run each model job belongs to.
    job_runs: std::collections::HashMap<AiJobId, RunId>,
    /// The run of the current agent.
    agent_run: Option<RunId>,
    /// Interoperability adapters and their runs.
    interop: Interop,
    /// Produced by polling, until the frontend takes them (bounded).
    outputs: std::collections::VecDeque<AiOutput>,
    /// Moves whenever the state above may have changed.
    version: u64,
}

impl std::fmt::Debug for AiSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSession")
            .field("configured", &self.service.is_some())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

fn site_line(ide: &Ide, doc: DocumentId) -> Option<u32> {
    ide.document(doc)
        .map(|d| u32::try_from(d.text.char_to_line(d.selection.head) + 1).unwrap_or(u32::MAX))
}

fn destination(route: &ResolvedRoute) -> String {
    format!(
        "{} at {}, model {}",
        route.kind.label(),
        route.endpoint,
        route.route.model
    )
}

impl AiSession {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            service: None,
            wake,
            chat: Chat::default(),
            preview: None,
            next_preview: 0,
            inline: InlineState::default(),
            agent: Agent::default(),
            workflows: Workflows::built_in(),
            agents: Agents::built_in(),
            runs: Runs::new(RunsLimits::default()),
            job_runs: std::collections::HashMap::new(),
            agent_run: None,
            outputs: std::collections::VecDeque::new(),
            interop: Interop::default(),
            version: 0,
        }
    }

    /// Moves whenever the visible state may have changed.
    pub fn version(&self) -> u64 {
        self.version
    }

    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// The model providers registered for this session.
    pub fn interop_model_providers(&self) -> ide_ai::providers::ModelProviders {
        self.interop.model_providers.clone()
    }

    /// The service exists (AI was used this session).
    pub fn has_service(&self) -> bool {
        self.service.is_some()
    }

    pub fn service(&self) -> Option<&AiService> {
        self.service.as_ref()
    }

    pub fn service_mut(&mut self) -> Option<&mut AiService> {
        self.service.as_mut()
    }

    /// The AI service, created from the global settings the first time it
    /// is needed. No provider is contacted here.
    /// The budgets in the settings now (defaults without an `[ai]`
    /// section).
    fn budgets(ide: &Ide) -> crate::config::AiBudgetSettings {
        ide.settings()
            .ai
            .as_ref()
            .map(|a| a.budgets.clone())
            .unwrap_or_default()
    }

    /// Apply the session token limit from the settings before anything
    /// is sent, so a change takes effect at the next request.
    fn sync_budget(&mut self, ide: &Ide) {
        let limit = Self::budgets(ide).session_limit();
        if let Some(service) = self.service.as_mut() {
            service.set_token_limit(limit);
        }
    }

    /// Tokens spent this session and the limit, once AI is set up.
    pub fn token_budget(&self) -> Option<ide_ai::service::TokenBudget> {
        self.service.as_ref().map(AiService::token_budget)
    }

    pub fn ensure_service(&mut self, ide: &Ide) -> Result<(), String> {
        if self.service.is_none() {
            let Some(settings) = ide.settings().ai.clone() else {
                return Err(format!(
                    "Add an [ai] section to {} (see the AI documentation).",
                    ide.config_paths().settings().display()
                ));
            };
            let config = settings.to_config().map_err(|e| e.to_string())?;
            let providers = self.interop.model_providers.clone();
            // Keys come from the environment or, for `api_key_store`,
            // from the credential service's view of `ai/…` (never a file).
            let stored = ide.credentials.shared();
            let lookup = move |key: &str| match key.strip_prefix(ide_ai::CREDENTIAL_PREFIX) {
                Some(account) => stored.get(account),
                None => ide_ai::process_env(key),
            };
            let registry = AiRegistry::with_providers(
                config,
                factory_for(providers.clone()),
                Arc::new(lookup),
                providers,
            )
            .map_err(|e| e.to_string())?;
            let wake = self.wake.clone();
            self.service = Some(AiService::new(
                registry,
                SchedulerLimits::default(),
                Arc::new(move || wake()),
            ));
            self.changed();
        }
        self.sync_budget(ide);
        self.restore_inline(ide);
        Ok(())
    }

    /// The saved inline opt-ins, loaded on first use.
    fn saved_inline(&mut self, ide: &Ide) -> &mut Vec<crate::config::InlineOptIn> {
        let paths = ide.config_paths();
        if self.inline.saved.as_ref().is_none_or(|(p, _)| p != paths) {
            let loaded = crate::config::load_inline_opt_ins(paths);
            self.inline.saved = Some((paths.clone(), loaded));
        }
        &mut self.inline.saved.as_mut().expect("loaded above").1
    }

    /// Renew the folder's inline grant from its saved opt-in: only for the
    /// same folder and exactly the same route and endpoint, and only while
    /// the folder still allows sharing. Anything else asks again.
    fn restore_inline(&mut self, ide: &Ide) {
        // Loaded even when nothing is restored, so Stop Inline Suggestions
        // can always forget what was saved.
        self.saved_inline(ide);
        let (Some(route), Some(scope)) = (self.inline_route(), ide.ai_scope()) else {
            return;
        };
        if self.inline_granted(ide)
            || ide
                .authorize_in(crate::trust::Permission::ExternalSharing, &scope.root)
                .is_err()
        {
            return;
        }
        let wanted = crate::config::InlineOptIn {
            folder: scope.root.clone(),
            route: route.route.to_string(),
            endpoint: route.endpoint.as_str().to_owned(),
        };
        if !self.saved_inline(ide).contains(&wanted) {
            return;
        }
        let root = scope.root.clone();
        if let Some(service) = self.service.as_mut()
            && service
                .grant(
                    scope,
                    &route,
                    Operation::AutomaticCompletion,
                    PathScope::Under(root),
                    Instant::now() + INLINE_GRANT,
                )
                .is_ok()
        {
            self.changed();
        }
    }

    pub fn setup(&mut self, ide: &Ide) -> Setup {
        match self.ensure_service(ide) {
            Err(message) => Setup::NotConfigured(message),
            Ok(()) if self.service.as_ref().is_some_and(AiService::is_enabled) => Setup::Ready,
            Ok(()) => Setup::Disabled,
        }
    }

    /// The global AI switch: off cancels running requests and drops
    /// suggestions at once.
    pub fn set_enabled(&mut self, ide: &mut Ide, enabled: bool) {
        ide.set_ai_enabled(enabled);
        if let Some(service) = &mut self.service {
            service.set_enabled(enabled);
        }
        if !enabled {
            self.drop_ghost();
            self.preview = None;
        }
        self.changed();
    }

    // ---- conversation -----------------------------------------------------

    pub fn load_history(&mut self, ide: &Ide) {
        if self.chat.history_loaded {
            return;
        }
        self.chat.history_loaded = true;
        if ide.settings().ai.as_ref().is_some_and(|a| a.keep_history) {
            self.chat.history = crate::config::load_ai_history(ide.config_paths());
            for turn in self.chat.history.turns() {
                self.chat.turns.push(ChatTurn {
                    role: Role::User,
                    text: turn.question.clone(),
                });
                self.chat.turns.push(ChatTurn {
                    role: Role::Assistant,
                    text: turn.answer.clone(),
                });
            }
        }
        self.changed();
    }

    /// Where the user is, for contextual commands.
    pub fn command_site(
        ide: &Ide,
        active: Option<DocumentId>,
        action: Option<TaskAction>,
    ) -> CommandSite {
        let doc = active.and_then(|id| ide.document(id));
        let last_run = action.and_then(|action| {
            ide.task_runs()
                .into_iter()
                .filter(|r| r.action == action && r.state.is_finished())
                .max_by_key(|r| r.id.0)
                .map(|r| r.id.0)
        });
        CommandSite {
            document: doc.map(|d| d.id.as_u64()),
            line: doc.map(|d| {
                u32::try_from(d.text.char_to_line(d.selection.head) + 1).unwrap_or(u32::MAX)
            }),
            has_selection: doc.is_some_and(|d| !d.selection.is_empty()),
            last_run,
            profile: ide
                .performance_profiles()
                .into_iter()
                .filter(|p| p.summary.is_some())
                .map(|p| p.id.0)
                .max(),
            project: {
                let projects = ide.dependency_projects();
                doc.and_then(|d| {
                    projects
                        .iter()
                        .filter(|p| d.path.starts_with(&p.root))
                        .max_by_key(|p| p.root.components().count())
                })
                .or_else(|| (projects.len() == 1).then(|| &projects[0]))
                .map(|p| p.id.clone())
            },
            artifact: ide
                .artifacts()
                .iter()
                .filter(|a| a.inspection().is_some())
                .map(|a| a.id.0)
                .max(),
        }
    }

    /// A contextual command: runs its built-in workflow.
    pub fn command(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        command: AiCommand,
    ) -> Result<u64, String> {
        self.run_workflow(ide, active, command.id())
    }

    /// The workflow registry.
    pub fn workflows(&self) -> &Workflows {
        &self.workflows
    }

    pub fn workflows_mut(&mut self) -> &mut Workflows {
        &mut self.workflows
    }

    /// Run a registered workflow: build its context recipe at the user's
    /// site and prepare the preview.
    pub fn run_workflow(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        id: &str,
    ) -> Result<u64, String> {
        let workflow = self
            .workflows
            .get(id)
            .cloned()
            .ok_or_else(|| format!("no workflow `{id}` is registered"))?;
        // AI turned off is the answer, whatever the site lacks.
        if matches!(self.setup(ide), Setup::Disabled) {
            return Err("AI is turned off. Turn it on in View > AI Enabled.".into());
        }
        let action = workflow.task.map(|task| match task {
            TaskKind::Build => TaskAction::Build,
            TaskKind::Test => TaskAction::Test,
        });
        let site = Self::command_site(ide, active, action);
        let requests = workflow
            .context(&site)
            .map_err(|reason| format!("{}: {reason}", workflow.title))?;
        let purpose = workflow.purpose();
        let shown = workflow.title.clone().into_owned();
        self.prepare(
            ide,
            Pending {
                instruction: Instruction::Workflow(Box::new(workflow)),
                requests,
                purpose,
                with_history: false,
                shown,
            },
        )
    }

    /// Inline edit of the selection, from an instruction.
    pub fn edit_selection(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        instruction: String,
    ) -> Result<u64, String> {
        let Some(doc) = active else {
            return Err("Open a document and select code first".into());
        };
        let site = Self::command_site(ide, Some(doc), None);
        let mut requests = Vec::new();
        if site.has_selection {
            requests.push(ContextRequest::Selection {
                document: doc.as_u64(),
            });
        }
        requests.push(ContextRequest::Document {
            document: doc.as_u64(),
            around_line: site.line,
        });
        self.prepare(
            ide,
            Pending {
                shown: format!("Edit: {instruction}"),
                instruction: Instruction::Edit(instruction),
                requests,
                purpose: Purpose::Edit,
                with_history: false,
            },
        )
    }

    /// A message from the chat, with the attachments: asked (Chat) or as
    /// an edit proposal (Edit).
    pub fn ask(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        purpose: Purpose,
        text: &str,
    ) -> Result<u64, String> {
        let text = text.trim().to_owned();
        let mut requests: Vec<ContextRequest> = self
            .chat
            .attachments
            .iter()
            .map(|a| a.request.clone())
            .collect();
        let instruction = match purpose {
            Purpose::Edit => {
                if requests.is_empty()
                    && let Some(doc) = active
                {
                    requests.push(ContextRequest::Document {
                        document: doc.as_u64(),
                        around_line: site_line(ide, doc),
                    });
                }
                Instruction::Edit(text.clone())
            }
            _ => Instruction::Ask(text.clone()),
        };
        if text.is_empty() {
            return Err("Type a message first".into());
        }
        let labels: Vec<String> = self
            .chat
            .attachments
            .iter()
            .map(|a| a.label.clone())
            .collect();
        let shown = if labels.is_empty() {
            text
        } else {
            format!("{text}\n[attached: {}]", labels.join(", "))
        };
        self.prepare(
            ide,
            Pending {
                instruction,
                requests,
                purpose,
                with_history: purpose == Purpose::Chat,
                shown,
            },
        )
    }

    /// Prepare `pending` and keep its exact preview; returns its id.
    pub fn prepare(&mut self, ide: &Ide, pending: Pending) -> Result<u64, String> {
        if let Setup::NotConfigured(message) = self.setup(ide) {
            return Err(format!("AI is not set up. {message}"));
        }
        self.load_history(ide);
        let history: Vec<ChatMessage> = if pending.with_history {
            self.chat.history.messages()
        } else {
            Vec::new()
        };
        let Some(service) = self.service.as_ref() else {
            return Err("AI is not set up".into());
        };
        let result = service.prepare_with(
            ide,
            pending.purpose,
            pending.instruction.clone(),
            &pending.requests,
            &history,
            Self::budgets(ide).context(),
        );
        match result {
            Ok(prepared) => {
                let kind = match &pending.instruction {
                    Instruction::Workflow(_) => RunKind::Workflow,
                    Instruction::Edit(_) => RunKind::Edit,
                    _ => RunKind::Chat,
                };
                if let Some(old) = self.preview.take() {
                    self.run_end(old.run, RunState::Cancelled, "the preview was replaced");
                }
                let run = self
                    .runs
                    .start(
                        kind,
                        &pending.shown,
                        ide_contracts::wire::Origin::BuiltIn,
                        RunLimits::default(),
                        RunState::AwaitingApproval,
                        Instant::now(),
                    )
                    .map_err(|err| format!("Not prepared: {err}"))?;
                self.next_preview += 1;
                let id = self.next_preview;
                self.preview = Some(Preview {
                    id,
                    prepared,
                    pending,
                    run: Some(run),
                });
                self.changed();
                Ok(id)
            }
            Err(AiError::Disabled) => {
                Err("AI is turned off. Turn it on in View > AI Enabled.".into())
            }
            Err(AiError::NoContext(why)) => Err(format!("Nothing to send: {why}")),
            Err(err) => Err(format!("AI is unavailable here: {err}")),
        }
    }

    /// The open preview, if any.
    pub fn preview(&self) -> Option<&Preview> {
        self.preview.as_ref()
    }

    /// Close the preview without sending (only the one named).
    pub fn dismiss_preview(&mut self, id: u64) {
        if let Some(preview) = self.preview.take_if(|p| p.id == id) {
            self.run_end(preview.run, RunState::Cancelled, "the preview was closed");
            self.changed();
        }
    }

    /// The user approved preview `id`: send exactly that request. The
    /// service checks its seal, the folder's permissions and the shared
    /// sources again.
    pub fn send(&mut self, ide: &Ide, id: u64) -> Result<(), String> {
        let Some(Preview {
            prepared,
            pending,
            run,
            ..
        }) = self.preview.take_if(|p| p.id == id)
        else {
            return Err("Not sent: the preview was closed or replaced".into());
        };
        self.changed();
        let destination = prepared.destination();
        let shared = prepared.shared_files();
        let answer = prepared.answer;
        let pricing = prepared.route.pricing.clone();
        let model = prepared.route.route.model.to_string();
        let debugger = prepared
            .operations
            .contains(&Operation::ShareDebuggerState)
            .then(|| Self::debugger_revision(ide))
            .flatten();
        self.sync_budget(ide);
        let result = match &mut self.service {
            Some(service) => service.send(ide, prepared, Instant::now()),
            None => Err(AiError::Disabled),
        };
        // Sharing turned off, workspace switched, settings changed, a
        // source edited or AI switched off while the preview was open.
        let job = match result {
            Ok(job) => job,
            Err(err) => {
                let reason = format!("Not sent: {err}");
                self.run_end(run, RunState::Failed, &reason);
                return Err(reason);
            }
        };
        if let Some(run) = run {
            let _ = self.runs.transition(run, RunState::Running);
            self.job_runs.insert(job, run);
        }
        let chat = &mut self.chat;
        chat.turns.push(ChatTurn {
            role: Role::User,
            text: pending.shown.clone(),
        });
        chat.turns.push(ChatTurn {
            role: Role::Assistant,
            text: String::new(),
        });
        chat.job = Some(job);
        chat.pending = Some(pending);
        chat.answer = answer;
        chat.shared = shared;
        chat.model = model;
        chat.sent_to = format!("Sent to {destination}");
        chat.status = if answer == Answer::EditPlan {
            "Preparing a proposal…".into()
        } else {
            "Receiving…".into()
        };
        chat.usage = None;
        chat.pricing = pricing;
        chat.can_retry = false;
        chat.debugger_revision = debugger;
        chat.debugger_note = debugger.map(|_| {
            "Debugger answer: observed values come from the paused program, predictions from Sorite; anything else is the AI's hypothesis.".to_owned()
        });
        Ok(())
    }

    /// Stop the answer being received.
    pub fn cancel(&mut self) {
        if let (Some(job), Some(service)) = (self.chat.job, &mut self.service) {
            service.cancel(job);
            // The run ends now; a late event cannot revive it.
            if let Some(run) = self.job_runs.remove(&job) {
                self.runs.cancel(run, "stopped by the person");
            }
        }
        self.changed();
    }

    /// Prepare the last request again (fresh context, new preview).
    pub fn retry(&mut self, ide: &Ide) -> Result<Option<u64>, String> {
        match self.chat.pending.clone() {
            Some(pending) => self.prepare(ide, pending).map(Some),
            None => Ok(None),
        }
    }

    /// Clear the conversation and its saved history.
    pub fn clear(&mut self, ide: &Ide) -> Result<(), String> {
        self.cancel();
        self.chat.turns.clear();
        self.chat.history.clear();
        self.chat.pending = None;
        self.chat.can_retry = false;
        self.chat.status.clear();
        self.chat.usage = None;
        crate::config::clear_ai_history(ide.config_paths())
            .map_err(|err| format!("History not cleared: {err}"))
    }

    /// Attach a kind of context at the caret; checked now so a refusal is
    /// explained at once (and again when prepared and sent).
    pub fn attach(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        kind: AttachKind,
    ) -> Result<(), String> {
        let site = Self::command_site(ide, active, None);
        let (label, request) = match (kind, site.document) {
            (AttachKind::Search, _) => ("search results".to_owned(), ContextRequest::SearchResults),
            (_, None) => return Err("Open a document first".into()),
            (AttachKind::Selection, Some(document)) => (
                "selection".to_owned(),
                ContextRequest::Selection { document },
            ),
            (AttachKind::Symbol, Some(document)) => {
                let line = site.line.unwrap_or(1);
                (
                    format!("symbol at line {line}"),
                    ContextRequest::SymbolAt { document, line },
                )
            }
            (AttachKind::Diagnostics, Some(document)) => (
                "diagnostics".to_owned(),
                ContextRequest::Diagnostics {
                    document: Some(document),
                },
            ),
        };
        AiHost::ai_context(ide, &request).map_err(|err| format!("Cannot attach {label}: {err}"))?;
        if !self.chat.attachments.iter().any(|a| a.request == request) {
            self.chat.attachments.push(Attachment { label, request });
            self.changed();
        }
        Ok(())
    }

    /// Attach a workspace file by its path in the folder.
    pub fn attach_file(&mut self, ide: &Ide, input: &str) -> Result<(), String> {
        let input = input.trim();
        if input.is_empty() {
            return Ok(());
        }
        let request = ContextRequest::File {
            path: PathBuf::from(input),
        };
        AiHost::ai_context(ide, &request).map_err(|err| format!("Cannot attach {input}: {err}"))?;
        self.chat.attachments.push(Attachment {
            label: input.to_owned(),
            request,
        });
        self.changed();
        Ok(())
    }

    pub fn remove_attachment(&mut self, index: usize) {
        if index < self.chat.attachments.len() {
            self.chat.attachments.remove(index);
            self.changed();
        }
    }

    // ---- events -----------------------------------------------------------

    /// Deliver AI events to the conversation, the inline suggestion and the
    /// agent, and advance the agent.
    /// Nothing to poll: no service, or no run in flight.
    pub fn idle(&self) -> bool {
        if self.interop_busy() {
            return false;
        }
        self.service.is_none()
            || (self.runs.active().next().is_none()
                && self.service.as_ref().is_some_and(|s| s.active_jobs() == 0))
    }

    /// The core's poll (the session is owned by [`Ide`]).
    pub(crate) fn poll_owned(&mut self, ide: &mut Ide, now: Instant) {
        for output in self.poll(ide, now) {
            if self.outputs.len() >= MAX_OUTPUTS {
                // Keep proposals; drop the oldest notice.
                if let Some(at) = self
                    .outputs
                    .iter()
                    .position(|o| matches!(o, AiOutput::Notice(_)))
                {
                    self.outputs.remove(at);
                } else {
                    log::warn!("AI output dropped: the frontend is not taking them");
                    continue;
                }
            }
            self.outputs.push_back(output);
        }
    }

    /// Outputs since the last call.
    pub fn take_outputs(&mut self) -> Vec<AiOutput> {
        self.outputs.drain(..).collect()
    }

    /// Stop work at shutdown: model jobs and runs end as cancelled.
    pub fn shutdown(&mut self) {
        self.cancel();
        self.drop_ghost();
        if let Some(service) = &mut self.service {
            for job in self.job_runs.keys() {
                service.cancel(*job);
            }
        }
        let active: Vec<RunId> = self.runs.active().map(|r| r.id).collect();
        for run in active {
            self.runs.cancel(run, "Sorite is closing");
        }
        self.interop_shutdown();
    }

    fn poll(&mut self, ide: &mut Ide, now: Instant) -> Vec<AiOutput> {
        let mut out = Vec::new();
        for _ in self.runs.expire(now) {
            self.changed();
        }
        self.interop_tick(ide, now);
        let Some(service) = &mut self.service else {
            return out;
        };
        let events = service.poll(ide, now);
        if !events.is_empty() {
            self.changed();
        }
        for (job, event) in events {
            self.run_event(job, &event);
            if let Some(run) = self.agent.run.as_mut()
                && run.job() == Some(job)
            {
                run.on_event(job, &event);
                continue;
            }
            if self.chat.job == Some(job) {
                self.chat_event(ide, event, &mut out);
            } else if self.inline.ghost.as_ref().and_then(|g| g.job) == Some(job) {
                self.ghost_event(ide, event);
            }
        }
        self.agent_tick(ide, now, &mut out);
        self.sync_agent_run();
        out
    }

    // ---- runs ---------------------------------------------------------------

    /// Every run, one state machine (PF-015).
    pub fn runs(&self) -> &Runs {
        &self.runs
    }

    /// Observe run changes (bounded summaries; cannot change a run).
    pub fn observe_runs(
        &mut self,
        observer: Box<dyn ide_ai::run::RunObserver>,
    ) -> Result<(), ide_ai::run::RunError> {
        self.runs.observe(observer)
    }

    fn run_end(&mut self, run: Option<RunId>, state: RunState, reason: &str) {
        if let Some(run) = run {
            let _ = self.runs.finish(run, state, Some(reason));
        }
    }

    /// Count a model job's events against its run and end the run with
    /// the job.
    fn run_event(&mut self, job: AiJobId, event: &AiEvent) {
        let Some(&run) = self.job_runs.get(&job) else {
            return;
        };
        let end = match event {
            AiEvent::Chunk(text) => {
                if self.runs.account(run, 0, 0, text.len() as u64).is_err()
                    && let Some(service) = &mut self.service
                {
                    // A limit failed the run: stop the job too.
                    service.cancel(job);
                }
                None
            }
            AiEvent::Finished => Some((RunState::Completed, None)),
            AiEvent::Cancelled => Some((RunState::Cancelled, Some("cancelled".to_owned()))),
            AiEvent::Failed(message) => Some((RunState::Failed, Some(message.clone()))),
            AiEvent::Usage(_) | AiEvent::ToolCall(_) | AiEvent::Stopped(_) => None,
        };
        if let Some((state, reason)) = end {
            self.job_runs.remove(&job);
            if state == RunState::Completed {
                let _ = self.runs.account(run, 1, 0, 0);
            }
            let _ = self.runs.finish(run, state, reason.as_deref());
        }
    }

    /// Mirror the agent's own state machine into its run.
    fn sync_agent_run(&mut self) {
        let (Some(id), Some(agent)) = (self.agent_run, self.agent.run.as_ref()) else {
            return;
        };
        let (state, reason) = match agent.state() {
            AgentState::Planning | AgentState::Working => (RunState::Running, None),
            AgentState::PlanReady { .. }
            | AgentState::NeedsApproval { .. }
            | AgentState::ReviewingProposal { .. } => (RunState::AwaitingApproval, None),
            AgentState::RunningTool { .. } => (RunState::AwaitingTool, None),
            AgentState::Finished { .. } => (RunState::Completed, None),
            AgentState::Stopped { reason } => (RunState::Cancelled, Some(reason.as_str())),
            AgentState::Failed { reason } => (RunState::Failed, Some(reason.as_str())),
        };
        let Some(record) = self.runs.get(id) else {
            return;
        };
        let (turns, calls) = (agent.iterations(), agent.tool_calls());
        let (dt, dc) = (
            turns.saturating_sub(record.turns),
            calls.saturating_sub(record.tool_calls),
        );
        if record.state.is_terminal() {
            return;
        }
        if dt > 0 || dc > 0 {
            let _ = self.runs.account(id, dt, dc, 0);
        }
        let current = self.runs.get(id).map(|r| r.state);
        if current != Some(state) {
            // Awaiting states go back through Running.
            if current.is_some_and(|c| !c.can_move_to(state)) {
                let _ = self.runs.transition(id, RunState::Running);
            }
            let _ = self.runs.finish(id, state, reason);
            self.changed();
        }
    }

    /// When [`AiSession::poll`] should run again without news.
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let mut next = self.service.as_ref().and_then(AiService::next_deadline);
        let mut consider = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        if let Some(run) = &self.agent.run
            && !run.state().is_terminal()
        {
            consider(run.next_deadline());
            // Tool work (language server, tasks) finishes between polls.
            if matches!(run.state(), AgentState::RunningTool { .. }) {
                consider(Some(now + TOOL_POLL));
            }
        }
        consider(self.inline.due.as_ref().map(|(t, _)| *t));
        consider(self.interop_deadline(now));
        consider(self.runs.next_deadline());
        next
    }

    fn chat_event(&mut self, ide: &mut Ide, event: AiEvent, out: &mut Vec<AiOutput>) {
        let chat = &mut self.chat;
        fn reply(chat: &mut Chat) -> Option<&mut String> {
            chat.turns
                .last_mut()
                .filter(|t| t.role == Role::Assistant)
                .map(|t| &mut t.text)
        }
        match event {
            AiEvent::Chunk(text) => {
                if let Some(reply) = reply(chat) {
                    reply.push_str(&text);
                }
            }
            AiEvent::Usage(usage) => chat.usage = Some(usage),
            // No tools are offered in chat; the adapter validated it.
            AiEvent::ToolCall(_) => {}
            AiEvent::Stopped(ide_ai::StopReason::EndTurn) => {}
            AiEvent::Stopped(reason) => {
                chat.turns.push(ChatTurn {
                    role: Role::Note,
                    text: format!("The answer stopped early: {}", reason.label()),
                });
            }
            AiEvent::Finished => {
                chat.job = None;
                chat.status = "Done".into();
                chat.can_retry = true;
                self.finish_answer(ide, out);
            }
            AiEvent::Cancelled => {
                chat.job = None;
                chat.status = "Cancelled".into();
                chat.can_retry = true;
            }
            AiEvent::Failed(message) => {
                chat.job = None;
                chat.status = format!("Failed: {message}");
                chat.can_retry = true;
            }
        }
    }

    /// A complete answer: remembered (prose) or reviewed (edit proposal).
    fn finish_answer(&mut self, ide: &mut Ide, out: &mut Vec<AiOutput>) {
        let answer_text = self
            .chat
            .turns
            .iter()
            .rev()
            .find(|t| t.role == Role::Assistant)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        let Some(pending) = self.chat.pending.clone() else {
            return;
        };
        match self.chat.answer {
            Answer::Prose | Answer::Inline => {
                if pending.with_history {
                    self.chat.history.push(&pending.shown, &answer_text);
                    if ide.settings().ai.as_ref().is_some_and(|a| a.keep_history)
                        && let Err(err) =
                            crate::config::save_ai_history(ide.config_paths(), &self.chat.history)
                    {
                        out.push(AiOutput::Notice(Notice::Warning(format!(
                            "History not saved: {err}"
                        ))));
                    }
                }
            }
            Answer::EditPlan => {
                let plan = match parse_edit_plan(&answer_text) {
                    Ok(plan) => plan,
                    Err(err) => {
                        self.chat.turns.push(ChatTurn {
                            role: Role::Note,
                            text: format!("Nothing to review: {err}. Nothing was changed."),
                        });
                        return;
                    }
                };
                let title = format!("AI: {}", pending.instruction.title());
                match ide.proposal_from_plan(&title, &self.chat.model, &plan, &self.chat.shared) {
                    Ok(proposal) => {
                        self.chat.turns.push(ChatTurn {
                            role: Role::Note,
                            text: "Proposal opened for review.".into(),
                        });
                        out.push(AiOutput::Review(proposal));
                    }
                    Err(problems) => self.chat.turns.push(ChatTurn {
                        role: Role::Note,
                        text: format!(
                            "The proposal was refused and nothing was changed:\n- {}",
                            problems.join("\n- ")
                        ),
                    }),
                }
            }
        }
    }

    // ---- inline suggestions ----------------------------------------------

    pub fn inline_settings(ide: &Ide) -> AiInlineSettings {
        ide.settings()
            .ai
            .as_ref()
            .map(|a| a.inline.clone())
            .unwrap_or_default()
    }

    /// The key a suggestion for `active` would have now.
    pub fn ghost_key(&self, ide: &Ide, active: Option<DocumentId>) -> Option<GhostKey> {
        let doc = ide.document(active?)?;
        let service = self.service.as_ref()?;
        let range = doc.selection.range();
        Some(GhostKey {
            document: doc.id.as_u64(),
            revision: doc.revision().0,
            caret: doc.selection.head,
            selection: (range.start, range.end),
            generation: service.registry().generation(),
            epoch: ide.permission_epoch(),
        })
    }

    pub fn drop_ghost(&mut self) {
        if let Some(ghost) = self.inline.ghost.take() {
            if let (Some(job), Some(service)) = (ghost.job, &mut self.service) {
                service.cancel(job);
            }
            self.changed();
        }
        self.inline.due = None;
    }

    /// The suggestion for `active` (caret, text), if it is current; a
    /// stale one is dropped (edited, moved, closed, switched, settings or
    /// permission changed).
    pub fn current_ghost(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
    ) -> Option<(usize, String)> {
        let current = self.ghost_key(ide, active);
        let stale = self
            .inline
            .ghost
            .as_ref()
            .is_some_and(|g| Some(&g.key) != current.as_ref());
        if stale || !ide.ai_enabled() {
            self.drop_ghost();
        }
        let ghost = self.inline.ghost.as_ref()?;
        Some((ghost.key.caret, ghost.text.clone()?))
    }

    /// After the editor ran: schedule an automatic request after a typing
    /// pause, or send it once the pause is over. Returns when to look
    /// again.
    pub fn after_typing(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        typed: bool,
        now: Instant,
    ) -> Option<Instant> {
        if typed
            && self.inline_auto_allowed(ide)
            && let Some(key) = self.ghost_key(ide, active)
        {
            let delay = Self::inline_settings(ide).debounce();
            self.inline.due = Some((now + delay, key));
            return Some(now + delay);
        }
        let (due, key) = self.inline.due.clone()?;
        if Some(&key) != self.ghost_key(ide, active).as_ref() {
            // Typing or moving goes on: wait for the next pause.
            if !typed {
                self.inline.due = None;
            }
            None
        } else if now >= due {
            self.inline.due = None;
            if let Err(err) = self.request_inline(ide, active, false) {
                log::debug!("inline suggestion not requested: {err:?}");
            }
            None
        } else {
            Some(due)
        }
    }

    pub fn inline_route(&self) -> Option<ResolvedRoute> {
        self.service
            .as_ref()?
            .registry()
            .route(Purpose::Inline)
            .ok()
    }

    pub fn inline_granted(&self, ide: &Ide) -> bool {
        let (Some(service), Some(route), Some(scope)) =
            (self.service.as_ref(), self.inline_route(), ide.ai_scope())
        else {
            return false;
        };
        service.grants().has(
            &scope,
            &route.route,
            route.endpoint.as_str(),
            Operation::AutomaticCompletion,
            Instant::now(),
        )
    }

    pub fn inline_auto_allowed(&self, ide: &Ide) -> bool {
        let settings = Self::inline_settings(ide);
        if !settings.auto || !self.inline_granted(ide) {
            return false;
        }
        let local = self
            .inline_route()
            .is_some_and(|r| r.endpoint.is_loopback());
        local || settings.auto_remote
    }

    /// Ask for a suggestion at the caret. `manual` is the user's explicit
    /// trigger; it still needs the folder's inline opt-in.
    pub fn request_inline(
        &mut self,
        ide: &Ide,
        active: Option<DocumentId>,
        manual: bool,
    ) -> Result<(), InlineRefused> {
        if self.service.is_none() {
            return Err(InlineRefused::Unavailable("AI is not set up".into()));
        }
        if !self.inline_granted(ide) {
            return Err(if manual {
                InlineRefused::NeedsOptIn
            } else {
                InlineRefused::Unavailable("not allowed in this folder".into())
            });
        }
        let (Some(key), Some(doc)) = (self.ghost_key(ide, active), active) else {
            return Err(InlineRefused::Unavailable("no document".into()));
        };
        if self.inline.ghost.as_ref().is_some_and(|g| g.key == key) {
            return Ok(()); // already asked for exactly this state
        }
        self.drop_ghost();
        self.sync_budget(ide);
        let Some(service) = self.service.as_mut() else {
            return Err(InlineRefused::Unavailable("AI is not set up".into()));
        };
        let budget = ContextBudget {
            max_items: 1,
            max_bytes: 16 * 1024,
            ..ContextBudget::default()
        };
        let prepared = service.prepare_with(
            ide,
            Purpose::Inline,
            Instruction::Complete,
            &[ContextRequest::Caret {
                document: doc.as_u64(),
                offset: key.caret,
            }],
            &[],
            budget,
        );
        let job = prepared
            .and_then(|p| service.send_granted(ide, p, Instant::now()))
            .map_err(|err| InlineRefused::Unavailable(format!("No inline suggestion: {err}")))?;
        if let Ok(run) = self.runs.start(
            RunKind::Inline,
            "Inline suggestion",
            ide_contracts::wire::Origin::BuiltIn,
            RunLimits::default(),
            RunState::Running,
            Instant::now(),
        ) {
            self.job_runs.insert(job, run);
        }
        self.inline.ghost = Some(Ghost {
            key,
            job: Some(job),
            raw: String::new(),
            text: None,
        });
        self.changed();
        Ok(())
    }

    fn ghost_event(&mut self, ide: &Ide, event: AiEvent) {
        let limits = InlineLimits {
            max_lines: Self::inline_settings(ide).max_lines.clamp(1, 50),
            ..InlineLimits::default()
        };
        let Some(ghost) = &mut self.inline.ghost else {
            return;
        };
        match event {
            AiEvent::Chunk(text) => {
                // Bounded while streaming: a runaway answer is cut off.
                if ghost.raw.len() + text.len() > limits.max_bytes * 4 {
                    if let (Some(job), Some(service)) = (ghost.job, &mut self.service) {
                        service.cancel(job);
                    }
                } else {
                    ghost.raw.push_str(&text);
                }
            }
            AiEvent::Finished => {
                ghost.job = None;
                ghost.text = clean_suggestion(&ghost.raw, limits);
                if ghost.text.is_none() {
                    self.inline.ghost = None;
                }
            }
            AiEvent::Cancelled | AiEvent::Failed(_) => {
                self.inline.ghost = None;
            }
            AiEvent::Usage(_) | AiEvent::ToolCall(_) | AiEvent::Stopped(_) => {}
        }
    }

    /// Insert the suggestion as one undoable change through the common
    /// transaction flow, checked against the revision it was made for, and
    /// put the caret after it. Nothing is saved. Returns the document and
    /// caret on success.
    pub fn accept_ghost(
        &mut self,
        ide: &mut Ide,
        active: Option<DocumentId>,
    ) -> Result<Option<(DocumentId, usize)>, String> {
        let Some(ghost) = self.inline.ghost.take() else {
            return Ok(None);
        };
        self.inline.due = None;
        self.changed();
        let (Some(text), Some(doc)) = (ghost.text, active) else {
            return Ok(None);
        };
        if ghost.key.document != doc.as_u64() {
            return Ok(None);
        }
        let model = self
            .inline_route()
            .map(|r| r.route.to_string())
            .unwrap_or_default();
        let proposal = EditProposal {
            title: "Accept inline suggestion".into(),
            source: ProposalSource::Ai(model),
            explanation: String::new(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id: doc,
                    revision: crate::text::Revision(ghost.key.revision),
                },
                edits: vec![
                    TextChange::chars(ghost.key.caret..ghost.key.caret, text.clone()).expecting(""),
                ],
            }],
        };
        match ide.apply_proposal(&proposal, &|_, _| true) {
            Ok(_) => {
                let caret = ghost.key.caret + text.chars().count();
                ide.set_selection(doc, crate::text::Selection::caret(caret));
                Ok(Some((doc, caret)))
            }
            Err(conflicts) => Err(format!(
                "The suggestion no longer applies: {}",
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            )),
        }
    }

    /// What the folder's inline opt-in would allow (shown before asking).
    pub fn inline_offer(&mut self, ide: &Ide) -> Result<InlineOffer, String> {
        self.ensure_service(ide)
            .map_err(|message| format!("AI is not set up. {message}"))?;
        let Some(route) = self.inline_route() else {
            return Err("Inline suggestions need an `inline` route in the [ai] settings.".into());
        };
        if ide.ai_scope().is_none() {
            return Err("Open a folder first".into());
        }
        Ok(InlineOffer {
            destination: destination(&route),
            remote: !route.endpoint.is_loopback(),
        })
    }

    /// Record the folder's inline opt-in (until the session ends, at most
    /// [`INLINE_GRANT`]); returns the message to show.
    pub fn allow_inline(&mut self, ide: &Ide) -> Result<String, String> {
        let (Some(route), Some(scope)) = (self.inline_route(), ide.ai_scope()) else {
            return Err("Inline suggestions are not available here".into());
        };
        let root = scope.root.clone();
        let Some(service) = self.service.as_mut() else {
            return Err("AI is not set up".into());
        };
        let saved = crate::config::InlineOptIn {
            folder: root.clone(),
            route: route.route.to_string(),
            endpoint: route.endpoint.as_str().to_owned(),
        };
        service
            .grant(
                scope,
                &route,
                Operation::AutomaticCompletion,
                PathScope::Under(root),
                Instant::now() + INLINE_GRANT,
            )
            .map_err(|err| err.to_string())?;
        self.changed();
        // Saved, so the opt-in holds after a restart for this folder and
        // this destination only.
        let list = self.saved_inline(ide);
        list.retain(|o| o.folder != saved.folder);
        list.push(saved);
        let list = list.clone();
        let saved_note = match crate::config::save_inline_opt_ins(ide.config_paths(), &list) {
            Ok(()) => "",
            Err(err) => {
                log::warn!("saving the inline opt-in: {err}");
                " (it could not be saved, so it ends when Sorite closes)"
            }
        };
        Ok(format!(
            "Inline suggestions allowed in this folder{saved_note}. Trigger one with {}.",
            ide.keymap()
                .chord_for(crate::commands::ids::AI_INLINE_SUGGEST)
                .map_or_else(
                    || "the AI: Inline Suggestion command".into(),
                    |c| c.to_string()
                )
        ))
    }

    /// Stop inline suggestions: drop every folder's opt-in, saved ones
    /// included, and any suggestion.
    pub fn stop_inline(&mut self) {
        self.drop_ghost();
        if let Some(service) = &mut self.service {
            service.revoke_operation(Operation::AutomaticCompletion);
        }
        if let Some((paths, saved)) = &mut self.inline.saved {
            saved.clear();
            if let Err(err) = crate::config::save_inline_opt_ins(paths, &[]) {
                log::warn!("forgetting the inline opt-ins: {err}");
            }
        }
        self.changed();
    }

    // ---- debugger sharing ---------------------------------------------------

    /// Routes that may receive debugger state once allowed.
    pub fn debugger_routes(&self) -> Vec<ResolvedRoute> {
        let Some(service) = self.service.as_ref() else {
            return Vec::new();
        };
        [Purpose::Chat, Purpose::Edit, Purpose::Agent]
            .into_iter()
            .filter_map(|p| service.registry().route(p).ok())
            .collect()
    }

    pub fn debugger_shared(&self, ide: &Ide) -> bool {
        let (Some(service), Some(scope)) = (self.service.as_ref(), ide.ai_scope()) else {
            return false;
        };
        self.debugger_routes().iter().any(|r| {
            service.grants().has(
                &scope,
                &r.route,
                r.endpoint.as_str(),
                Operation::ShareDebuggerState,
                Instant::now(),
            )
        })
    }

    /// Where debugger state may go once allowed (shown before asking).
    pub fn debugger_destinations(&mut self, ide: &Ide) -> Result<Vec<String>, String> {
        self.ensure_service(ide)
            .map_err(|message| format!("AI is not set up. {message}"))?;
        let destinations: Vec<String> = self.debugger_routes().iter().map(destination).collect();
        if destinations.is_empty() || ide.ai_scope().is_none() {
            return Err("Open a folder and configure an AI route first".into());
        }
        Ok(destinations)
    }

    pub fn allow_debugger(&mut self, ide: &Ide) -> Result<String, String> {
        let Some(scope) = ide.ai_scope() else {
            return Err("Open a folder first".into());
        };
        let routes = self.debugger_routes();
        let Some(service) = self.service.as_mut() else {
            return Err("AI is not set up".into());
        };
        for route in routes {
            service
                .grant(
                    scope.clone(),
                    &route,
                    Operation::ShareDebuggerState,
                    PathScope::Files(Vec::new()),
                    Instant::now() + DEBUGGER_GRANT,
                )
                .map_err(|err| err.to_string())?;
        }
        self.changed();
        Ok("Debugger state may be shared with AI when you ask, until you close Sorite, switch folders, change permissions or choose AI: Stop Sharing Debugger State.".into())
    }

    pub fn stop_debugger(&mut self) {
        if let Some(service) = self.service.as_mut() {
            service.revoke_operation(Operation::ShareDebuggerState);
        }
        self.changed();
    }

    /// What a debugger command needs first.
    pub fn debugger_gate(&mut self, ide: &Ide, command: AiCommand) -> DebuggerGate {
        if ide.debug_snapshot().is_none() {
            return DebuggerGate::NotPaused(format!(
                "{}: the debugger is not paused",
                command.title()
            ));
        }
        if self.ensure_service(ide).is_ok() && !self.debugger_shared(ide) {
            return DebuggerGate::NeedsConsent;
        }
        DebuggerGate::Ready
    }

    /// The paused state an answer was based on, to mark it out of date.
    pub fn debugger_revision(ide: &Ide) -> Option<u64> {
        ide.ai_context(&ContextRequest::DebugSnapshot)
            .ok()
            .map(|item| item.revision)
    }

    /// Mark a debugger answer out of date once the program moved on.
    pub fn refresh_debugger_note(&mut self, ide: &Ide) {
        if let Some(revision) = self.chat.debugger_revision
            && Self::debugger_revision(ide) != Some(revision)
            && !self
                .chat
                .debugger_note
                .as_deref()
                .is_some_and(|n| n.starts_with("Out of date"))
        {
            self.chat.debugger_note = Some(
                "Out of date: the debugger resumed, stopped or changed frame after this answer was requested.".into(),
            );
            self.changed();
        }
    }

    // ---- agent ------------------------------------------------------------

    /// Whether the agent route's cost can be calculated (None: no agent
    /// route).
    pub fn agent_cost_known(&mut self, ide: &Ide) -> Option<bool> {
        self.ensure_service(ide).ok()?;
        AgentRun::cost_known(self.service.as_ref()?).ok()
    }

    pub fn agent_start(
        &mut self,
        ide: &Ide,
        objective: &str,
        accept_unknown_cost: bool,
    ) -> Result<(), String> {
        self.agent_start_with(ide, BUILT_IN_AGENT, objective, accept_unknown_cost)
    }

    /// The agent registry.
    pub fn agents(&self) -> &Agents {
        &self.agents
    }

    pub fn agents_mut(&mut self) -> &mut Agents {
        &mut self.agents
    }

    /// Start a run of a registered agent.
    pub fn agent_start_with(
        &mut self,
        ide: &Ide,
        agent: &str,
        objective: &str,
        accept_unknown_cost: bool,
    ) -> Result<(), String> {
        let descriptor = self
            .agents
            .get(agent)
            .cloned()
            .ok_or_else(|| format!("no agent `{agent}` is registered"))?;
        if let AgentDriver::External { adapter } = &descriptor.driver {
            return Err(format!(
                "{} runs through the adapter `{adapter}`; start it from there",
                descriptor.title
            ));
        }
        self.ensure_service(ide)
            .map_err(|message| format!("AI is not set up. {message}"))?;
        let Some(service) = self.service.as_mut() else {
            return Err("AI is not set up".into());
        };
        let model = service
            .registry()
            .route(Purpose::Agent)
            .map(|r| r.route.to_string())
            .unwrap_or_default();
        let run = AgentRun::start(
            service,
            ide,
            objective,
            Self::budgets(ide).cap_agent(descriptor.limits),
            accept_unknown_cost,
            Instant::now(),
        )
        .map_err(|err| format!("The agent cannot start: {err}"))?;
        let limits = run.limits();
        let id = self
            .runs
            .start(
                RunKind::Agent,
                objective,
                descriptor.origin.clone(),
                RunLimits {
                    max_turns: limits.max_iterations.saturating_add(1),
                    max_tool_calls: limits.max_tool_calls,
                    max_wall: limits.max_wall,
                    ..RunLimits::default()
                },
                RunState::Running,
                Instant::now(),
            )
            .map_err(|err| format!("The agent cannot start: {err}"))?;
        if let Some(old) = self.agent_run.replace(id) {
            self.runs.cancel(old, "a new agent run started");
        }
        self.agent.tools = AgentTools::new(&model);
        self.agent.run = Some(run);
        self.changed();
        Ok(())
    }

    /// Run `f` with the run, the service and the core as tool host.
    fn with_agent(
        &mut self,
        ide: &mut Ide,
        f: impl FnOnce(
            &mut AgentRun,
            &mut AiService,
            &mut ToolSession<'_>,
            Instant,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        self.sync_budget(ide);
        let (Some(run), Some(service)) = (self.agent.run.as_mut(), self.service.as_mut()) else {
            return Ok(());
        };
        let mut host = ToolSession {
            ide,
            tools: &mut self.agent.tools,
        };
        let result = f(run, service, &mut host, Instant::now());
        self.sync_agent_run();
        self.changed();
        result.map_err(|err| format!("Agent: {err}"))
    }

    pub fn agent_approve_plan(&mut self, ide: &mut Ide) -> Result<(), String> {
        self.with_agent(ide, |run, service, host, now| {
            run.approve_plan(service, host, now)
                .map_err(|e| e.to_string())
        })
    }

    /// The user approved the waiting task (a frontend's approval command):
    /// the approved plan becomes a one-use confirmation of exactly that
    /// plan for this run (see `ai_tools::run_task_operation`).
    pub fn agent_approve_task(&mut self, ide: &mut Ide) -> Result<(), String> {
        self.with_agent(ide, |run, service, host, now| {
            run.approve_execution(service, host, now)
                .map_err(|e| e.to_string())
        })
    }

    pub fn agent_decline_task(&mut self, ide: &mut Ide) -> Result<(), String> {
        self.with_agent(ide, |run, service, host, now| {
            run.decline_execution(service, host, now);
            Ok(())
        })
    }

    pub fn agent_stop(&mut self, ide: &mut Ide, reason: &str) {
        let _ = self.with_agent(ide, |run, service, host, now| {
            run.stop(service, host, reason, now);
            Ok(())
        });
    }

    /// Withdraw the run's permission; it stops on the next tick.
    pub fn agent_revoke(&mut self, ide: &mut Ide) {
        if let Some(service) = self.service.as_mut() {
            service.revoke_operation(Operation::AgentRun);
        }
        let mut out = Vec::new();
        self.agent_tick(ide, Instant::now(), &mut out);
        self.sync_agent_run();
    }

    /// Forget a finished run (New run).
    pub fn agent_new(&mut self) {
        if let Some(run) = self.agent_run.take() {
            self.runs.cancel(run, "a new agent run was started");
        }
        self.agent.run = None;
        self.agent.tools = AgentTools::default();
        self.agent.reviewing = None;
        self.changed();
    }

    /// The agent's proposal to review, with its preview; a proposal that
    /// cannot be applied is answered to the agent at once (None).
    pub fn agent_review(
        &mut self,
        ide: &Ide,
    ) -> Option<(EditProposal, Vec<crate::transaction::FilePreview>)> {
        let (call, proposal) = self
            .agent
            .tools
            .proposal_for_review()
            .map(|(c, p)| (c, p.clone()))?;
        self.changed();
        match ide.preview_proposal(&proposal) {
            Ok(preview) => {
                self.agent.reviewing = Some(call);
                Some((proposal, preview))
            }
            Err(conflicts) => {
                let why = conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                self.agent
                    .tools
                    .resolve_proposal(call, Err(format!("it cannot be applied: {why}")));
                None
            }
        }
    }

    /// Workspace-relative paths a proposal changes (what an agent is told
    /// it applied).
    pub fn proposal_files(ide: &Ide, proposal: &EditProposal) -> Vec<String> {
        let root = ide.workspace().map(|w| w.root().to_path_buf());
        proposal
            .changes
            .iter()
            .filter_map(|change| {
                let path = match &change.target {
                    ChangeTarget::Document { id, .. } => ide.document(*id)?.path.clone(),
                    ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => {
                        path.clone()
                    }
                };
                let relative = path.strip_prefix(root.as_deref()?).ok()?;
                Some(
                    relative
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                )
            })
            .collect()
    }

    /// The user finished reviewing the agent's proposal (`applied`: the
    /// files changed, or None when closed without applying).
    pub fn agent_review_done(&mut self, applied: Option<Vec<String>>) -> bool {
        let Some(call) = self.agent.reviewing.take() else {
            return false;
        };
        self.agent.tools.resolve_proposal(
            call,
            applied.ok_or_else(|| "the user closed the review without applying it".to_owned()),
        );
        self.changed();
        true
    }

    /// Advance the agent (limits, permissions, tool results, next step).
    fn agent_tick(&mut self, ide: &mut Ide, _now: Instant, out: &mut Vec<AiOutput>) {
        if self
            .agent
            .run
            .as_ref()
            .is_none_or(|r| r.state().is_terminal())
        {
            return;
        }
        let before = self.agent_signature();
        let version = self.version;
        if let Err(err) = self.with_agent(ide, |run, service, host, now| {
            run.tick(service, host, now);
            Ok(())
        }) {
            out.push(AiOutput::Notice(Notice::Info(err)));
        }
        // A tick that changed nothing visible is not news.
        if self.agent_signature() == before {
            self.version = version;
        }
    }

    /// What the agent panel shows, cheaply compared.
    fn agent_signature(&self) -> Option<(String, usize, String, usize)> {
        let run = self.agent.run.as_ref()?;
        Some((
            run.state().label(),
            run.activity().len(),
            format!("{}/{}", run.iterations(), run.tool_calls()),
            run.files().count(),
        ))
    }
}
