//! Adapters behind their own thread (Phase 3 036, Phase 3A F-2).
//!
//! The seam's traits ([`ExternalAgent`], [`ExternalToolSource`]) are
//! called on the owner thread and must not block. An adapter cannot be
//! trusted to keep that promise, so the host wraps every adapter it
//! registers in [`IsolatedAgent`] or [`IsolatedToolSource`]: the adapter
//! lives on a worker thread, and the owner talks to it only through
//! bounded channels, never waiting.
//!
//! - **Never blocks the owner.** Every owner-side method uses `try_send` or
//!   `try_recv`. A stalled adapter stops answering; the owner keeps
//!   running, and the host's run deadline ends the run.
//! - **Backpressure.** The worker takes a new request from the adapter only
//!   while the bounded queue to the owner has room, so a flooding adapter
//!   is throttled at the source.
//! - **Late results are dropped.** Agent requests carry the run epoch they
//!   were made in; anything from an earlier run (or after a cancel) is
//!   discarded. Tool results for calls the host no longer waits for are
//!   discarded by the host.
//! - **Limits.** A full command queue means the adapter is not keeping up:
//!   the command is refused (start fails; a lost reply or cancel marks the
//!   adapter stalled, and a stalled agent's runs end with the reason).
//!
//! - **Bounded memory.** Sizes are enforced on the worker, before anything
//!   is queued: agent messages are cut at [`MAX_MESSAGE_BYTES`]; a tool
//!   call with oversized arguments or name, or a proposal over
//!   [`MAX_PROPOSAL_BYTES`], is refused to the agent and never queued;
//!   requests waiting for the owner hold at most [`MAX_QUEUED_BYTES`] (or
//!   one larger proposal alone). Tool results are cut at
//!   [`MAX_RESULT_BYTES`] and the tool list at [`MAX_TOOLS_PER_SOURCE`]
//!   entries with bounded descriptions and schemas. A source has at most
//!   [`MAX_OPEN_CALLS`] calls open.
//!
//! **Not a sandbox.** A worker thread shares the process, its memory, its
//! files and its permissions. It keeps a slow or flooding adapter from
//! holding up the owner and bounds what it can queue; it does not contain
//! a hostile or crashing adapter. A thread stuck inside the adapter cannot
//! be reclaimed in-process. Production external adapters must run out of
//! process, in a host that needs its own ADR and the owner's approval; the
//! in-process adapters here are built-in and test adapters.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::time::Duration;

use serde_json::Value;

use std::sync::atomic::AtomicUsize;

use crate::interop::{
    AdapterInfo, AgentReply, AgentRequest, ExternalAgent, ExternalResult, ExternalTool,
    ExternalToolSource, MAX_ARGS_BYTES, MAX_DESCRIPTION_CHARS, MAX_MESSAGE_BYTES, MAX_OPEN_CALLS,
    MAX_PROPOSAL_BYTES, MAX_QUEUED_BYTES, MAX_RESULT_BYTES, MAX_SCHEMA_BYTES, MAX_TOOL_NAME_BYTES,
    MAX_TOOLS_PER_SOURCE, bound_text,
};

/// Commands waiting for the worker.
pub const COMMAND_QUEUE: usize = 64;
/// Requests or results waiting for the owner.
pub const OUTPUT_QUEUE: usize = 64;
/// How long the worker waits for a command before asking the adapter
/// again.
const IDLE: Duration = Duration::from_millis(5);

enum AgentCommand {
    Start { epoch: u64, objective: String },
    Reply(AgentReply),
    Tools(Vec<ExternalTool>),
    Cancel,
}

/// An [`ExternalAgent`] on its own thread.
pub struct IsolatedAgent {
    info: AdapterInfo,
    commands: SyncSender<AgentCommand>,
    requests: Receiver<(u64, usize, AgentRequest)>,
    /// The current run's epoch; requests of other epochs are dropped.
    epoch: Arc<AtomicU64>,
    stalled: Arc<AtomicBool>,
    /// Bytes of requests waiting in the queue to the owner.
    queued: Arc<AtomicUsize>,
}

impl std::fmt::Debug for IsolatedAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsolatedAgent")
            .field("id", &self.info.id)
            .field("stalled", &self.is_stalled())
            .finish()
    }
}

/// Called on the worker thread when something waits for the owner.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

impl IsolatedAgent {
    /// [`Self::spawn_waking`] for an owner that polls on its own.
    pub fn spawn(adapter: Box<dyn ExternalAgent>) -> Result<Self, String> {
        Self::spawn_waking(adapter, Arc::new(|| {}))
    }

    /// The adapter on its own thread; `wake` is called whenever requests
    /// were queued for the owner, so the owner need not poll.
    pub fn spawn_waking(adapter: Box<dyn ExternalAgent>, wake: Wake) -> Result<Self, String> {
        let info = adapter.info();
        let (commands, worker_commands) = mpsc::sync_channel(COMMAND_QUEUE);
        let (worker_requests, requests) = mpsc::sync_channel(OUTPUT_QUEUE);
        let epoch = Arc::new(AtomicU64::new(0));
        let stalled = Arc::new(AtomicBool::new(false));
        let queued = Arc::new(AtomicUsize::new(0));
        let worker_queued = Arc::clone(&queued);
        std::thread::Builder::new()
            .name("ai-agent-adapter".into())
            .spawn(move || {
                agent_worker(
                    adapter,
                    worker_commands,
                    worker_requests,
                    worker_queued,
                    wake,
                )
            })
            .map_err(|e| format!("could not start the adapter's thread: {e}"))?;
        Ok(Self {
            info,
            commands,
            requests,
            epoch,
            stalled,
            queued,
        })
    }

    /// The adapter stopped taking commands (its thread is stuck or gone).
    pub fn is_stalled(&self) -> bool {
        self.stalled.load(Ordering::Relaxed)
    }

    fn send(&self, command: AgentCommand) -> Result<(), String> {
        self.commands.try_send(command).map_err(|_| {
            self.stalled.store(true, Ordering::Relaxed);
            "the adapter is not responding".to_owned()
        })
    }
}

/// Bring a request within bounds before it is queued: its size, or the
/// refusal the agent gets instead (the request is then dropped).
fn bound_request(request: AgentRequest) -> Result<(usize, AgentRequest), AgentReply> {
    let cut = |text: String| bound_text(&text, MAX_MESSAGE_BYTES).0;
    match request {
        AgentRequest::Message(text) => {
            let text = cut(text);
            Ok((text.len(), AgentRequest::Message(text)))
        }
        AgentRequest::Finish { summary } => {
            let summary = cut(summary);
            Ok((summary.len(), AgentRequest::Finish { summary }))
        }
        AgentRequest::Cancel { id } => Ok((8, AgentRequest::Cancel { id })),
        AgentRequest::ToolCall { id, tool, args } => {
            let size = serde_json::to_vec(&args).map_or(usize::MAX, |v| v.len());
            if tool.len() > MAX_TOOL_NAME_BYTES || size > MAX_ARGS_BYTES {
                return Err(AgentReply::ToolResult {
                    id,
                    output: Err(format!(
                        "refused: a tool name is at most {MAX_TOOL_NAME_BYTES} bytes and arguments at most {MAX_ARGS_BYTES} bytes"
                    )),
                });
            }
            Ok((size + tool.len(), AgentRequest::ToolCall { id, tool, args }))
        }
        AgentRequest::Propose { id, proposal } => {
            let size = serde_json::to_vec(&proposal).map_or(usize::MAX, |v| v.len());
            if size > MAX_PROPOSAL_BYTES {
                return Err(AgentReply::Proposed {
                    id,
                    outcome: Err(format!(
                        "refused: a proposal is at most {MAX_PROPOSAL_BYTES} bytes"
                    )),
                });
            }
            Ok((size, AgentRequest::Propose { id, proposal }))
        }
    }
}

fn agent_worker(
    mut adapter: Box<dyn ExternalAgent>,
    commands: Receiver<AgentCommand>,
    requests: SyncSender<(u64, usize, AgentRequest)>,
    queued: Arc<AtomicUsize>,
    wake: Wake,
) {
    let mut epoch = 0;
    let mut running = false;
    // A request the queue had no room for: offered again first.
    let mut held: Option<(usize, AgentRequest)> = None;
    loop {
        // Between runs the worker sleeps until told otherwise: an idle
        // adapter costs no polling.
        let command = if running {
            commands.recv_timeout(IDLE)
        } else {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match command {
            Ok(AgentCommand::Start {
                epoch: next,
                objective,
            }) => {
                epoch = next;
                held = None;
                running = match adapter.start(&objective) {
                    Ok(()) => true,
                    Err(err) => {
                        // The owner learns it as the run's end.
                        wake_after(
                            &wake,
                            requests.try_send((
                                epoch,
                                0,
                                AgentRequest::Finish {
                                    summary: bound_text(
                                        &format!("the agent did not start: {err}"),
                                        MAX_MESSAGE_BYTES,
                                    )
                                    .0,
                                },
                            )),
                        );
                        false
                    }
                };
                continue;
            }
            Ok(AgentCommand::Reply(reply)) => {
                if running {
                    adapter.reply(reply);
                }
                continue;
            }
            Ok(AgentCommand::Tools(tools)) => {
                if running {
                    adapter.offer_tools(tools);
                }
                continue;
            }
            Ok(AgentCommand::Cancel) => {
                running = false;
                held = None;
                adapter.cancel();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if running {
                    adapter.cancel();
                }
                return;
            }
        }
        // Take requests only while the owner's queue has room (at most
        // the queue's size before commands are read again).
        if !running {
            continue;
        }
        let mut sent = false;
        loop {
            let (size, request) = match held.take() {
                Some(next) => next,
                None => match adapter.next_request().map(bound_request) {
                    None => break,
                    Some(Ok(next)) => next,
                    Some(Err(refusal)) => {
                        adapter.reply(refusal);
                        continue;
                    }
                },
            };
            let waiting = queued.load(Ordering::Acquire);
            if waiting > 0 && waiting + size > MAX_QUEUED_BYTES {
                held = Some((size, request));
                break;
            }
            queued.fetch_add(size, Ordering::AcqRel);
            match requests.try_send((epoch, size, request)) {
                Ok(()) => sent = true,
                Err(mpsc::TrySendError::Full((_, size, request))) => {
                    queued.fetch_sub(size, Ordering::AcqRel);
                    held = Some((size, request));
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
        if sent {
            wake();
        }
    }
}

fn wake_after<E>(wake: &Wake, sent: Result<(), E>) {
    if sent.is_ok() {
        wake();
    }
}

impl ExternalAgent for IsolatedAgent {
    fn info(&self) -> AdapterInfo {
        self.info.clone()
    }

    fn start(&mut self, objective: &str) -> Result<(), String> {
        if self.is_stalled() {
            return Err("the adapter is not responding".into());
        }
        let epoch = self.epoch.fetch_add(1, Ordering::Relaxed) + 1;
        self.send(AgentCommand::Start {
            epoch,
            objective: objective.to_owned(),
        })
    }

    fn next_request(&mut self) -> Option<AgentRequest> {
        let current = self.epoch.load(Ordering::Relaxed);
        loop {
            match self.requests.try_recv() {
                Ok((epoch, size, request)) => {
                    self.queued.fetch_sub(size, Ordering::AcqRel);
                    if epoch == current {
                        return Some(request);
                    }
                    // A request of an earlier run (or after cancel) is late.
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stalled.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
        // Stuck or gone: end the run with the reason rather than wait.
        if self.is_stalled() {
            self.epoch.fetch_add(1, Ordering::Relaxed);
            return Some(AgentRequest::Finish {
                summary: "the agent stopped responding".into(),
            });
        }
        None
    }

    fn reply(&mut self, reply: AgentReply) {
        let _ = self.send(AgentCommand::Reply(reply));
    }

    fn offer_tools(&mut self, tools: Vec<ExternalTool>) {
        let _ = self.send(AgentCommand::Tools(tools));
    }

    fn cancel(&mut self) {
        // Everything of this run is late from now on.
        self.epoch.fetch_add(1, Ordering::Relaxed);
        let _ = self.send(AgentCommand::Cancel);
    }
}

enum ToolCommand {
    Start {
        call: u64,
        tool: String,
        args: Value,
    },
    Cancel(u64),
}

/// An [`ExternalToolSource`] on its own thread. Its tool list arrives
/// when the adapter gives it; until then [`ExternalToolSource::tools`] is
/// empty.
pub struct IsolatedToolSource {
    info: AdapterInfo,
    commands: SyncSender<ToolCommand>,
    results: Receiver<ExternalResult>,
    tools: Receiver<Vec<ExternalTool>>,
    listed: Option<Vec<ExternalTool>>,
    stalled: Arc<AtomicBool>,
    /// Calls started and not yet answered or cancelled.
    open: HashSet<u64>,
}

impl std::fmt::Debug for IsolatedToolSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsolatedToolSource")
            .field("id", &self.info.id)
            .field("stalled", &self.is_stalled())
            .finish()
    }
}

impl IsolatedToolSource {
    /// [`Self::spawn_waking`] for an owner that polls on its own.
    pub fn spawn(adapter: Box<dyn ExternalToolSource>) -> Result<Self, String> {
        Self::spawn_waking(adapter, Arc::new(|| {}))
    }

    /// The source on its own thread; `wake` is called whenever its tool
    /// list or results were queued for the owner.
    pub fn spawn_waking(adapter: Box<dyn ExternalToolSource>, wake: Wake) -> Result<Self, String> {
        let info = adapter.info();
        let (commands, worker_commands) = mpsc::sync_channel(COMMAND_QUEUE);
        let (worker_results, results) = mpsc::sync_channel(OUTPUT_QUEUE);
        let (worker_tools, tools) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("ai-tool-adapter".into())
            .spawn(move || {
                tool_worker(adapter, worker_commands, worker_results, worker_tools, wake)
            })
            .map_err(|e| format!("could not start the adapter's thread: {e}"))?;
        Ok(Self {
            info,
            commands,
            results,
            tools,
            listed: None,
            stalled: Arc::new(AtomicBool::new(false)),
            open: HashSet::new(),
        })
    }

    pub fn is_stalled(&self) -> bool {
        self.stalled.load(Ordering::Relaxed)
    }
}

fn tool_worker(
    mut adapter: Box<dyn ExternalToolSource>,
    commands: Receiver<ToolCommand>,
    results: SyncSender<ExternalResult>,
    tools: SyncSender<Vec<ExternalTool>>,
    wake: Wake,
) {
    // Bounded before it is queued: entries, descriptions and schemas.
    let listed: Vec<ExternalTool> = adapter
        .tools()
        .into_iter()
        .filter(|t| {
            t.name.len() <= MAX_TOOL_NAME_BYTES
                && serde_json::to_vec(&t.input_schema).map_or(usize::MAX, |v| v.len())
                    <= MAX_SCHEMA_BYTES
        })
        .take(MAX_TOOLS_PER_SOURCE)
        .map(|mut t| {
            t.description = t.description.chars().take(MAX_DESCRIPTION_CHARS).collect();
            t
        })
        .collect();
    if tools.try_send(listed).is_err() {
        return;
    }
    wake();
    let mut held: VecDeque<ExternalResult> = VecDeque::new();
    // Calls started and not yet answered or cancelled. With none (and
    // nothing held) the worker sleeps: an idle source costs no polling.
    let mut open: HashSet<u64> = HashSet::new();
    loop {
        let command = if open.is_empty() && held.is_empty() {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            commands.recv_timeout(IDLE)
        };
        match command {
            Ok(ToolCommand::Start { call, tool, args }) => {
                match adapter.start(call, &tool, &args) {
                    Ok(()) => {
                        open.insert(call);
                    }
                    Err(err) => held.push_back(bound_result(ExternalResult {
                        call,
                        output: Err(err),
                    })),
                }
            }
            Ok(ToolCommand::Cancel(call)) => {
                held.retain(|r| r.call != call);
                if open.remove(&call) {
                    adapter.cancel(call);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Collect only while there is room (backpressure on the adapter);
        // results for calls nobody waits for are late and dropped.
        if !open.is_empty() && held.len() < OUTPUT_QUEUE {
            for result in adapter.poll().into_iter().take(OUTPUT_QUEUE) {
                if open.remove(&result.call) {
                    held.push_back(bound_result(result));
                }
            }
        }
        let mut sent = false;
        while let Some(result) = held.pop_front() {
            match results.try_send(result) {
                Ok(()) => sent = true,
                Err(mpsc::TrySendError::Full(result)) => {
                    held.push_front(result);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
        if sent {
            wake();
        }
    }
}

/// A result within bounds before it is queued: output cut at
/// [`MAX_RESULT_BYTES`] (one more byte than that is kept so the host still
/// sees that it was cut), an error at [`MAX_MESSAGE_BYTES`].
fn bound_result(result: ExternalResult) -> ExternalResult {
    ExternalResult {
        call: result.call,
        output: match result.output {
            Ok(text) => Ok(bound_text(&text, MAX_RESULT_BYTES + 4).0),
            Err(text) => Err(bound_text(&text, MAX_MESSAGE_BYTES).0),
        },
    }
}

impl ExternalToolSource for IsolatedToolSource {
    fn info(&self) -> AdapterInfo {
        self.info.clone()
    }

    fn tools(&mut self) -> Vec<ExternalTool> {
        if self.listed.is_none()
            && let Ok(tools) = self.tools.try_recv()
        {
            self.listed = Some(tools);
        }
        self.listed.clone().unwrap_or_default()
    }

    fn start(&mut self, call: u64, tool: &str, args: &Value) -> Result<(), String> {
        if self.open.len() >= MAX_OPEN_CALLS {
            return Err(format!(
                "the tool source already has {MAX_OPEN_CALLS} calls open"
            ));
        }
        self.commands
            .try_send(ToolCommand::Start {
                call,
                tool: tool.to_owned(),
                args: args.clone(),
            })
            .map_err(|_| {
                self.stalled.store(true, Ordering::Relaxed);
                "the tool source is not responding".to_owned()
            })?;
        self.open.insert(call);
        Ok(())
    }

    fn poll(&mut self) -> Vec<ExternalResult> {
        let mut out = Vec::new();
        while out.len() < OUTPUT_QUEUE {
            match self.results.try_recv() {
                Ok(result) => {
                    self.open.remove(&result.call);
                    out.push(result);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stalled.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
        out
    }

    fn cancel(&mut self, call: u64) {
        self.open.remove(&call);
        if self.commands.try_send(ToolCommand::Cancel(call)).is_err() {
            self.stalled.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    #[derive(Default)]
    struct Log {
        queue: VecDeque<AgentRequest>,
        asked: usize,
        flood: bool,
        cancelled: bool,
        results: Vec<ExternalResult>,
        polls: usize,
        replies: Vec<AgentReply>,
    }

    struct Agent(Arc<Mutex<Log>>);

    impl ExternalAgent for Agent {
        fn info(&self) -> AdapterInfo {
            AdapterInfo {
                id: "t.agent/a".into(),
                name: "t".into(),
            }
        }
        fn start(&mut self, _objective: &str) -> Result<(), String> {
            Ok(())
        }
        fn next_request(&mut self) -> Option<AgentRequest> {
            let mut log = self.0.lock().unwrap();
            log.asked += 1;
            if log.flood {
                Some(AgentRequest::Message("x".into()))
            } else {
                log.queue.pop_front()
            }
        }
        fn reply(&mut self, reply: AgentReply) {
            self.0.lock().unwrap().replies.push(reply);
        }
        fn cancel(&mut self) {
            self.0.lock().unwrap().cancelled = true;
        }
    }

    fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn message(text: &str) -> AgentRequest {
        AgentRequest::Message(text.into())
    }

    #[test]
    fn requests_of_a_cancelled_run_are_dropped() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut agent = IsolatedAgent::spawn(Box::new(Agent(Arc::clone(&log)))).unwrap();
        agent.start("one").unwrap();
        log.lock().unwrap().queue.push_back(message("first run"));
        // Let it reach the owner's queue, then cancel without taking it.
        wait("queued", || log.lock().unwrap().queue.is_empty());
        std::thread::sleep(Duration::from_millis(20));
        agent.cancel();
        wait("cancelled", || log.lock().unwrap().cancelled);
        assert!(agent.next_request().is_none(), "late request dropped");
        agent.start("two").unwrap();
        log.lock().unwrap().queue.push_back(message("second run"));
        wait("second", || log.lock().unwrap().queue.is_empty());
        let deadline = Instant::now() + Duration::from_secs(10);
        let got = loop {
            if let Some(request) = agent.next_request() {
                break request;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(matches!(got, AgentRequest::Message(m) if m == "second run"));
    }

    #[test]
    fn a_flooding_agent_is_throttled_at_the_source() {
        let log = Arc::new(Mutex::new(Log {
            flood: true,
            ..Log::default()
        }));
        let mut agent = IsolatedAgent::spawn(Box::new(Agent(Arc::clone(&log)))).unwrap();
        agent.start("flood").unwrap();
        wait("filled", || log.lock().unwrap().asked >= OUTPUT_QUEUE);
        std::thread::sleep(Duration::from_millis(100));
        let asked = log.lock().unwrap().asked;
        assert!(asked <= OUTPUT_QUEUE + 1, "{asked}");
        // Taking requests makes room for exactly as many more.
        for _ in 0..10 {
            assert!(agent.next_request().is_some());
        }
        wait("refilled", || log.lock().unwrap().asked >= asked + 10);
        std::thread::sleep(Duration::from_millis(50));
        assert!(log.lock().unwrap().asked <= asked + 10);
    }

    #[test]
    fn an_idle_agent_is_not_asked_for_anything() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut agent = IsolatedAgent::spawn(Box::new(Agent(Arc::clone(&log)))).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(log.lock().unwrap().asked, 0, "not started");
        agent.start("x").unwrap();
        wait("asked", || log.lock().unwrap().asked > 0);
        agent.cancel();
        wait("cancelled", || log.lock().unwrap().cancelled);
        std::thread::sleep(Duration::from_millis(20));
        let asked = log.lock().unwrap().asked;
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(log.lock().unwrap().asked, asked, "asleep after the run");
    }

    struct Source(Arc<Mutex<Log>>);

    impl ExternalToolSource for Source {
        fn info(&self) -> AdapterInfo {
            AdapterInfo {
                id: "t.tools/a".into(),
                name: "t".into(),
            }
        }
        fn tools(&mut self) -> Vec<ExternalTool> {
            vec![ExternalTool {
                name: "t".into(),
                description: String::new(),
                input_schema: serde_json::json!({"type": "object"}),
            }]
        }
        fn start(&mut self, _call: u64, _tool: &str, _args: &Value) -> Result<(), String> {
            Ok(())
        }
        fn poll(&mut self) -> Vec<ExternalResult> {
            let mut log = self.0.lock().unwrap();
            log.polls += 1;
            std::mem::take(&mut log.results)
        }
        fn cancel(&mut self, _call: u64) {
            self.0.lock().unwrap().cancelled = true;
        }
    }

    #[test]
    fn a_tool_source_is_polled_only_for_open_calls_and_late_results_are_dropped() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut source = IsolatedToolSource::spawn(Box::new(Source(Arc::clone(&log)))).unwrap();
        wait("listed", || !source.tools().is_empty());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(log.lock().unwrap().polls, 0, "no calls, no polling");
        source.start(1, "t", &serde_json::json!({})).unwrap();
        source.start(2, "t", &serde_json::json!({})).unwrap();
        wait("polled", || log.lock().unwrap().polls > 0);
        source.cancel(2);
        wait("cancelled", || log.lock().unwrap().cancelled);
        log.lock().unwrap().results.extend([
            ExternalResult {
                call: 2,
                output: Ok("late".into()),
            },
            ExternalResult {
                call: 1,
                output: Ok("one".into()),
            },
        ]);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut got = Vec::new();
        while got.is_empty() {
            got = source.poll();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].call, 1);
        // Nothing open: the worker sleeps again.
        std::thread::sleep(Duration::from_millis(20));
        let polls = log.lock().unwrap().polls;
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(log.lock().unwrap().polls, polls);
        assert!(source.poll().is_empty());
    }

    fn proposal(explanation_bytes: usize) -> ide_contracts::wire::Proposal {
        ide_contracts::wire::Proposal {
            title: "t".into(),
            source: ide_contracts::wire::CallerRecord::User,
            explanation: "x".repeat(explanation_bytes),
            evidence: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// 036 review: sizes are enforced before anything is queued.
    #[test]
    fn oversized_requests_are_refused_or_cut_before_they_are_queued() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut agent = IsolatedAgent::spawn(Box::new(Agent(Arc::clone(&log)))).unwrap();
        agent.start("big").unwrap();
        {
            let mut log = log.lock().unwrap();
            log.queue.push_back(AgentRequest::ToolCall {
                id: 1,
                tool: "t".into(),
                args: serde_json::json!({"a": "x".repeat(MAX_ARGS_BYTES)}),
            });
            log.queue.push_back(AgentRequest::ToolCall {
                id: 2,
                tool: "n".repeat(MAX_TOOL_NAME_BYTES + 1),
                args: serde_json::json!({}),
            });
            log.queue.push_back(AgentRequest::Propose {
                id: 3,
                proposal: proposal(MAX_PROPOSAL_BYTES),
            });
            log.queue
                .push_back(message(&"m".repeat(MAX_MESSAGE_BYTES * 4)));
        }
        wait("refused", || log.lock().unwrap().replies.len() == 3);
        let replies = log.lock().unwrap().replies.clone();
        assert!(
            matches!(&replies[0], AgentReply::ToolResult { id: 1, output: Err(e) } if e.contains("refused"))
        );
        assert!(matches!(
            &replies[1],
            AgentReply::ToolResult {
                id: 2,
                output: Err(_)
            }
        ));
        assert!(
            matches!(&replies[2], AgentReply::Proposed { id: 3, outcome: Err(e) } if e.contains("refused"))
        );
        // Only the message reaches the owner, cut.
        let mut got = None;
        wait("message", || {
            got = agent.next_request();
            got.is_some()
        });
        assert!(matches!(got, Some(AgentRequest::Message(m)) if m.len() == MAX_MESSAGE_BYTES));
        assert!(agent.next_request().is_none());
        assert_eq!(agent.queued.load(Ordering::Acquire), 0);
    }

    #[test]
    fn queued_requests_are_bounded_in_bytes() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut agent = IsolatedAgent::spawn(Box::new(Agent(Arc::clone(&log)))).unwrap();
        agent.start("bytes").unwrap();
        let each = MAX_QUEUED_BYTES / 4;
        for id in 0..10 {
            log.lock().unwrap().queue.push_back(AgentRequest::Propose {
                id,
                proposal: proposal(each),
            });
        }
        // The worker stops taking requests once the bytes are used up,
        // although the queue still has room for more entries.
        std::thread::sleep(Duration::from_millis(200));
        let queued = agent.queued.load(Ordering::Acquire);
        assert!(queued <= MAX_QUEUED_BYTES, "{queued}");
        let left = log.lock().unwrap().queue.len();
        assert!(left >= 10 - 4, "taken {}", 10 - left);
        // Taking them frees room; all ten arrive in order.
        let mut ids = Vec::new();
        wait("all", || {
            while let Some(AgentRequest::Propose { id, .. }) = agent.next_request() {
                ids.push(id);
            }
            ids.len() == 10
        });
        assert_eq!(ids, (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn a_tool_source_has_bounded_open_calls_results_and_listing() {
        struct Big(Arc<Mutex<Log>>);
        impl ExternalToolSource for Big {
            fn info(&self) -> AdapterInfo {
                AdapterInfo {
                    id: "t.tools/big".into(),
                    name: "t".into(),
                }
            }
            fn tools(&mut self) -> Vec<ExternalTool> {
                (0..MAX_TOOLS_PER_SOURCE * 2)
                    .map(|n| ExternalTool {
                        name: format!("t{n}"),
                        description: "d".repeat(MAX_DESCRIPTION_CHARS * 2),
                        input_schema: serde_json::json!({"type": "object"}),
                    })
                    .collect()
            }
            fn start(&mut self, call: u64, _tool: &str, _args: &Value) -> Result<(), String> {
                self.0.lock().unwrap().results.push(ExternalResult {
                    call,
                    output: Ok("r".repeat(MAX_RESULT_BYTES * 8)),
                });
                Ok(())
            }
            fn poll(&mut self) -> Vec<ExternalResult> {
                std::mem::take(&mut self.0.lock().unwrap().results)
            }
            fn cancel(&mut self, _call: u64) {}
        }
        let log = Arc::new(Mutex::new(Log::default()));
        let mut source = IsolatedToolSource::spawn(Box::new(Big(Arc::clone(&log)))).unwrap();
        let mut tools = Vec::new();
        wait("listed", || {
            tools = source.tools();
            !tools.is_empty()
        });
        assert_eq!(tools.len(), MAX_TOOLS_PER_SOURCE);
        assert!(
            tools
                .iter()
                .all(|t| t.description.chars().count() == MAX_DESCRIPTION_CHARS)
        );
        for call in 0..MAX_OPEN_CALLS as u64 {
            source.start(call, "t0", &serde_json::json!({})).unwrap();
        }
        let refused = source.start(99, "t0", &serde_json::json!({})).unwrap_err();
        assert!(refused.contains("calls open"), "{refused}");
        let mut results = Vec::new();
        wait("answered", || {
            results.extend(source.poll());
            results.len() == MAX_OPEN_CALLS
        });
        for result in &results {
            let text = result.output.as_ref().unwrap();
            assert!(text.len() > MAX_RESULT_BYTES && text.len() <= MAX_RESULT_BYTES + 4);
        }
        // Answered calls free their places.
        source.start(100, "t0", &serde_json::json!({})).unwrap();
        source.cancel(100);
        source.start(101, "t0", &serde_json::json!({})).unwrap();
    }
}
