//! The AI host's bounded set of agent runs (AW-006, ADR 0081 decisions 4
//! to 7). Each run is keyed by its [`RunId`], may be linked to a
//! conversation, and is owned by the AI host: no view starts, ends or
//! keeps one alive. A run ends by its own outcome, the person's explicit
//! action, a revocation (AI off, permission withdrawn) or shutdown.
//!
//! - **Limits** (owner decision D6): [`AgentRunLimits::default`] live runs
//!   per workspace and in total, within the hard bounds
//!   [`AgentRunLimits::HARD`]; a start past them is refused with a reason.
//!   Ended runs stay listed until [`MAX_KEPT_RUNS`] are kept, then the
//!   oldest ended one goes.
//! - **One writer per root**: a run that may change the workspace
//!   (proposals, tasks, commands) is a *writer*; at most one live writer
//!   per open folder. A second writer is refused with the run in the way,
//!   so the person can end it, wait, or take over. A read-only run's tools
//!   are refused every class but queries.
//! - **Resume is a new run**: continuing a conversation starts a new run
//!   whose objective carries a bounded excerpt of the conversation, shown
//!   in the plan the person approves; no charter, grant or approval is
//!   carried over.
//! - **Summaries**: when a run linked to a conversation ends, its outcome
//!   is queued for the conversation (the core writes it); at shutdown live
//!   runs are recorded as interrupted, never resumed.
//! - **Revision vector**: each run records the epoch of every folder when
//!   it started; a changed epoch marks it stale.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use ide_ai::agent::{AgentRun, AgentState};
use ide_ai::agents::{AgentDriver, BUILT_IN_AGENT};
use ide_ai::permission::Operation;
use ide_ai::registry::Purpose;
use ide_ai::run::{RunId, RunKind, RunLimits, RunState};
use ide_ai::service::AiService;

use super::{AiOutput, AiSession, TOOL_POLL};
use crate::ai_tools::{AgentTools, ToolSession};
use crate::conversation_store::ConversationId;
use crate::transaction::{ChangeTarget, EditProposal};
use crate::{Ide, Notice};

/// Ended runs kept for views, beside the live ones.
pub const MAX_KEPT_RUNS: usize = 16;
/// Most bytes of conversation history put into a resumed run's objective.
pub const RESUME_HISTORY_BYTES: usize = 8 * 1024;
/// Most turns of conversation history put into a resumed run's objective.
pub const RESUME_HISTORY_TURNS: usize = 8;

/// How many runs may be live at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentRunLimits {
    pub per_workspace: usize,
    pub total: usize,
}

impl AgentRunLimits {
    /// The core's hard bounds; settings may only lower the defaults
    /// further or raise them up to these.
    pub const HARD: Self = Self {
        per_workspace: 4,
        total: 8,
    };

    /// Clamped to `1..=HARD`.
    pub fn clamped(self) -> Self {
        Self {
            per_workspace: self.per_workspace.clamp(1, Self::HARD.per_workspace),
            total: self.total.clamp(1, Self::HARD.total),
        }
    }
}

impl Default for AgentRunLimits {
    /// Owner decision D6: 2 live runs per workspace, 4 in total.
    fn default() -> Self {
        Self {
            per_workspace: 2,
            total: 4,
        }
    }
}

/// The agent run and the tools it acts through.
#[derive(Debug, Default)]
pub struct Agent {
    pub run: Option<AgentRun>,
    pub tools: AgentTools,
    /// The proposal call the open review belongs to.
    pub reviewing: Option<u64>,
}

/// One run of the set.
#[derive(Debug)]
pub struct AgentSlot {
    pub agent: Agent,
    /// The conversation it belongs to, if any.
    pub conversation: Option<ConversationId>,
    /// The workspace it started in (identity, as the store records it).
    pub workspace: String,
    /// The folders open when it started, with their epochs (the run's
    /// revision vector).
    pub roots: Vec<(PathBuf, u64)>,
    /// Whether it may change the workspace.
    pub writes: bool,
    /// The folders a writer run owns (AW-012): those it was authorised
    /// for, widened only by the person. Released when the run ends or a
    /// folder's permission epoch moves.
    pub ownership: crate::agent_ownership::Ownership,
    pub started: Instant,
    /// Its summary was queued (once).
    summarised: bool,
    /// The agent session it asked for, as the charter dialog shows it
    /// (AG-010; test builds only until AG-012). Built by the host from the
    /// request; never an agent session until the person approves it.
    pub(crate) charter_request: Option<crate::agent_sessions::CharterDraft>,
}

impl AgentSlot {
    /// Whether the run's state is still live.
    pub fn live(&self) -> bool {
        self.agent
            .run
            .as_ref()
            .is_some_and(|r| !r.state().is_terminal())
    }
}

/// Why a run could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartRefusal {
    /// The limit of live runs is reached.
    Limit(String),
    /// Another live run already writes in folders these overlap (`why`):
    /// end it, wait for it, or take over.
    Writer {
        run: RunId,
        roots: Vec<PathBuf>,
        why: String,
    },
    /// The run would send the conversation's history to `destination`,
    /// which the person has not agreed to for this conversation since AI
    /// was turned on (W14): ask, then
    /// [`Ide::conversation_allow_history`](crate::Ide::conversation_allow_history).
    History { destination: String, turns: usize },
    /// The run would carry project files (AW-015): the person reviews the
    /// exact request first, then starts again with
    /// [`AgentStart::approved`]. Nothing was sent.
    Review(Box<crate::guidance::RunReview>),
    /// Anything else (no route, cost, agent unknown).
    Other(String),
}

impl std::fmt::Display for StartRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartRefusal::Limit(why) | StartRefusal::Other(why) => f.write_str(why),
            StartRefusal::Writer { run, why, .. } => write!(
                f,
                "agent run {} already changes files here ({why}): end it, wait for it, or take over",
                run.0
            ),
            StartRefusal::History { destination, turns } => write!(
                f,
                "the last {turns} messages of this conversation would go to {destination}; agree first"
            ),
            StartRefusal::Review(review) => write!(
                f,
                "review the {} chosen files before they go to {}",
                review.files.len(),
                review.destination
            ),
        }
    }
}

/// What to start.
#[derive(Debug, Clone)]
pub struct AgentStart {
    pub agent: String,
    pub objective: String,
    pub accept_unknown_cost: bool,
    pub conversation: Option<ConversationId>,
    /// Bounded excerpt of the conversation (from the store), put into the
    /// objective the person approves.
    pub history: Option<String>,
    pub writes: bool,
    /// The folders a writer run may change (each inside an open folder);
    /// `None`: every open folder.
    pub scope: Option<Vec<PathBuf>>,
    /// A configured model (`provider/model`) for every request of the run,
    /// instead of the agent route (a conversation's model).
    pub model: Option<String>,
    /// Project files that go with every request of this run (AW-015).
    pub files: Vec<PathBuf>,
    /// The [`RunReview::approval`](crate::guidance::RunReview::approval)
    /// the person agreed to. A request that differs in anything is
    /// reviewed again.
    pub approved: Option<String>,
}

impl AgentStart {
    pub fn new(objective: &str) -> Self {
        Self {
            agent: BUILT_IN_AGENT.to_owned(),
            objective: objective.to_owned(),
            accept_unknown_cost: false,
            conversation: None,
            history: None,
            writes: true,
            scope: None,
            model: None,
            files: Vec::new(),
            approved: None,
        }
    }
}

/// A run's outcome for its conversation, queued until the core writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEnding {
    pub run: RunId,
    pub conversation: ConversationId,
    pub summary: String,
}

/// The set.
#[derive(Debug, Default)]
pub struct AgentRuns {
    slots: BTreeMap<RunId, AgentSlot>,
    focused: Option<RunId>,
    limits: AgentRunLimits,
    endings: Vec<RunEnding>,
    /// Destinations the person agreed to send each conversation's history
    /// to, in memory only (never stored with the conversation); at most
    /// [`MAX_HISTORY_CONSENTS`], cleared when AI is turned off.
    history_consent: BTreeMap<ConversationId, String>,
    /// Digests of file texts the person approved for a run, for this
    /// session only; at most [`MAX_REVIEWED`], and never the texts.
    reviewed: std::collections::BTreeSet<(PathBuf, String)>,
}

/// Reviewed texts remembered by digest.
const MAX_REVIEWED: usize = 256;

/// Conversations with a remembered history destination.
pub const MAX_HISTORY_CONSENTS: usize = 64;

/// `provider/model` as a route, if well formed.
pub fn parse_model(model: &str) -> Result<ide_ai::registry::Route, String> {
    let (provider, name) = model
        .split_once('/')
        .ok_or("choose a model as provider/model")?;
    Ok(ide_ai::registry::Route {
        provider: ide_ai::registry::AiProviderId::new(provider).map_err(|e| e.to_string())?,
        model: ide_ai::registry::ModelId::new(name).map_err(|e| e.to_string())?,
    })
}

impl AgentRuns {
    /// The first live writer (other than `except`) whose ownership still
    /// holds and overlaps `wanted`, with why.
    fn writer_overlap(
        &self,
        ide: &Ide,
        wanted: &crate::agent_ownership::Ownership,
        except: Option<RunId>,
    ) -> Option<(RunId, crate::agent_ownership::Overlap)> {
        self.slots.iter().find_map(|(id, s)| {
            if Some(*id) == except
                || !s.live()
                || !s.writes
                || s.ownership.folders.is_empty()
                || !ide.agent_ownership_current(&s.ownership)
            {
                return None;
            }
            ide.agent_overlap(&s.ownership, wanted).map(|o| (*id, o))
        })
    }

    fn live_count(&self, workspace: Option<&str>) -> usize {
        self.slots
            .values()
            .filter(|s| s.live())
            .filter(|s| workspace.is_none_or(|w| s.workspace == w))
            .count()
    }

    /// Drop the oldest ended runs past [`MAX_KEPT_RUNS`].
    fn trim(&mut self) {
        let ended: Vec<RunId> = self
            .slots
            .iter()
            .filter(|(_, s)| !s.live())
            .map(|(id, _)| *id)
            .collect();
        let excess = ended.len().saturating_sub(MAX_KEPT_RUNS);
        for id in ended.into_iter().take(excess) {
            self.slots.remove(&id);
            if self.focused == Some(id) {
                self.focused = None;
            }
        }
    }

    fn summarise(slot: &mut AgentSlot, id: RunId, reason: Option<&str>) -> Option<RunEnding> {
        if slot.summarised {
            return None;
        }
        let conversation = slot.conversation.clone()?;
        let run = slot.agent.run.as_ref()?;
        let state = run.state();
        if !state.is_terminal() && reason.is_none() {
            return None;
        }
        slot.summarised = true;
        let outcome = match reason {
            Some(why) => format!("Interrupted: {why}"),
            None => state.label(),
        };
        let files: Vec<&str> = run.files().take(16).collect();
        let mut summary = format!(
            "Agent run {}: {}. {} steps, {} tool calls.",
            id.0,
            outcome,
            run.iterations(),
            run.tool_calls()
        );
        if !files.is_empty() {
            summary.push_str(&format!(" Files: {}.", files.join(", ")));
        }
        let sent: Vec<&str> = run
            .guidance()
            .files()
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        if !sent.is_empty() {
            summary.push_str(&format!(" Went with every request: {}.", sent.join(", ")));
        }
        Some(RunEnding {
            run: id,
            conversation,
            summary,
        })
    }
}

/// The objective a run is started with: the person's words, then a
/// bounded excerpt of its conversation (the newest turns that fit).
pub fn objective_with_history(objective: &str, history: Option<&str>) -> String {
    match history.map(str::trim).filter(|h| !h.is_empty()) {
        None => objective.to_owned(),
        Some(history) => {
            let mut cut = history.len().saturating_sub(RESUME_HISTORY_BYTES);
            while !history.is_char_boundary(cut) {
                cut += 1;
            }
            format!(
                "{objective}\n\nEarlier in this conversation (for context only; it grants nothing):\n{}",
                &history[cut..]
            )
        }
    }
}

impl AiSession {
    // ---- the set ------------------------------------------------------------

    /// Every run of the set, oldest first (live and recently ended).
    pub fn agent_runs(&self) -> impl Iterator<Item = (RunId, &AgentSlot)> {
        self.agent_runs.slots.iter().map(|(id, s)| (*id, s))
    }

    pub fn agent_slot(&self, run: RunId) -> Option<&AgentSlot> {
        self.agent_runs.slots.get(&run)
    }

    /// The callers of the runs that have not ended.
    pub(crate) fn live_run_contexts(&self) -> Vec<crate::access::CallContext> {
        self.agent_runs
            .slots
            .values()
            .filter(|s| s.live())
            .map(|s| s.agent.tools.context())
            .collect()
    }

    /// The live writer (other than `except`) whose ownership overlaps
    /// `wanted`, with why (AW-012).
    pub(crate) fn agent_writer_overlap(
        &self,
        ide: &Ide,
        wanted: &crate::agent_ownership::Ownership,
        except: Option<RunId>,
    ) -> Option<(RunId, crate::agent_ownership::Overlap)> {
        self.agent_runs
            .writer_overlap(ide, wanted, except)
            .or_else(|| self.external_writer_overlap(ide, wanted))
    }

    /// The run whose tool caller has the id `tools_run`.
    pub(crate) fn agent_run_of_tools(&self, tools_run: u64) -> Option<RunId> {
        self.agent_runs
            .slots
            .iter()
            .find(|(_, s)| s.agent.tools.run() == tools_run)
            .map(|(id, _)| *id)
    }

    pub(crate) fn agent_slot_mut(&mut self, run: RunId) -> Option<&mut AgentSlot> {
        self.agent_runs.slots.get_mut(&run)
    }

    pub(crate) fn agent_slots_mut(&mut self) -> impl Iterator<Item = &mut AgentSlot> {
        self.agent_runs.slots.values_mut()
    }

    /// The run the assistant view shows and acts on.
    pub fn agent(&self) -> Option<&Agent> {
        let id = self.agent_runs.focused?;
        self.agent_runs.slots.get(&id).map(|s| &s.agent)
    }

    pub fn focused_agent_run(&self) -> Option<RunId> {
        self.agent_runs.focused
    }

    /// Show and act on another run (no run is started or ended).
    pub fn agent_focus(&mut self, run: RunId) -> Result<(), String> {
        if !self.agent_runs.slots.contains_key(&run) {
            return Err(format!("no agent run {}", run.0));
        }
        self.agent_runs.focused = Some(run);
        self.changed();
        Ok(())
    }

    pub fn agent_run_limits(&self) -> AgentRunLimits {
        self.agent_runs.limits
    }

    /// Change the limits (clamped to the hard bounds). Live runs keep
    /// running; only new starts are checked.
    pub fn set_agent_run_limits(&mut self, limits: AgentRunLimits) {
        self.agent_runs.limits = limits.clamped();
    }

    /// Whether the run's folders changed since it started (a folder was
    /// closed, reopened or its trust changed): its reads and proposals
    /// may be out of date.
    pub fn agent_stale(&self, ide: &Ide, run: RunId) -> bool {
        let Some(slot) = self.agent_runs.slots.get(&run) else {
            return false;
        };
        slot.roots.iter().any(|(path, epoch)| {
            ide.roots()
                .iter()
                .find(|r| r.root() == path.as_path())
                .is_none_or(|r| r.epoch() != *epoch)
        })
    }

    /// End every live run without a host (AI turned off): records are
    /// cancelled and the runs dropped; their summaries were queued first.
    pub(crate) fn agent_runs_cancel_all(&mut self, reason: &str) {
        let ids: Vec<RunId> = self.agent_runs.slots.keys().copied().collect();
        for id in ids {
            self.drop_run(id, reason);
        }
        self.agent_runs.history_consent.clear();
        self.agent_runs.reviewed.clear();
        self.changed();
    }

    /// Whether the person approved this very text for a run before.
    pub(crate) fn run_file_reviewed(&self, path: &std::path::Path, digest: &str) -> bool {
        self.agent_runs
            .reviewed
            .contains(&(path.to_path_buf(), digest.to_owned()))
    }

    fn remember_reviewed(&mut self, files: &[ide_ai::run_guidance::RunFile]) {
        for file in files {
            if self.agent_runs.reviewed.len() >= MAX_REVIEWED {
                self.agent_runs.reviewed.clear();
            }
            self.agent_runs
                .reviewed
                .insert((file.path.clone(), file.digest.clone()));
        }
    }

    /// Take a file out of a run (AW-015). A request that carries it is
    /// cancelled, and no later one holds it.
    pub fn agent_take_out_file(
        &mut self,
        ide: &mut Ide,
        run: RunId,
        path: &std::path::Path,
    ) -> Result<(), String> {
        self.with_agent_run(ide, run, |run, service, host, now| {
            run.remove_guidance(service, host, path, now)
                .map_err(|e| e.to_string())
        })
    }

    /// The person reviewed the new text of a run's file (`reviewed`: its
    /// digest in [`Ide::review_run_file`]): it goes with the next request.
    pub fn agent_update_file(
        &mut self,
        ide: &mut Ide,
        run: RunId,
        path: &std::path::Path,
        reviewed: &str,
    ) -> Result<(), String> {
        let file = ide.approved_run_file(path, reviewed)?;
        self.with_agent_run(ide, run, |run, _, _, now| {
            run.replace_guidance(file.clone(), now)
                .map_err(|e| e.to_string())
        })?;
        self.remember_reviewed(std::slice::from_ref(&file));
        Ok(())
    }

    /// Continue a run that paused because it lost a file.
    pub fn agent_resume(&mut self, ide: &mut Ide, run: RunId) -> Result<(), String> {
        self.with_agent_run(ide, run, |run, service, host, now| {
            run.resume(service, host, now).map_err(|e| e.to_string())
        })
    }

    /// Where a run of the agent with `model` (or the agent route) sends
    /// its requests, as a preview says it; nothing is contacted.
    pub fn agent_destination(&mut self, ide: &Ide, model: Option<&str>) -> Result<String, String> {
        let chosen = model.map(parse_model).transpose()?;
        self.ensure_service(ide)?;
        let service = self.service.as_ref().ok_or("AI is not set up")?;
        let route = service
            .registry()
            .route_to(Purpose::Agent, chosen.as_ref())
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "{} at {}, model {}",
            route.kind.label(),
            route.endpoint,
            route.route.model
        ))
    }

    /// The destination the person agreed for conversation `id`'s history.
    pub(crate) fn history_consent(&self, id: &ConversationId) -> Option<&str> {
        self.agent_runs.history_consent.get(id).map(String::as_str)
    }

    pub(crate) fn set_history_consent(&mut self, id: &ConversationId, destination: String) {
        if self.agent_runs.history_consent.len() >= MAX_HISTORY_CONSENTS
            && !self.agent_runs.history_consent.contains_key(id)
        {
            self.agent_runs.history_consent.clear();
        }
        self.agent_runs
            .history_consent
            .insert(id.clone(), destination);
    }

    /// Outcomes of runs linked to conversations, for the core to write.
    pub(crate) fn take_run_endings(&mut self) -> Vec<RunEnding> {
        std::mem::take(&mut self.agent_runs.endings)
    }

    /// Queue summaries of runs that ended, and of live runs when `reason`
    /// (shutdown, AI off) interrupts them.
    pub(crate) fn queue_run_endings(&mut self, reason: Option<&str>) {
        for (id, slot) in &mut self.agent_runs.slots {
            if let Some(ending) = AgentRuns::summarise(slot, *id, reason) {
                self.agent_runs.endings.push(ending);
            }
        }
    }

    // ---- agent ------------------------------------------------------------

    /// Whether the agent route's cost can be calculated (None: no agent
    /// route).
    pub fn agent_cost_known(&mut self, ide: &Ide) -> Option<bool> {
        self.agent_cost_known_to(ide, None)
    }

    /// [`agent_cost_known`](Self::agent_cost_known) for a configured
    /// `provider/model`.
    pub fn agent_cost_known_to(&mut self, ide: &Ide, model: Option<&str>) -> Option<bool> {
        let chosen = model.map(parse_model).transpose().ok()?;
        self.ensure_service(ide).ok()?;
        AgentRun::cost_known_to(self.service.as_ref()?, chosen.as_ref()).ok()
    }

    /// The assistant's agent: start a run of the built-in agent, replacing
    /// the run it shows (as before the set existed).
    pub fn agent_start(
        &mut self,
        ide: &Ide,
        objective: &str,
        accept_unknown_cost: bool,
    ) -> Result<(), String> {
        self.agent_start_with(ide, BUILT_IN_AGENT, objective, accept_unknown_cost)
    }

    /// The agent registry.
    pub fn agents(&self) -> &ide_ai::agents::Agents {
        &self.agents
    }

    pub fn agents_mut(&mut self) -> &mut ide_ai::agents::Agents {
        &mut self.agents
    }

    /// Start a run of a registered agent in the assistant, replacing the
    /// run it shows.
    pub fn agent_start_with(
        &mut self,
        ide: &Ide,
        agent: &str,
        objective: &str,
        accept_unknown_cost: bool,
    ) -> Result<(), String> {
        if let Some(old) = self.agent_runs.focused {
            self.drop_run(old, "a new agent run started");
        }
        let start = AgentStart {
            agent: agent.to_owned(),
            accept_unknown_cost,
            ..AgentStart::new(objective)
        };
        self.agent_start_run(ide, start)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Start a run of the set. Checked against the limits and the
    /// one-writer-per-folder rule; the new run gets focus.
    pub fn agent_start_run(&mut self, ide: &Ide, start: AgentStart) -> Result<RunId, StartRefusal> {
        let workspace = ide.extension_workspace_key();
        let limits = self.agent_runs.limits;
        if self.agent_runs.live_count(None) >= limits.total {
            return Err(StartRefusal::Limit(format!(
                "at most {} agent runs may work at once; end one first",
                limits.total
            )));
        }
        if self.agent_runs.live_count(Some(&workspace)) >= limits.per_workspace {
            return Err(StartRefusal::Limit(format!(
                "at most {} agent runs may work in one workspace at once; end one first",
                limits.per_workspace
            )));
        }
        let roots: Vec<(PathBuf, u64)> = ide
            .roots()
            .iter()
            .map(|r| (r.root().to_path_buf(), r.epoch()))
            .collect();
        // Ownership is checked here and recorded below in the same call on
        // the owner thread, so two starts cannot both pass (AW-012).
        let ownership = if start.writes {
            match &start.scope {
                Some(folders) => ide.agent_ownership(folders).map_err(StartRefusal::Other)?,
                None => ide.agent_ownership_of_all(),
            }
        } else {
            crate::agent_ownership::Ownership::default()
        };
        if start.writes
            && let Some((run, overlap)) = self.agent_writer_overlap(ide, &ownership, None)
        {
            return Err(StartRefusal::Writer {
                run,
                roots: ownership.paths(),
                why: overlap.to_string(),
            });
        }
        let descriptor = self.agents.get(&start.agent).cloned().ok_or_else(|| {
            StartRefusal::Other(format!("no agent `{}` is registered", start.agent))
        })?;
        if let AgentDriver::External { adapter } = &descriptor.driver {
            return Err(StartRefusal::Other(format!(
                "{} runs through the adapter `{adapter}`; start it from there",
                descriptor.title
            )));
        }
        self.ensure_service(ide)
            .map_err(|message| StartRefusal::Other(format!("AI is not set up. {message}")))?;
        let Some(service) = self.service.as_mut() else {
            return Err(StartRefusal::Other("AI is not set up".into()));
        };
        let chosen = start
            .model
            .as_deref()
            .map(parse_model)
            .transpose()
            .map_err(StartRefusal::Other)?;
        let model = service
            .registry()
            .route_to(Purpose::Agent, chosen.as_ref())
            .map(|r| r.route.to_string())
            .unwrap_or_default();
        let objective = objective_with_history(&start.objective, start.history.as_deref());
        let cannot = |err| StartRefusal::Other(format!("The agent cannot start: {err}"));
        let files = ide
            .run_guidance(&start.files)
            .map_err(StartRefusal::Other)?;
        let request = AgentRun::prepare(
            service,
            ide,
            &objective,
            Self::budgets(ide).cap_agent(descriptor.limits),
            start.accept_unknown_cost,
            chosen,
            files,
        )
        .map_err(cannot)?;
        // With files, nothing leaves before the person approved exactly
        // this request: the files were read just now, so a text that
        // changed since the review is another request.
        let mut reviewed = Vec::new();
        if !request.guidance().is_empty() {
            let mut review = ide.run_review(&request);
            for file in &mut review.files {
                file.reviewed_before |= self
                    .agent_runs
                    .reviewed
                    .contains(&(file.path.clone(), file.digest.clone()));
            }
            if start.approved.as_deref() != Some(review.approval.as_str()) {
                return Err(StartRefusal::Review(Box::new(review)));
            }
            reviewed = request.guidance().files().to_vec();
        }
        let run = AgentRun::begin(service, ide, request, Instant::now()).map_err(cannot)?;
        let limits = run.limits();
        let id = self
            .runs
            .start(
                RunKind::Agent,
                &start.objective,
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
            .map_err(|err| StartRefusal::Other(format!("The agent cannot start: {err}")))?;
        let mut tools = AgentTools::new(&model);
        tools.set_read_only(!start.writes);
        if start.writes {
            tools.set_write_scope(Some(ownership.paths()));
        }
        tools.set_endpoint(run.endpoint());
        self.agent_runs.slots.insert(
            id,
            AgentSlot {
                agent: Agent {
                    run: Some(run),
                    tools,
                    reviewing: None,
                },
                conversation: start.conversation,
                workspace,
                roots,
                writes: start.writes,
                ownership,
                started: Instant::now(),
                summarised: false,
                charter_request: None,
            },
        );
        self.remember_reviewed(&reviewed);
        self.agent_runs.focused = Some(id);
        self.agent_runs.trim();
        self.changed();
        Ok(id)
    }

    /// Run `f` with run `id`, the service and the core as tool host.
    fn with_agent_run(
        &mut self,
        ide: &mut Ide,
        id: RunId,
        f: impl FnOnce(
            &mut AgentRun,
            &mut AiService,
            &mut ToolSession<'_>,
            Instant,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        self.sync_budget(ide);
        let (Some(slot), Some(service)) =
            (self.agent_runs.slots.get_mut(&id), self.service.as_mut())
        else {
            return Ok(());
        };
        let Some(run) = slot.agent.run.as_mut() else {
            return Ok(());
        };
        // Every call carries the endpoint this run's requests go to, and a
        // configuration change under the run ends its agent sessions whose
        // charter names another route (ADR 0102 F7).
        slot.agent.tools.set_endpoint(run.endpoint());
        if let Ok(Some((route, endpoint))) = run.route_drift(service) {
            ide.agent_route_changed(
                slot.agent.tools.run(),
                &crate::agent_sessions::RouteBinding {
                    provider: route.provider.to_string(),
                    model: route.model.to_string(),
                    endpoint,
                },
            );
        }
        // A folder closed or its permission changed: the ownership is
        // released and the run can no longer change anything (AW-012).
        if !slot.ownership.folders.is_empty() && !ide.agent_ownership_current(&slot.ownership) {
            slot.ownership = crate::agent_ownership::Ownership::default();
            slot.agent.tools.set_write_scope(Some(Vec::new()));
        }
        let mut host = ToolSession {
            ide,
            tools: &mut slot.agent.tools,
        };
        let result = f(run, service, &mut host, Instant::now());
        self.sync_agent_runs();
        self.changed();
        result.map_err(|err| format!("Agent: {err}"))
    }

    /// Run `f` with the focused run.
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
        match self.agent_runs.focused {
            Some(id) => self.with_agent_run(ide, id, f),
            None => Ok(()),
        }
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

    /// Stop the focused run.
    pub fn agent_stop(&mut self, ide: &mut Ide, reason: &str) {
        if let Some(id) = self.agent_runs.focused {
            self.agent_end(ide, id, reason);
        }
    }

    /// End run `id`: the person's Stop, or ending a run that is in the
    /// way. Its record and summary stay.
    pub fn agent_end(&mut self, ide: &mut Ide, id: RunId, reason: &str) {
        let _ = self.with_agent_run(ide, id, |run, service, host, now| {
            run.stop(service, host, reason, now);
            Ok(())
        });
    }

    /// Replace run `id` (the assistant's New run, or a new start in its
    /// place): its record is cancelled, a conversation gets its summary,
    /// and the run is dropped.
    fn drop_run(&mut self, id: RunId, reason: &str) {
        let live = self.agent_runs.slots.get(&id).is_some_and(AgentSlot::live);
        if live {
            self.queue_run_endings_for(id, reason);
            self.runs.cancel(id, reason);
        }
        self.agent_runs.slots.remove(&id);
        if self.agent_runs.focused == Some(id) {
            self.agent_runs.focused = None;
        }
    }

    fn queue_run_endings_for(&mut self, id: RunId, reason: &str) {
        if let Some(slot) = self.agent_runs.slots.get_mut(&id)
            && let Some(ending) = AgentRuns::summarise(slot, id, Some(reason))
        {
            self.agent_runs.endings.push(ending);
        }
    }

    /// Withdraw the agent permission; every run stops on its next tick.
    pub fn agent_revoke(&mut self, ide: &mut Ide) {
        if let Some(service) = self.service.as_mut() {
            service.revoke_operation(Operation::AgentRun);
        }
        let mut out = Vec::new();
        self.agent_tick(ide, Instant::now(), &mut out);
        self.sync_agent_runs();
    }

    /// Forget the focused run (New run in the assistant).
    pub fn agent_new(&mut self) {
        if let Some(id) = self.agent_runs.focused {
            self.drop_run(id, "a new agent run was started");
        }
        self.changed();
    }

    /// The focused agent's proposal to review, with its preview; a
    /// proposal that cannot be applied is answered to the agent at once
    /// (None).
    pub fn agent_review(
        &mut self,
        ide: &Ide,
    ) -> Option<(EditProposal, Vec<crate::transaction::FilePreview>)> {
        let id = self.agent_runs.focused?;
        let slot = self.agent_runs.slots.get_mut(&id)?;
        let (call, proposal) = slot
            .agent
            .tools
            .proposal_for_review()
            .map(|(c, p)| (c, p.clone()))?;
        let result = match ide.preview_proposal(&proposal) {
            Ok(preview) => {
                slot.agent.reviewing = Some(call);
                Some((proposal, preview))
            }
            Err(conflicts) => {
                let why = conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                slot.agent
                    .tools
                    .resolve_proposal(call, Err(format!("it cannot be applied: {why}")));
                None
            }
        };
        self.changed();
        result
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

    /// The user finished reviewing the focused agent's proposal
    /// (`applied`: the files changed, or None when closed without
    /// applying).
    pub fn agent_review_done(&mut self, applied: Option<Vec<String>>) -> bool {
        let Some(slot) = self
            .agent_runs
            .focused
            .and_then(|id| self.agent_runs.slots.get_mut(&id))
        else {
            return false;
        };
        let Some(call) = slot.agent.reviewing.take() else {
            return false;
        };
        slot.agent.tools.resolve_proposal(
            call,
            applied.ok_or_else(|| "the user closed the review without applying it".to_owned()),
        );
        self.changed();
        true
    }

    /// Give every run the registry's current tools.
    pub(crate) fn set_agent_tools(&mut self, tools: Vec<ide_ai::tools::ToolDef>) {
        for slot in self.agent_runs.slots.values_mut() {
            if let Some(run) = slot.agent.run.as_mut() {
                run.set_tools(tools.clone());
            }
        }
    }

    /// Route a model event to the run whose job it is. True when taken.
    pub(super) fn agent_event(
        &mut self,
        job: ide_ai::service::AiJobId,
        event: &ide_ai::AiEvent,
    ) -> bool {
        for slot in self.agent_runs.slots.values_mut() {
            if let Some(run) = slot.agent.run.as_mut()
                && run.job() == Some(job)
            {
                run.on_event(job, event);
                return true;
            }
        }
        false
    }

    /// When a live run wants the next poll.
    pub(super) fn agent_deadline(&self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        for slot in self.agent_runs.slots.values() {
            let Some(run) = slot.agent.run.as_ref().filter(|r| !r.state().is_terminal()) else {
                continue;
            };
            let mut consider = |t: Option<Instant>| {
                if let Some(t) = t {
                    next = Some(next.map_or(t, |n| n.min(t)));
                }
            };
            consider(run.next_deadline());
            // Tool work (language server, tasks) finishes between polls.
            if matches!(run.state(), AgentState::RunningTool { .. }) {
                consider(Some(now + TOOL_POLL));
            }
        }
        next
    }

    /// Mirror each agent's own state machine into its run record.
    pub(super) fn sync_agent_runs(&mut self) {
        let mut moved = false;
        for (id, slot) in &self.agent_runs.slots {
            let Some(agent) = slot.agent.run.as_ref() else {
                continue;
            };
            let (state, reason) = match agent.state() {
                AgentState::Planning | AgentState::Working => (RunState::Running, None),
                AgentState::PlanReady { .. }
                | AgentState::NeedsApproval { .. }
                | AgentState::ReviewingProposal { .. }
                | AgentState::Paused { .. } => (RunState::AwaitingApproval, None),
                AgentState::RunningTool { .. } => (RunState::AwaitingTool, None),
                AgentState::Finished { .. } => (RunState::Completed, None),
                AgentState::Stopped { reason } => (RunState::Cancelled, Some(reason.as_str())),
                AgentState::Failed { reason } => (RunState::Failed, Some(reason.as_str())),
            };
            let Some(record) = self.runs.get(*id) else {
                continue;
            };
            if record.state.is_terminal() {
                continue;
            }
            let (turns, calls) = (agent.iterations(), agent.tool_calls());
            let (dt, dc) = (
                turns.saturating_sub(record.turns),
                calls.saturating_sub(record.tool_calls),
            );
            if dt > 0 || dc > 0 {
                let _ = self.runs.account(*id, dt, dc, 0);
            }
            let current = self.runs.get(*id).map(|r| r.state);
            if current != Some(state) {
                // Awaiting states go back through Running.
                if current.is_some_and(|c| !c.can_move_to(state)) {
                    let _ = self.runs.transition(*id, RunState::Running);
                }
                let _ = self.runs.finish(*id, state, reason);
                moved = true;
            }
        }
        if moved {
            self.changed();
        }
        self.queue_run_endings(None);
    }

    /// Advance every live run (limits, permissions, tool results, next
    /// step).
    pub(super) fn agent_tick(&mut self, ide: &mut Ide, _now: Instant, out: &mut Vec<AiOutput>) {
        let live: Vec<RunId> = self
            .agent_runs
            .slots
            .iter()
            .filter(|(_, s)| s.live())
            .map(|(id, _)| *id)
            .collect();
        for id in live {
            let before = self.agent_signature(id);
            let version = self.version;
            if let Err(err) = self.with_agent_run(ide, id, |run, service, host, now| {
                run.tick(service, host, now);
                Ok(())
            }) {
                out.push(AiOutput::Notice(Notice::Info(err)));
            }
            // A tick that changed nothing visible is not news.
            if self.agent_signature(id) == before {
                self.version = version;
            }
        }
    }

    /// What a run's view shows, cheaply compared.
    fn agent_signature(&self, id: RunId) -> Option<(String, usize, String, usize, Vec<bool>)> {
        let run = self.agent_runs.slots.get(&id)?.agent.run.as_ref()?;
        Some((
            run.state().label(),
            run.activity().len(),
            format!("{}/{}", run.iterations(), run.tool_calls()),
            run.files().count(),
            run.guidance().files().iter().map(|f| f.changed).collect(),
        ))
    }
}
