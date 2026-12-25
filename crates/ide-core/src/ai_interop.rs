//! Interoperability adapters inside the AI session (PF-015, ADR 0056).
//!
//! The session holds the registered adapters of the three roles and
//! drives external agent runs. Identity is the host's: an external agent
//! run gets a [`Caller::Agent`] built here, and every request it makes is
//! a capability call or a proposal submitted with that context, so the
//! access check, the per-caller limits and the person's review apply
//! exactly as for Sorite's own agent. An adapter is never handed the core,
//! a grant or a way to approve anything.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ide_ai::agents::{AgentDescriptor, AgentDriver};
use ide_ai::interop::{
    AdapterInfo, AgentReply, AgentRequest, ExternalAgent, ExternalTool, ExternalToolSource,
    MAX_ADAPTERS, MAX_ARGS_BYTES, MAX_DESCRIPTION_CHARS, MAX_REQUESTS_PER_TURN, MAX_RESULT_BYTES,
    MAX_TOOLS_PER_SOURCE, bound_text, frame_external, valid_adapter_id,
};
use ide_ai::providers::{ModelProviderEntry, ModelProviders};
use ide_ai::run::{RunId, RunKind, RunLimits, RunState};
use ide_ai::tools::{ToolError, ToolErrorKind};
use ide_contracts::wire::{AccessClass, Origin, QualifiedId, Sensitivity};
use ide_contracts::{CallContext, Caller, CancelToken, Deadline};

use super::AiSession;
use crate::Ide;
use crate::access::Request;
use crate::capabilities::CallTicket;

/// Most lines of progress text kept per external run.
pub const MAX_ACTIVITY: usize = 64;

/// Registered adapters and the external runs in flight.
#[derive(Default)]
pub struct Interop {
    pub(super) model_providers: ModelProviders,
    sources: Vec<Source>,
    agents: Vec<(String, Box<dyn ExternalAgent>)>,
    runs: HashMap<RunId, ExternalRun>,
    /// Progress of ended runs, newest last (bounded).
    ended: std::collections::VecDeque<(RunId, Vec<String>)>,
    next_call: u64,
    /// A turn stopped at its request limit with more waiting: the next
    /// turn is due at once. Otherwise adapters wake the owner when they
    /// have something (nothing polls while a run waits).
    again: bool,
}

/// Ended external runs whose progress is kept.
const MAX_ENDED: usize = 8;

impl std::fmt::Debug for Interop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Interop")
            .field("model_providers", &self.model_providers)
            .field("sources", &self.sources.len())
            .field("agents", &self.agents.len())
            .field("runs", &self.runs.len())
            .finish()
    }
}

struct Source {
    id: String,
    adapter: Box<dyn ExternalToolSource>,
    tools: Vec<ExternalTool>,
    /// Until when the host waits for the source's tool list (`None` once
    /// it arrived or the wait ended).
    listing: Option<Instant>,
    calls: HashMap<u64, PendingCall>,
    done: HashMap<u64, Result<String, ToolError>>,
}

/// How long a newly registered source has to list its tools. A source
/// that misses it offers none.
pub const LIST_DEADLINE: Duration = Duration::from_secs(10);

impl Source {
    /// Take the adapter's tool list once it has one: names checked,
    /// descriptions cut, schemas bounded. `true` when the list changed.
    fn take_tools(&mut self, now: Instant) -> bool {
        let Some(deadline) = self.listing else {
            return false;
        };
        let listed = self.adapter.tools();
        if listed.is_empty() {
            if now >= deadline {
                self.listing = None;
                log::warn!("`{}` did not list its tools in time", self.id);
            }
            return false;
        }
        self.listing = None;
        let mut tools: Vec<ExternalTool> = Vec::new();
        for mut tool in listed.into_iter().take(MAX_TOOLS_PER_SOURCE) {
            let name_ok = !tool.name.is_empty()
                && tool.name.len() <= 64
                && tool
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
            let schema_ok = ide_ai::interop::check_schema(&tool.input_schema).is_ok();
            if !name_ok || !schema_ok || tools.iter().any(|t| t.name == tool.name) {
                continue;
            }
            tool.description = tool
                .description
                .chars()
                .take(MAX_DESCRIPTION_CHARS)
                .collect();
            tools.push(tool);
        }
        self.tools = tools;
        !self.tools.is_empty()
    }
}

struct PendingCall {
    tool: String,
    cx: CallContext,
}

/// One external agent run.
struct ExternalRun {
    adapter: String,
    cx: CallContext,
    /// Capability calls in flight: ticket -> the agent's request id.
    tickets: HashMap<u64, u64>,
    activity: Vec<String>,
    /// The folders it may propose changes in (AW-012): every open folder,
    /// so it conflicts with any other writer.
    ownership: crate::agent_ownership::Ownership,
    /// The tool list last offered to it.
    offered: Vec<ExternalTool>,
}

/// A live or ended external run, for the Agents window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRunInfo {
    pub run: RunId,
    pub adapter: String,
    /// The folders it may propose changes in (empty once released).
    pub owns: Vec<std::path::PathBuf>,
    /// What changed since it read it, for people (AW-012).
    pub stale: Option<String>,
}

impl Ide {
    /// The tools an external agent may call now: the registry's query
    /// tools, with the wire names, descriptions and schemas Sorite's own
    /// agent sees. A protocol adapter lists exactly these; listing grants
    /// nothing, and every call is checked again as the run's caller.
    pub fn external_tool_catalogue(&self) -> Vec<ExternalTool> {
        let mut tools: Vec<ExternalTool> = self
            .capabilities
            .registry
            .tools()
            .into_iter()
            .filter(|def| {
                self.capabilities
                    .registry
                    .get(&def.id)
                    .is_some_and(|c| matches!(c.descriptor.class, AccessClass::Query(_)))
            })
            .map(|def| ExternalTool {
                name: def.wire_name(),
                description: def
                    .description
                    .chars()
                    .take(MAX_DESCRIPTION_CHARS)
                    .collect(),
                input_schema: def.input_schema,
            })
            .collect();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools.truncate(MAX_TOOLS_PER_SOURCE * 2);
        tools
    }

    /// The capability id behind a catalogue name (a wire name such as
    /// `sorite__read_range__v1`, or the id itself).
    pub fn external_tool_id(&self, name: &str) -> Option<String> {
        if self.capabilities.registry.get(name).is_some() {
            return Some(name.to_owned());
        }
        self.tool_registry()
            .by_wire_name(name)
            .map(|d| d.id.clone())
    }
}

/// A tool an external source offers, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalToolInfo {
    pub origin: Origin,
    pub tool: String,
    /// Untrusted, bounded.
    pub description: String,
}

fn adapter_origin(adapter: &str, name: &str) -> Origin {
    Origin::External {
        adapter: QualifiedId::parse(adapter).expect("checked adapter id"),
        name: name.to_owned(),
    }
}

fn checked_info(info: &AdapterInfo) -> Result<(), String> {
    if valid_adapter_id(&info.id) {
        Ok(())
    } else {
        Err(format!("`{}` is not a valid adapter id", info.id))
    }
}

impl AiSession {
    // ---- model providers ------------------------------------------------------

    /// Register a model-provider kind from an adapter. The configuration
    /// still comes only from global settings, and running requests
    /// are not disturbed.
    pub fn register_model_provider(
        &mut self,
        entry: std::sync::Arc<dyn ModelProviderEntry>,
    ) -> Result<(), String> {
        if !matches!(entry.origin(), Origin::External { .. }) {
            return Err("an adapter's provider kind must have an external origin".into());
        }
        self.interop
            .model_providers
            .register(entry)
            .map_err(|e| e.to_string())?;
        self.follow_providers();
        Ok(())
    }

    // ---- external tool sources ---------------------------------------------

    /// Register a tool source. Its tools are kept as untrusted data:
    /// names checked, descriptions cut, schemas bounded.
    pub fn register_tool_source(
        &mut self,
        adapter: Box<dyn ExternalToolSource>,
    ) -> Result<(), String> {
        let info = adapter.info();
        checked_info(&info)?;
        if self.interop.sources.len() >= MAX_ADAPTERS {
            return Err("too many tool sources".into());
        }
        if self.interop.sources.iter().any(|s| s.id == info.id) {
            return Err(format!("`{}` is already registered", info.id));
        }
        // The adapter runs on its own thread from now on (F-2); its tools
        // arrive when it lists them.
        let adapter: Box<dyn ExternalToolSource> = Box::new(
            ide_ai::isolation::IsolatedToolSource::spawn_waking(adapter, self.wake.clone())?,
        );
        let mut source = Source {
            id: info.id,
            adapter,
            tools: Vec::new(),
            listing: Some(Instant::now() + LIST_DEADLINE),
            calls: HashMap::new(),
            done: HashMap::new(),
        };
        source.take_tools(Instant::now());
        self.interop.sources.push(source);
        self.changed();
        Ok(())
    }

    /// The registered sources: id, whether its list is awaited, its tools.
    pub(crate) fn tool_sources(&self) -> impl Iterator<Item = (String, bool, Vec<String>)> + '_ {
        self.interop.sources.iter().map(|s| {
            let tools = s.tools.iter().map(|t| t.name.clone()).collect();
            (s.id.clone(), s.listing.is_some(), tools)
        })
    }

    /// The names of the tools last offered to a live external run.
    pub(crate) fn external_offered(&self, run: RunId) -> Option<Vec<String>> {
        let run = self.interop.runs.get(&run)?;
        Some(run.offered.iter().map(|t| t.name.clone()).collect())
    }

    /// Tools external sources offer, with their origin.
    pub fn external_tools(&self) -> Vec<ExternalToolInfo> {
        self.interop
            .sources
            .iter()
            .flat_map(|s| {
                s.tools.iter().map(|t| ExternalToolInfo {
                    origin: adapter_origin(&s.id, &t.name),
                    tool: t.name.clone(),
                    description: t.description.clone(),
                })
            })
            .collect()
    }

    /// Call an external tool as `cx`. Sending arguments out is sharing:
    /// the access check runs as a content query for the caller, so a
    /// folder without the sharing permission sends nothing.
    pub fn call_external_tool(
        &mut self,
        ide: &Ide,
        cx: &CallContext,
        adapter: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<u64, ToolError> {
        let denied = |message: String| ToolError::new(ToolErrorKind::Denied, message);
        // Inside an agent session no external tool runs until a real
        // adapter is separately approved (D11, F-2).
        if cx.agent_session().is_some() {
            return Err(denied(
                "external tools are not available in an agent session".into(),
            ));
        }
        if cx.cancel().is_cancelled() {
            return Err(ToolError::new(
                ToolErrorKind::Cancelled,
                "the call was cancelled",
            ));
        }
        ide.check(cx, Request::new(AccessClass::Query(Sensitivity::Content)))
            .map_err(|e| denied(crate::access::reason(&e)))?;
        if !args.is_object()
            || serde_json::to_vec(&args).map_or(usize::MAX, |v| v.len()) > MAX_ARGS_BYTES
        {
            return Err(ToolError::new(
                ToolErrorKind::InvalidInput,
                "arguments must be a JSON object within the size limit",
            ));
        }
        let source = self
            .interop
            .sources
            .iter_mut()
            .find(|s| s.id == adapter)
            .ok_or_else(|| ToolError::new(ToolErrorKind::Unavailable, "no such tool source"))?;
        let Some(offered) = source.tools.iter().find(|t| t.name == tool) else {
            return Err(ToolError::new(
                ToolErrorKind::Unavailable,
                format!("`{adapter}` offers no tool `{tool}`"),
            ));
        };
        ide_ai::interop::check_args(&offered.input_schema, &args)
            .map_err(|why| ToolError::new(ToolErrorKind::InvalidInput, why))?;
        self.interop.next_call += 1;
        let call = self.interop.next_call;
        source
            .adapter
            .start(call, tool, &args)
            .map_err(|e| ToolError::new(ToolErrorKind::Failed, bound_text(&e, 512).0))?;
        source.calls.insert(
            call,
            PendingCall {
                tool: tool.to_owned(),
                cx: cx.clone(),
            },
        );
        Ok(call)
    }

    /// The framed result of an external tool call, once finished.
    pub fn poll_external_tool(&mut self, call: u64) -> Option<Result<String, ToolError>> {
        self.collect_external_results();
        self.interop
            .sources
            .iter_mut()
            .find_map(|s| s.done.remove(&call))
    }

    fn collect_external_results(&mut self) {
        let mut listed = false;
        let now = Instant::now();
        for source in &mut self.interop.sources {
            listed |= source.take_tools(now);
            // A cancelled or late caller: stop the call, keep no result.
            let cancelled: Vec<u64> = source
                .calls
                .iter()
                .filter(|(_, c)| {
                    c.cx.cancel().is_cancelled() || c.cx.deadline().is_expired(Instant::now())
                })
                .map(|(id, _)| *id)
                .collect();
            for call in cancelled {
                source.calls.remove(&call);
                source.adapter.cancel(call);
                source.done.insert(
                    call,
                    Err(ToolError::new(
                        ToolErrorKind::Cancelled,
                        "the call was cancelled",
                    )),
                );
            }
            for result in source.adapter.poll() {
                // Results for calls not in flight (cancelled, unknown) are
                // discarded.
                let Some(pending) = source.calls.remove(&result.call) else {
                    continue;
                };
                let output = match result.output {
                    Ok(text) => Ok(frame_external(&source.id, &pending.tool, &text)),
                    Err(message) => Err(ToolError::new(
                        ToolErrorKind::Failed,
                        bound_text(&message, 512).0,
                    )),
                };
                source.done.insert(result.call, output);
            }
            while source.done.len() > MAX_TOOLS_PER_SOURCE * 4 {
                let oldest = *source.done.keys().min().expect("not empty");
                source.done.remove(&oldest);
            }
        }
        if listed {
            self.changed();
        }
    }

    // ---- external agents ----------------------------------------------------

    /// Register an external agent driver; it appears in the agent
    /// registry with origin External.
    pub fn register_external_agent(
        &mut self,
        adapter: Box<dyn ExternalAgent>,
        title: &str,
    ) -> Result<String, String> {
        self.register_external_agent_with(adapter, title, ide_ai::agent::AgentLimits::default())
    }

    /// [`Self::register_external_agent`] with limits the host chose for
    /// it, which may be above the built-in agent's; the person's budgets
    /// still cap them when a run starts.
    pub fn register_external_agent_with(
        &mut self,
        adapter: Box<dyn ExternalAgent>,
        title: &str,
        limits: ide_ai::agent::AgentLimits,
    ) -> Result<String, String> {
        let info = adapter.info();
        checked_info(&info)?;
        if self.interop.agents.len() >= MAX_ADAPTERS {
            return Err("too many external agents".into());
        }
        // The driver runs on its own thread from now on (F-2).
        let adapter: Box<dyn ExternalAgent> = Box::new(
            ide_ai::isolation::IsolatedAgent::spawn_waking(adapter, self.wake.clone())?,
        );
        self.agents
            .register_within(
                AgentDescriptor {
                    id: info.id.clone().into(),
                    title: title.chars().take(80).collect::<String>().into(),
                    driver: AgentDriver::External {
                        adapter: info.id.clone(),
                    },
                    origin: adapter_origin(&info.id, "agent"),
                    limits,
                },
                limits,
            )
            .map_err(|e| e.to_string())?;
        self.interop.agents.push((info.id.clone(), adapter));
        self.changed();
        Ok(info.id)
    }

    /// The person starts an external agent run. The host creates its
    /// identity; the agent cannot change it.
    pub fn start_external_agent(
        &mut self,
        ide: &Ide,
        agent: &str,
        objective: &str,
    ) -> Result<RunId, String> {
        let descriptor = self
            .agents
            .get(agent)
            .cloned()
            .ok_or_else(|| format!("no agent `{agent}` is registered"))?;
        let AgentDriver::External { adapter } = descriptor.driver else {
            return Err(format!("{} is not an external agent", descriptor.title));
        };
        if self.interop.runs.values().any(|r| r.adapter == adapter) {
            return Err(format!("{} is already running", descriptor.title));
        }
        if !ide.ai_enabled() {
            return Err("AI is turned off".into());
        }
        if ide.roots().is_empty() {
            return Err("open a folder first".into());
        }
        // An external agent's reads leave Sorite without the request
        // preview Sorite's own model gets, so the default (sharing allowed)
        // is not enough: every folder needs the person's explicit grant
        // (P4-034A).
        for root in ide.roots() {
            if !ide.sharing_explicitly_granted(root.root()) {
                return Err(format!(
                    "allow sharing for {} first: an external agent reads it without a request preview",
                    root.label()
                ));
            }
        }
        let objective = objective.trim();
        if objective.is_empty() {
            return Err("describe the objective first".into());
        }
        // The person's budgets cap every agent, external ones included.
        let limits = Self::budgets(ide).cap_agent(descriptor.limits);
        let now = Instant::now();
        let run = self
            .runs
            .start(
                RunKind::Agent,
                objective,
                descriptor.origin.clone(),
                RunLimits {
                    max_turns: limits.max_iterations,
                    max_tool_calls: limits.max_tool_calls,
                    max_bytes: (limits.max_tool_output_bytes as u64)
                        .saturating_mul(u64::from(limits.max_tool_calls)),
                    max_wall: limits.max_wall,
                },
                RunState::Running,
                now,
            )
            .map_err(|e| e.to_string())?;
        let cx = CallContext::new(
            Caller::Agent {
                run: run.0,
                provider: adapter.clone(),
                model: "external".into(),
            },
            CancelToken::new(),
            Deadline::after(now, limits.max_wall),
        );
        // It may propose changes: it owns every open folder, so it starts
        // only while no other run may change files (AW-012), and its
        // proposals stay inside them.
        let ownership = ide.agent_ownership_of_all();
        if let Some((other, why)) = self.agent_writer_overlap(ide, &ownership, None) {
            let _ = self
                .runs
                .finish(run, RunState::Failed, Some("another run changes files"));
            return Err(format!(
                "agent run {} already changes files here ({why}): end it, wait for it, or take over",
                other.0
            ));
        }
        let cx = cx.with_write_scope(ownership.paths().to_vec());
        let offered = ide.external_tool_catalogue();
        let (_, driver) = self
            .interop
            .agents
            .iter_mut()
            .find(|(id, _)| *id == adapter)
            .ok_or_else(|| format!("the adapter `{adapter}` is gone"))?;
        if let Err(err) = driver.start(objective) {
            let _ = self.runs.finish(run, RunState::Failed, Some(&err));
            return Err(format!("{} did not start: {err}", descriptor.title));
        }
        driver.offer_tools(offered.clone());
        self.interop.runs.insert(
            run,
            ExternalRun {
                adapter,
                cx,
                tickets: HashMap::new(),
                activity: Vec::new(),
                ownership,
                offered,
            },
        );
        self.changed();
        Ok(run)
    }

    /// Progress the external agent reported (untrusted text).
    pub fn external_activity(&self, run: RunId) -> &[String] {
        if let Some(live) = self.interop.runs.get(&run) {
            return &live.activity;
        }
        self.interop
            .ended
            .iter()
            .find(|(id, _)| *id == run)
            .map_or(&[], |(_, activity)| activity.as_slice())
    }

    /// End every external run (AI was turned off): its calls are
    /// cancelled and the agent is told.
    pub(crate) fn external_cancel_all(&mut self, ide: &mut Ide, reason: &str) {
        let runs: Vec<RunId> = self.interop.runs.keys().copied().collect();
        for run in runs {
            self.cancel_external_agent(ide, run, reason);
        }
    }

    /// The live external runs, for the Agents window.
    pub fn external_runs(&self, ide: &Ide) -> Vec<ExternalRunInfo> {
        let mut runs: Vec<ExternalRunInfo> = self
            .interop
            .runs
            .iter()
            .map(|(run, r)| ExternalRunInfo {
                run: *run,
                adapter: r.adapter.clone(),
                owns: r.ownership.paths().to_vec(),
                stale: ide.caller_staleness(&r.cx),
            })
            .collect();
        runs.sort_by_key(|r| r.run.0);
        runs
    }

    /// Ended external runs whose progress is kept, newest last.
    pub fn ended_external_runs(&self) -> impl Iterator<Item = RunId> + '_ {
        self.interop.ended.iter().map(|(run, _)| *run)
    }

    /// A live external writer whose folders overlap `wanted` (AW-012).
    pub(crate) fn external_writer_overlap(
        &self,
        ide: &Ide,
        wanted: &crate::agent_ownership::Ownership,
    ) -> Option<(RunId, crate::agent_ownership::Overlap)> {
        self.interop.runs.iter().find_map(|(run, r)| {
            if r.ownership.folders.is_empty() || !ide.agent_ownership_current(&r.ownership) {
                return None;
            }
            ide.agent_overlap(&r.ownership, wanted).map(|o| (*run, o))
        })
    }

    /// The person stops an external run. Its calls are cancelled and the
    /// agent is told; nothing it sends afterwards is taken.
    pub fn cancel_external_agent(&mut self, ide: &mut Ide, run: RunId, reason: &str) {
        self.runs.cancel(run, reason);
        self.end_external(ide, run);
    }

    fn end_external(&mut self, ide: &mut Ide, run: RunId) {
        let Some(mut state) = self.interop.runs.remove(&run) else {
            return;
        };
        state.cx.cancel().cancel();
        if self.interop.ended.len() >= MAX_ENDED {
            self.interop.ended.pop_front();
        }
        self.interop
            .ended
            .push_back((run, std::mem::take(&mut state.activity)));
        for ticket in state.tickets.keys() {
            ide.cancel_capability(CallTicket(*ticket));
        }
        if let Some((_, driver)) = self
            .interop
            .agents
            .iter_mut()
            .find(|(id, _)| *id == state.adapter)
        {
            driver.cancel();
        }
        self.changed();
    }

    /// One owner-thread turn of every external run (bounded work).
    pub(super) fn interop_tick(&mut self, ide: &mut Ide, now: Instant) {
        self.interop.again = false;
        self.collect_external_results();
        let runs: Vec<RunId> = self.interop.runs.keys().copied().collect();
        for run in runs {
            if self.runs.get(run).is_none_or(|r| r.state.is_terminal()) {
                self.end_external(ide, run);
                continue;
            }
            // A permission change ends its ownership (AW-012); a changed
            // tool list is offered again (it grants nothing by itself).
            let catalogue = ide.external_tool_catalogue();
            if let Some(state) = self.interop.runs.get_mut(&run) {
                if !state.ownership.folders.is_empty()
                    && !ide.agent_ownership_current(&state.ownership)
                {
                    state.ownership = crate::agent_ownership::Ownership::default();
                    state.cx = state.cx.clone().with_write_scope(Vec::new());
                }
                if state.offered != catalogue {
                    state.offered = catalogue.clone();
                    let adapter = state.adapter.clone();
                    if let Some((_, driver)) = self
                        .interop
                        .agents
                        .iter_mut()
                        .find(|(id, _)| *id == adapter)
                    {
                        driver.offer_tools(catalogue);
                    }
                }
            }
            self.external_results(ide, run);
            for taken in 0..=MAX_REQUESTS_PER_TURN {
                if taken == MAX_REQUESTS_PER_TURN {
                    // More may wait: take them on the next turn, at once.
                    self.interop.again = true;
                    break;
                }
                let Some(state) = self.interop.runs.get(&run) else {
                    break;
                };
                let adapter = state.adapter.clone();
                let Some((_, driver)) = self
                    .interop
                    .agents
                    .iter_mut()
                    .find(|(id, _)| *id == adapter)
                else {
                    break;
                };
                let Some(request) = driver.next_request() else {
                    break;
                };
                self.external_request(ide, run, request, now);
                if self.runs.get(run).is_none_or(|r| r.state.is_terminal()) {
                    self.end_external(ide, run);
                    break;
                }
            }
        }
    }

    fn reply(&mut self, run: RunId, reply: AgentReply) {
        let Some(adapter) = self.interop.runs.get(&run).map(|r| r.adapter.clone()) else {
            return;
        };
        if let Some((_, driver)) = self
            .interop
            .agents
            .iter_mut()
            .find(|(id, _)| *id == adapter)
        {
            driver.reply(reply);
        }
    }

    fn external_request(&mut self, ide: &mut Ide, run: RunId, request: AgentRequest, now: Instant) {
        let Some(cx) = self.interop.runs.get(&run).map(|r| r.cx.clone()) else {
            return;
        };
        match request {
            AgentRequest::ToolCall { id, tool, args } => {
                if self.runs.account(run, 0, 1, 0).is_err() {
                    return;
                }
                let _ = self.runs.transition(run, RunState::AwaitingTool);
                // A catalogue (wire) name names the same capability.
                let tool = ide.external_tool_id(&tool).unwrap_or(tool);
                match ide.call_capability(&cx, &tool, args) {
                    Ok(ticket) => {
                        if let Some(state) = self.interop.runs.get_mut(&run) {
                            state.tickets.insert(ticket.0, id);
                        }
                    }
                    Err(err) => {
                        let _ = self.runs.transition(run, RunState::Running);
                        self.reply(
                            run,
                            AgentReply::ToolResult {
                                id,
                                output: Err(err.message),
                            },
                        );
                    }
                }
            }
            AgentRequest::Propose { id, proposal } => {
                if self.runs.account(run, 1, 0, 0).is_err() {
                    return;
                }
                let outcome = ide
                    .submit_proposal(&cx, &proposal, now)
                    .map(|p| p.0)
                    .map_err(|r| crate::access::reason(&r.error));
                self.reply(run, AgentReply::Proposed { id, outcome });
            }
            AgentRequest::Cancel { id } => {
                let ticket = self.interop.runs.get_mut(&run).and_then(|state| {
                    let ticket = state
                        .tickets
                        .iter()
                        .find(|(_, r)| **r == id)
                        .map(|(t, _)| *t)?;
                    state.tickets.remove(&ticket);
                    Some(ticket)
                });
                if let Some(ticket) = ticket {
                    ide.cancel_capability(CallTicket(ticket));
                    if self
                        .interop
                        .runs
                        .get(&run)
                        .is_some_and(|s| s.tickets.is_empty())
                    {
                        let _ = self.runs.transition(run, RunState::Running);
                    }
                    self.reply(
                        run,
                        AgentReply::ToolResult {
                            id,
                            output: Err("the call was cancelled".into()),
                        },
                    );
                }
            }
            AgentRequest::Message(text) => {
                let (text, _) = bound_text(&text, 512);
                if self.runs.account(run, 0, 0, text.len() as u64).is_err() {
                    return;
                }
                if let Some(state) = self.interop.runs.get_mut(&run) {
                    if state.activity.len() >= MAX_ACTIVITY {
                        state.activity.remove(0);
                    }
                    state.activity.push(text);
                }
                self.changed();
            }
            AgentRequest::Finish { summary } => {
                let (summary, _) = bound_text(&summary, 2000);
                if let Some(state) = self.interop.runs.get_mut(&run) {
                    if state.activity.len() >= MAX_ACTIVITY {
                        state.activity.remove(0);
                    }
                    state.activity.push(summary);
                }
                let state = self.runs.get(run).map(|r| r.state);
                if state.is_some_and(|s| !s.can_move_to(RunState::Completed)) {
                    let _ = self.runs.transition(run, RunState::Running);
                }
                let _ = self.runs.transition(run, RunState::Completed);
                self.changed();
            }
        }
    }

    /// Deliver finished capability calls to the agent, framed as data.
    fn external_results(&mut self, ide: &mut Ide, run: RunId) {
        let Some(tickets) = self.interop.runs.get(&run).map(|r| {
            r.tickets
                .iter()
                .map(|(t, id)| (*t, *id))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        for (ticket, id) in tickets {
            let Some(result) = ide.poll_capability(CallTicket(ticket)) else {
                continue;
            };
            if let Some(state) = self.interop.runs.get_mut(&run) {
                state.tickets.remove(&ticket);
            }
            let output = match result {
                Ok(output) => {
                    let (content, _) = bound_text(&output.content, MAX_RESULT_BYTES);
                    if self.runs.account(run, 0, 0, content.len() as u64).is_err() {
                        return;
                    }
                    Ok(frame_external("sorite", "capability", &content))
                }
                Err(err) => Err(err.message),
            };
            if self
                .interop
                .runs
                .get(&run)
                .is_some_and(|r| r.tickets.is_empty())
            {
                let _ = self.runs.transition(run, RunState::Running);
            }
            self.reply(run, AgentReply::ToolResult { id, output });
            self.changed();
        }
    }

    /// Sorite is closing: release every adapter. Each one hears a cancel
    /// for a run in flight, and its thread ends once the host lets go of
    /// it (one stuck inside the adapter ends with the process).
    pub(super) fn interop_shutdown(&mut self) {
        for (id, mut driver) in std::mem::take(&mut self.interop.agents) {
            if self.interop.runs.values().any(|r| r.adapter == id) {
                driver.cancel();
            }
            self.agents.unregister(&id);
        }
        for mut source in std::mem::take(&mut self.interop.sources) {
            for call in source.calls.keys() {
                source.adapter.cancel(*call);
            }
        }
        self.changed();
    }

    /// Whether any external work is in flight (for polling).
    pub(super) fn interop_busy(&self) -> bool {
        !self.interop.runs.is_empty()
            || self
                .interop
                .sources
                .iter()
                .any(|s| !s.calls.is_empty() || s.listing.is_some())
    }

    /// How soon external work wants another turn.
    ///
    /// Adapters wake the owner when they queue requests or results, and
    /// capability results arrive through the core's own events, so a run
    /// waiting on its agent costs no polling (P4-034A measured a 50 ms
    /// poll here at 44% of a CPU on a software-rendered window). Run
    /// wall-clock limits are the run registry's own deadline.
    pub(super) fn interop_deadline(&self, now: Instant) -> Option<Instant> {
        (self.interop_busy() && self.interop.again).then_some(now)
    }
}
