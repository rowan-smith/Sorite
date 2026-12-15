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
//! A thread stuck inside the adapter cannot be reclaimed in-process; that
//! is one reason a real adapter must run out of process, which needs its
//! own ADR and the owner's approval.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::time::Duration;

use serde_json::Value;

use crate::interop::{
    AdapterInfo, AgentReply, AgentRequest, ExternalAgent, ExternalResult, ExternalTool,
    ExternalToolSource,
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
    Cancel,
}

/// An [`ExternalAgent`] on its own thread.
pub struct IsolatedAgent {
    info: AdapterInfo,
    commands: SyncSender<AgentCommand>,
    requests: Receiver<(u64, AgentRequest)>,
    /// The current run's epoch; requests of other epochs are dropped.
    epoch: Arc<AtomicU64>,
    stalled: Arc<AtomicBool>,
}

impl std::fmt::Debug for IsolatedAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsolatedAgent")
            .field("id", &self.info.id)
            .field("stalled", &self.is_stalled())
            .finish()
    }
}

impl IsolatedAgent {
    pub fn spawn(adapter: Box<dyn ExternalAgent>) -> Result<Self, String> {
        let info = adapter.info();
        let (commands, worker_commands) = mpsc::sync_channel(COMMAND_QUEUE);
        let (worker_requests, requests) = mpsc::sync_channel(OUTPUT_QUEUE);
        let epoch = Arc::new(AtomicU64::new(0));
        let stalled = Arc::new(AtomicBool::new(false));
        std::thread::Builder::new()
            .name("ai-agent-adapter".into())
            .spawn(move || agent_worker(adapter, worker_commands, worker_requests))
            .map_err(|e| format!("could not start the adapter's thread: {e}"))?;
        Ok(Self {
            info,
            commands,
            requests,
            epoch,
            stalled,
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

fn agent_worker(
    mut adapter: Box<dyn ExternalAgent>,
    commands: Receiver<AgentCommand>,
    requests: SyncSender<(u64, AgentRequest)>,
) {
    let mut epoch = 0;
    let mut running = false;
    // A request the queue had no room for: offered again first.
    let mut held: Option<AgentRequest> = None;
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
                        let _ = requests.try_send((
                            epoch,
                            AgentRequest::Finish {
                                summary: format!("the agent did not start: {err}"),
                            },
                        ));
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
        while let Some(request) = held.take().or_else(|| adapter.next_request()) {
            match requests.try_send((epoch, request)) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full((_, request))) => {
                    held = Some(request);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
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
                Ok((epoch, request)) if epoch == current => return Some(request),
                // A request of an earlier run (or after cancel) is late.
                Ok(_) => {}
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
    pub fn spawn(adapter: Box<dyn ExternalToolSource>) -> Result<Self, String> {
        let info = adapter.info();
        let (commands, worker_commands) = mpsc::sync_channel(COMMAND_QUEUE);
        let (worker_results, results) = mpsc::sync_channel(OUTPUT_QUEUE);
        let (worker_tools, tools) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("ai-tool-adapter".into())
            .spawn(move || tool_worker(adapter, worker_commands, worker_results, worker_tools))
            .map_err(|e| format!("could not start the adapter's thread: {e}"))?;
        Ok(Self {
            info,
            commands,
            results,
            tools,
            listed: None,
            stalled: Arc::new(AtomicBool::new(false)),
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
) {
    if tools.try_send(adapter.tools()).is_err() {
        return;
    }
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
                    Err(err) => held.push_back(ExternalResult {
                        call,
                        output: Err(err),
                    }),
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
                    held.push_back(result);
                }
            }
        }
        while let Some(result) = held.pop_front() {
            match results.try_send(result) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(result)) => {
                    held.push_front(result);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return,
            }
        }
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
        self.commands
            .try_send(ToolCommand::Start {
                call,
                tool: tool.to_owned(),
                args: args.clone(),
            })
            .map_err(|_| {
                self.stalled.store(true, Ordering::Relaxed);
                "the tool source is not responding".to_owned()
            })
    }

    fn poll(&mut self) -> Vec<ExternalResult> {
        let mut out = Vec::new();
        while out.len() < OUTPUT_QUEUE {
            match self.results.try_recv() {
                Ok(result) => out.push(result),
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
        fn reply(&mut self, _reply: AgentReply) {}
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
}
