//! The AI workbench's contributions and its lazy activation (AW-004,
//! ADR 0082, agentic workbench spec 7.1).
//!
//! The AI host registers the Sessions and Agents views, the conversation
//! tab type, the AI workbench commands, the agent activity status item and
//! the AI settings section, with the ids `sorite.ai` keeps when it becomes
//! a bundled extension at EM-011, **only while AI is enabled**: with AI
//! off none of them exists (the registry is the one a build without AI
//! has). The safety indicator is reserved core chrome, never contributed.
//!
//! Registering is metadata only. The workbench is **activated** on first
//! use (an AI workbench command, showing one of its views, or showing a
//! conversation tab), never by restoring a layout: restored views and tabs
//! are placeholders until shown. Activation is where the conversation
//! store opens (AW-005); it is recorded with its cause and how long it
//! took. Switching AI off unregisters everything and forgets activation.

use std::time::{Duration, Instant};

use ide_contracts::Origin;

use crate::Ide;
use crate::ai_session::{AgentStart, AiSession, StartRefusal};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::conversation_store::{
    self, AssociatedRepo, Association, ConversationId, ConversationStore, ConversationSummary,
    ExportFormat, SearchResult, StoreError, TurnKind, TurnPage,
};
use crate::invalidations::Invalidation;
use crate::presentation::{
    Dock, Presentation, SettingsSectionDescriptor, Side, StatusItemDescriptor, StatusText,
    TabInstances, TabTypeDescriptor, ViewContent, ViewDescriptor,
};

/// The Sessions tool window (left bar): conversations of the workspace.
pub const SESSIONS_VIEW: &str = "sorite.ai.sessions";
/// The Agents tool window (right bar): agent runs and their controls.
pub const AGENTS_VIEW: &str = "sorite.ai.agents";
/// The conversation workspace tab type.
pub const CONVERSATION_TAB: &str = "sorite.ai.conversation";
/// Agent definitions, skills and instructions (P4-035A).
pub const GUIDANCE_TAB: &str = "sorite.ai.guidance";
/// The registered capabilities and who is given them.
pub const CAPABILITIES_TAB: &str = "sorite.ai.capabilities";
/// The adapters the host knows, and projects' MCP configuration.
pub const CONNECTIONS_TAB: &str = "sorite.ai.connections";
/// The status item counting active agent runs (not the safety indicator).
pub const ACTIVITY_STATUS: &str = "sorite.ai.activity";
/// The AI settings section.
pub const SETTINGS_SECTION: &str = "sorite.ai";
/// Who carries out the AI workbench commands: the window (they show views
/// and open tabs); the core lists them only while AI is on.
pub const COMMAND_OWNER: &str = "sorite.ai";
/// The AI workbench commands: id and title.
pub const COMMANDS: &[(&str, &str)] = &[
    ("sorite.ai.newConversation", "New Conversation"),
    ("sorite.ai.showSessions", "Show Sessions"),
    ("sorite.ai.showAgents", "Show Agents"),
    ("sorite.ai.manageGuidance", "Agents & Skills"),
    ("sorite.ai.showCapabilities", "Capabilities"),
    ("sorite.ai.showConnections", "MCP Connections"),
];
/// Most conversation tabs open at once in one window.
pub const MAX_CONVERSATION_TABS: u32 = 32;

/// What first used the AI workbench.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationCause {
    Command(String),
    View(String),
    ConversationTab,
}

/// The first use, and how long activation took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub cause: ActivationCause,
    pub took: Duration,
    /// Of it to find the kept conversations; the rest wakes extensions.
    pub conversations: Duration,
}

/// Whether the contributions are registered and the workbench active.
#[derive(Debug, Default)]
pub(crate) struct AiWorkbench {
    registered: bool,
    activation: Option<Activation>,
}

fn entries() -> Vec<Presentation> {
    let view = |id: &str, title: &str, dock: Dock| {
        Presentation::View(ViewDescriptor {
            id: id.into(),
            title: title.into(),
            icon: Some("ai".into()),
            default_dock: dock,
            when: Vec::new(),
            content: ViewContent::BuiltIn,
            refresh_on: Vec::new(),
            badge: None,
            origin: Origin::BuiltIn,
        })
    };
    let single = |id: &str, title: &str| {
        Presentation::TabType(TabTypeDescriptor {
            id: id.into(),
            title: title.into(),
            icon: Some("ai".into()),
            content: ViewContent::BuiltIn,
            instances: TabInstances::Single,
            describe: None,
            restore: true,
            confirm_close: false,
            origin: Origin::BuiltIn,
        })
    };
    vec![
        single(GUIDANCE_TAB, "Agents & Skills"),
        single(CAPABILITIES_TAB, "Capabilities"),
        single(CONNECTIONS_TAB, "MCP Connections"),
        view(SESSIONS_VIEW, "Sessions", Dock::Left),
        view(AGENTS_VIEW, "Agents", Dock::Right),
        Presentation::TabType(TabTypeDescriptor {
            id: CONVERSATION_TAB.into(),
            title: "Conversation".into(),
            icon: Some("ai".into()),
            content: ViewContent::BuiltIn,
            instances: TabInstances::Many {
                max: MAX_CONVERSATION_TABS,
            },
            describe: None,
            restore: true,
            confirm_close: false,
            origin: Origin::BuiltIn,
        }),
        Presentation::StatusItem(StatusItemDescriptor {
            id: ACTIVITY_STATUS.into(),
            side: Side::Right,
            priority: 50,
            command: Some("sorite.ai.showAgents".into()),
            text: StatusText::BuiltIn,
            label: None,
            refresh_on: Vec::new(),
            tooltip: Some("Active agent runs".into()),
            origin: Origin::BuiltIn,
        }),
        Presentation::SettingsSection(SettingsSectionDescriptor {
            id: SETTINGS_SECTION.into(),
            title: "AI".into(),
            origin: Origin::BuiltIn,
        }),
    ]
}

/// Ids of every presentation entry the AI workbench registers.
pub fn presentation_ids() -> Vec<String> {
    entries().iter().map(|e| e.id().to_owned()).collect()
}

fn commands() -> Vec<CommandDescriptor> {
    COMMANDS
        .iter()
        .map(|(id, title)| CommandDescriptor::frontend(COMMAND_OWNER, id, title, "AI", &[]))
        .collect()
}

impl Ide {
    /// Register the AI workbench's contributions when AI is on and remove
    /// them when it is off. Called where the AI setting can change; does
    /// nothing when they already match.
    pub(crate) fn ai_workbench_sync(&mut self) {
        let want = self.ai_enabled();
        if want == self.ai_workbench.registered {
            return;
        }
        if want {
            // Agent process trees an earlier session left behind (ADR
            // 0102): removed or listed for the person, at AI on only.
            let _ = self.agent_recover_residuals();
            // Commands first: the status item names one.
            for err in self.register_commands(commands()) {
                debug_assert!(false, "AI workbench command: {err}");
            }
            for entry in entries() {
                if let Err(err) = self.register_presentation(entry) {
                    debug_assert!(false, "AI workbench contribution: {err}");
                }
            }
        } else {
            for id in presentation_ids() {
                self.unregister_first_party_presentation(&id);
            }
            let owner = CommandSource::Frontend(COMMAND_OWNER.into());
            for (id, _) in COMMANDS {
                self.unregister_command(id, &owner);
            }
            self.close_guidance();
            self.forget_mcp_files();
            self.ai_workbench.activation = None;
            // Closed; its files are kept.
            if self.conversations.take().is_some() {
                self.mark(Invalidation::Conversations);
            }
        }
        self.ai_workbench.registered = want;
    }

    /// Whether conversations are written to the store's files.
    fn keep_history(&self) -> bool {
        self.settings().ai.as_ref().is_some_and(|a| a.keep_history)
    }

    /// Open the conversation store (on activation), or reopen it when
    /// `[ai] keep_history` changed while it was open.
    fn open_conversations(&mut self) {
        let persist = self.keep_history();
        if self
            .conversations
            .as_ref()
            .is_some_and(|s| s.persistent() == persist)
        {
            return;
        }
        let dir = persist.then(|| self.config_paths().conversations());
        let legacy = persist.then(|| crate::config::load_ai_history(self.config_paths()));
        let workspace = self.extension_workspace_key();
        // The one open now writes what it has first.
        self.conversations = None;
        self.conversations = Some(ConversationStore::open(
            dir,
            legacy,
            &workspace,
            conversation_store::now(),
            Some(self.waker_handle()),
        ));
        self.mark(Invalidation::Conversations);
    }

    /// Activate the AI workbench on its first use (the window calls this
    /// when an AI workbench command runs, one of its views is shown or a
    /// conversation tab is shown; never when a layout is restored).
    /// Refused while AI is off. Later calls return the first activation.
    pub fn activate_ai_workbench(&mut self, cause: ActivationCause) -> Result<Activation, String> {
        if !self.ai_enabled() || !self.ai_workbench.registered {
            return Err("AI is turned off".into());
        }
        if let Some(done) = &self.ai_workbench.activation {
            return Ok(done.clone());
        }
        let started = Instant::now();
        self.open_conversations();
        let conversations = started.elapsed();
        // Sorite AI and the model provider kinds wake with it (EM-011).
        self.activate_extensions(
            &ide_extensions::ActivationEvent::View(crate::ai_providers::AI_SURFACE.to_owned()),
            None,
        );
        let activation = Activation {
            cause,
            took: started.elapsed(),
            conversations,
        };
        self.ai_workbench.activation = Some(activation.clone());
        self.mark(Invalidation::Ai);
        Ok(activation)
    }

    /// The AI workbench's first use, if it has been used since AI was
    /// last switched on.
    pub fn ai_workbench_activation(&self) -> Option<&Activation> {
        self.ai_workbench.activation.as_ref()
    }
}

/// Conversations (AW-005): the AI host's API over the store. Every call
/// is refused until the AI workbench is active (AI on and first used).
/// Nothing here grants, starts or resumes anything.
impl Ide {
    fn store(&mut self) -> Result<&mut ConversationStore, String> {
        if self.keep_history() != self.conversations.as_ref().is_some_and(|s| s.persistent())
            && self.conversations.is_some()
        {
            self.open_conversations();
        }
        self.conversations
            .as_mut()
            .ok_or_else(|| "Sorite AI is not active".to_owned())
    }

    fn stored<T>(&mut self, result: Result<T, StoreError>) -> Result<T, String> {
        if result.is_ok() {
            self.mark(Invalidation::Conversations);
        }
        result.map_err(|e| e.to_string())
    }

    /// The identity conversations of this workspace carry.
    pub fn conversation_workspace(&self) -> String {
        self.extension_workspace_key()
    }

    /// Whether the store is open, and whether it writes files.
    pub fn conversations_open(&self) -> Option<bool> {
        self.conversations
            .as_ref()
            .map(ConversationStore::persistent)
    }

    /// Conversations of this workspace (or of all, `all_workspaces`),
    /// newest activity first; archived ones only when `archived`.
    pub fn conversation_list(
        &self,
        archived: bool,
        all_workspaces: bool,
    ) -> Vec<ConversationSummary> {
        let Some(store) = &self.conversations else {
            return Vec::new();
        };
        let workspace = (!all_workspaces).then(|| self.extension_workspace_key());
        store.list(archived, workspace.as_deref())
    }

    pub fn conversation(&self, id: &ConversationId) -> Option<ConversationSummary> {
        self.conversations.as_ref()?.summary(id)
    }

    /// Create a conversation with its first message (conversations exist
    /// from their first send). The title is the message's first line.
    pub fn conversation_start(&mut self, prompt: &str) -> Result<ConversationId, String> {
        let workspace = self.extension_workspace_key();
        let now = conversation_store::now();
        let store = self.store()?;
        let created = store.create(prompt, &workspace, now).and_then(|id| {
            match store.append(&id, TurnKind::Prompt, prompt, now) {
                Ok(()) => Ok(id),
                Err(err) => {
                    let _ = store.delete(&id);
                    Err(err)
                }
            }
        });
        self.stored(created)
    }

    pub fn conversation_append(
        &mut self,
        id: &ConversationId,
        kind: TurnKind,
        text: &str,
    ) -> Result<(), String> {
        let now = conversation_store::now();
        let result = self.store()?.append(id, kind, text, now);
        self.stored(result)
    }

    /// Turns `start..start + count` (at most 256), read from the chunks
    /// they are in.
    pub fn conversation_turns(
        &mut self,
        id: &ConversationId,
        start: u32,
        count: usize,
    ) -> Result<TurnPage, String> {
        self.store()?
            .turns(id, start, count)
            .map_err(|e| e.to_string())
    }

    pub fn conversation_rename(&mut self, id: &ConversationId, title: &str) -> Result<(), String> {
        let result = self.store()?.rename(id, title);
        self.stored(result)
    }

    /// Archive a conversation, or reopen an archived one.
    pub fn conversation_archive(
        &mut self,
        id: &ConversationId,
        archived: bool,
    ) -> Result<(), String> {
        let now = conversation_store::now();
        let result = self.store()?.set_archived(id, archived, now);
        self.stored(result)
    }

    /// Delete a conversation and its files.
    pub fn conversation_delete(&mut self, id: &ConversationId) -> Result<(), String> {
        let result = self.store()?.delete(id);
        self.stored(result)
    }

    /// Search titles, and turn text when `text` (bounded; `partial` says
    /// when the budget ran out).
    pub fn conversation_search(
        &mut self,
        query: &str,
        text: bool,
        all_workspaces: bool,
    ) -> Result<SearchResult, String> {
        let workspace = (!all_workspaces).then(|| self.extension_workspace_key());
        Ok(self.store()?.search(query, text, workspace.as_deref()))
    }

    pub fn conversation_export(
        &mut self,
        id: &ConversationId,
        format: ExportFormat,
    ) -> Result<String, String> {
        self.store()?.export(id, format).map_err(|e| e.to_string())
    }

    /// Export conversation `id` to `dest`, a new file the person picked
    /// in a save dialog; an existing file is never replaced.
    pub fn conversation_export_to(
        &mut self,
        id: &ConversationId,
        format: ExportFormat,
        dest: &std::path::Path,
    ) -> Result<(), String> {
        self.store()?.export_to(id, format, dest)
    }

    /// Choose the model of a conversation (`provider/model`, one the AI
    /// settings configure), or `None` for the chat route. Sharing grants
    /// stay bound to provider, model and endpoint (ADR 0056): the next
    /// request to a new destination asks again; nothing is carried over.
    pub fn conversation_set_model(
        &mut self,
        id: &ConversationId,
        model: Option<&str>,
    ) -> Result<(), String> {
        if let Some(model) = model {
            let config = self
                .settings()
                .ai
                .as_ref()
                .ok_or("AI is not configured")?
                .to_config()
                .map_err(|e| e.to_string())?;
            let (provider, name) = model
                .split_once('/')
                .ok_or("choose a model as provider/model")?;
            let known = config.providers.iter().any(|p| {
                p.id.as_str() == provider && p.models.iter().any(|m| m.id.as_str() == name)
            });
            if !known {
                return Err(format!("`{model}` is not a configured model"));
            }
        }
        let result = self.store()?.set_model(id, model.map(str::to_owned));
        self.stored(result)
    }

    /// Record what a run of the conversation started in: the workspace,
    /// its folders and their repositories. Metadata for the person and for
    /// filtering; it never authorises anything.
    pub fn conversation_note_run_start(&mut self, id: &ConversationId) -> Result<(), String> {
        let linked = self.vcs_linked_worktrees();
        let association = Association {
            at: conversation_store::now(),
            workspace: self.extension_workspace_key(),
            roots: self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect(),
            repositories: self
                .vcs_repositories()
                .into_iter()
                .take(conversation_store::MAX_ASSOCIATED_REPOS)
                .map(|r| AssociatedRepo {
                    linked_worktree: linked.contains(&r.root),
                    provider: r.provider,
                    root: r.root,
                    revision: r.revision.map(|v| v.chars().take(256).collect()),
                })
                .collect(),
        };
        let result = self.store()?.associate(id, association);
        self.stored(result)
    }

    /// Damaged conversations the store skipped when it opened.
    pub fn conversation_problems(&self) -> Vec<String> {
        self.conversations
            .as_ref()
            .map(|s| s.problems().to_vec())
            .unwrap_or_default()
    }

    /// Conversations whose newest messages are not on disk, and why. They
    /// stay readable; saving is tried again with the next change and when
    /// AI is turned off or Sorite closes.
    pub fn conversations_unsaved(&self) -> Vec<String> {
        self.conversations
            .as_ref()
            .map(ConversationStore::unsaved)
            .unwrap_or_default()
    }

    /// Wait until every conversation is on disk, or could not be written
    /// (tests that read the files).
    #[cfg(any(test, feature = "testing"))]
    pub fn conversations_flush(&self) {
        if let Some(store) = &self.conversations {
            store.flush();
        }
    }

    /// Bytes of turns held in the chunk cache, and in the whole store.
    pub fn conversation_memory(&self) -> (usize, u64) {
        self.conversations
            .as_ref()
            .map_or((0, 0), |s| (s.cache_bytes(), s.total_bytes()))
    }

    /// Apply the archive retention as if it were `now` (tests).
    #[cfg(any(test, feature = "testing"))]
    pub fn conversation_retention_at(&mut self, now: u64) -> usize {
        let removed = self
            .conversations
            .as_mut()
            .map_or(0, |s| s.apply_retention(now));
        if removed > 0 {
            self.mark(Invalidation::Conversations);
        }
        removed
    }
}

/// The project files the person ticked for one run, and the review they
/// agreed to, if they saw it already (AW-015).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFiles {
    pub chosen: Vec<std::path::PathBuf>,
    pub approved: Option<String>,
}

/// Agent runs in conversations (AW-006).
impl Ide {
    /// Write queued run outcomes into their conversations (a run summary
    /// turn each). A conversation that is gone or a store that is closed
    /// drops the summary; nothing else depends on it.
    pub(crate) fn write_run_endings(&mut self) {
        // Said once, however many messages wait: the disk is what is wrong.
        let unsaved = (self.conversations.as_mut()).and_then(ConversationStore::take_warning);
        if let Some(why) = unsaved {
            self.notices.push(crate::Notice::Warning(format!(
                "Conversation {why}. It stays open here; Sorite tries again with your next message."
            )));
        }
        let Some(endings) = self.ai.as_deref_mut().map(AiSession::take_run_endings) else {
            return;
        };
        let now = conversation_store::now();
        let mut wrote = false;
        for ending in endings {
            if let Some(store) = self.conversations.as_mut() {
                wrote |= store
                    .append(
                        &ending.conversation,
                        TurnKind::RunSummary,
                        &ending.summary,
                        now,
                    )
                    .is_ok();
            }
        }
        if wrote {
            self.mark(Invalidation::Conversations);
        }
    }

    /// Start an agent run in a conversation: a new run (resuming never
    /// revives an earlier one), whose objective carries a bounded excerpt
    /// of the conversation for the person to see in the plan. No charter,
    /// grant or approval of an earlier run is carried over. The prompt is
    /// written to the conversation and the run's context recorded.
    pub fn conversation_run(
        &mut self,
        id: &ConversationId,
        objective: &str,
        writes: bool,
        accept_unknown_cost: bool,
    ) -> Result<ide_ai::run::RunId, StartRefusal> {
        self.conversation_run_with(
            id,
            objective,
            writes,
            accept_unknown_cost,
            &RunFiles::default(),
        )
    }

    /// [`conversation_run`](Self::conversation_run) with project files.
    pub fn conversation_run_with(
        &mut self,
        id: &ConversationId,
        objective: &str,
        writes: bool,
        accept_unknown_cost: bool,
        files: &RunFiles,
    ) -> Result<ide_ai::run::RunId, StartRefusal> {
        let (history, turns) = self
            .conversation_history_excerpt(id)
            .map_err(StartRefusal::Other)?;
        let model = self.conversation(id).and_then(|c| c.model);
        if !history.is_empty() {
            // W14: history leaves only to a destination the person agreed
            // to for this conversation; a new model or endpoint asks again.
            let destination = self
                .with_ai(|ai, ide| ai.agent_destination(ide, model.as_deref()))
                .map_err(StartRefusal::Other)?;
            if self.ai().history_consent(id) != Some(destination.as_str()) {
                return Err(StartRefusal::History { destination, turns });
            }
        }
        let start = AgentStart {
            accept_unknown_cost,
            conversation: Some(id.clone()),
            history: (!history.is_empty()).then_some(history),
            writes,
            model,
            files: files.chosen.clone(),
            approved: files.approved.clone(),
            ..AgentStart::new(objective)
        };
        let run = self.with_ai(|ai, ide| ai.agent_start_run(ide, start))?;
        let _ = self.conversation_append(id, TurnKind::Prompt, objective);
        let _ = self.conversation_note_run_start(id);
        Ok(run)
    }

    /// Start a new conversation with `prompt` and its first agent run (a
    /// conversation exists from its first send). Nothing earlier is sent,
    /// so no history consent is asked. When the run cannot start, the
    /// conversation is not kept.
    pub fn conversation_new_run(
        &mut self,
        prompt: &str,
        writes: bool,
        accept_unknown_cost: bool,
    ) -> Result<(ConversationId, ide_ai::run::RunId), StartRefusal> {
        self.conversation_new_run_with(prompt, writes, accept_unknown_cost, &RunFiles::default())
    }

    /// [`conversation_new_run`](Self::conversation_new_run) with project
    /// files.
    pub fn conversation_new_run_with(
        &mut self,
        prompt: &str,
        writes: bool,
        accept_unknown_cost: bool,
        files: &RunFiles,
    ) -> Result<(ConversationId, ide_ai::run::RunId), StartRefusal> {
        let id = self
            .conversation_start(prompt)
            .map_err(StartRefusal::Other)?;
        let start = AgentStart {
            accept_unknown_cost,
            conversation: Some(id.clone()),
            writes,
            files: files.chosen.clone(),
            approved: files.approved.clone(),
            ..AgentStart::new(prompt)
        };
        match self.with_ai(|ai, ide| ai.agent_start_run(ide, start)) {
            Ok(run) => {
                let _ = self.conversation_note_run_start(&id);
                Ok((id, run))
            }
            Err(refusal) => {
                let _ = self.conversation_delete(&id);
                Err(refusal)
            }
        }
    }

    /// The conversation the chat answers in, if any.
    pub fn chat_conversation(&self) -> Option<&ConversationId> {
        self.ai().chat.conversation.as_ref()
    }

    /// Point the chat at conversation `id` (or at a new one with `None`):
    /// the chat starts afresh with that conversation's latest questions
    /// and answers as its history. Refused while an answer is written.
    pub fn chat_bind(&mut self, id: Option<ConversationId>) -> Result<(), String> {
        if self.ai().chat.conversation == id {
            return Ok(());
        }
        if self.ai().chat.job.is_some() {
            return Err("an answer is still being written; wait for it or cancel it".into());
        }
        let mut pairs = Vec::new();
        if let Some(id) = &id {
            let total = self
                .conversation(id)
                .ok_or("the conversation does not exist")?
                .turns;
            let take = crate::config::AI_HISTORY_TURNS as u32 * 2;
            let page = self.conversation_turns(id, total.saturating_sub(take), take as usize)?;
            let mut question: Option<String> = None;
            for turn in page.turns {
                match turn.kind {
                    TurnKind::Prompt => question = Some(turn.text),
                    TurnKind::Answer => {
                        if let Some(q) = question.take() {
                            pairs.push((q, turn.text));
                        }
                    }
                    _ => {}
                }
            }
        }
        let ai = self.ai_mut();
        ai.chat.turns.clear();
        ai.chat.history.clear();
        for (q, a) in &pairs {
            ai.chat.history.push(q, a);
        }
        ai.chat.history_loaded = true;
        ai.chat.pending = None;
        ai.chat.can_retry = false;
        ai.chat.status.clear();
        ai.chat.usage = None;
        ai.chat.conversation = id;
        self.mark(Invalidation::Ai);
        Ok(())
    }

    /// Send the previewed chat request `preview` (the person approved it)
    /// in the chat's conversation, made now from the request's text when
    /// the chat has none. The question is written to the conversation.
    pub fn chat_send(&mut self, preview: u64) -> Result<ConversationId, String> {
        let shown = self
            .ai()
            .preview()
            .filter(|p| p.id == preview)
            .map(|p| p.pending.shown.clone())
            .ok_or("Not sent: the preview was closed or replaced")?;
        self.activate_ai_workbench(ActivationCause::ConversationTab)?;
        let id = match self.ai().chat.conversation.clone() {
            Some(id) if self.conversation(&id).is_some() => id,
            _ => {
                let workspace = self.extension_workspace_key();
                let now = conversation_store::now();
                let created = self.store()?.create(&shown, &workspace, now);
                let id = self.stored(created)?;
                self.ai_mut().chat.conversation = Some(id.clone());
                id
            }
        };
        self.with_ai(|ai, ide| ai.send(ide, preview))?;
        self.conversation_append(&id, TurnKind::Prompt, &shown)?;
        Ok(id)
    }

    /// The person agreed, in first-party chrome, that conversation `id`'s
    /// history may go to `destination` (as [`StartRefusal::History`] named
    /// it). Refused when the destination changed meanwhile. Kept in memory
    /// until AI is turned off; it grants no workspace access.
    pub fn conversation_allow_history(
        &mut self,
        id: &ConversationId,
        destination: &str,
    ) -> Result<(), String> {
        let model = self
            .conversation(id)
            .ok_or("the conversation does not exist")?
            .model;
        let now = self.with_ai(|ai, ide| ai.agent_destination(ide, model.as_deref()))?;
        if now != destination {
            return Err("the model or provider changed; look at it again".into());
        }
        self.ai_mut().set_history_consent(id, now);
        Ok(())
    }

    /// The newest turns of a conversation that fit the resume bounds, and
    /// how many there are.
    fn conversation_history_excerpt(
        &mut self,
        id: &ConversationId,
    ) -> Result<(String, usize), String> {
        let total = self
            .conversation(id)
            .ok_or("the conversation does not exist")?
            .turns;
        let take = crate::ai_session::agent_runs::RESUME_HISTORY_TURNS as u32;
        let page = self.conversation_turns(id, total.saturating_sub(take), take as usize)?;
        let mut text = String::new();
        for turn in &page.turns {
            let who = match turn.kind {
                TurnKind::Prompt => "Person",
                TurnKind::Answer | TurnKind::Plan => "Assistant",
                TurnKind::RunSummary | TurnKind::Note => "Sorite",
            };
            text.push_str(&format!("{who}: {}\n", turn.text.trim()));
        }
        Ok((text, page.turns.len()))
    }
}
