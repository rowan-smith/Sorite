//! Development agent bridge (P4-034A, ADR 0112): an external agent
//! driven through this process's standard input and output.
//!
//! Built only with the `dev-agent-bridge` feature and used only with
//! `--agent-bridge`. The parent process (the development MCP adapter,
//! `tools/dev-mcp`) starts this instance on a disposable copy of a
//! fixture and owns both pipes: no listener, socket or discovery exists.
//! The bridge is one [`ExternalAgent`]; the host runs it on its own thread
//! and checks every request as the run's caller, exactly as for any other
//! external agent. Nothing here calls a tool, grants a permission or
//! approves anything.
//!
//! Framing: one line per message, `SORITE-BRIDGE/1 ` then a JSON object.
//! Lines without the prefix are ignored by the adapter (stray output),
//! and lines from the adapter longer than [`MAX_LINE`] are refused.

use std::io::{BufRead, Write};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

use ide_ai::interop::{AdapterInfo, AgentReply, AgentRequest, ExternalAgent, ExternalTool};
use serde_json::{Value, json};

/// Prefix of every bridge line.
pub const PREFIX: &str = "SORITE-BRIDGE/1 ";
/// Longest line taken from the adapter (16 KiB arguments plus framing).
pub const MAX_LINE: usize = 64 * 1024;
/// Messages from the adapter waiting for the owner thread.
pub const INBOX: usize = 64;
/// The external agent's adapter id.
pub const ADAPTER_ID: &str = "dogfood.bridge/external";
/// The marker the adapter writes into the disposable copy it opens; the
/// operator's `--bridge-share` and `--bridge-trust` apply only to a
/// folder that has it.
pub const FIXTURE_MARKER: &str = ".sorite-dogfood-fixture";

/// The most tool calls and minutes a development session may ask for
/// (P4-034B), whatever the command line says. Both are below what the
/// person's own budgets allow at most, and the minutes match the adapter's
/// longest session.
pub const MAX_CALLS: u32 = 120;
pub const MAX_MINUTES: u32 = 30;

/// What the operator asked for on the command line.
#[derive(Debug, Default, Clone, Copy)]
pub struct Options {
    /// Tool calls for this development session instead of the built-in
    /// agent's limit; `None` keeps that limit.
    pub calls: Option<u32>,
    /// Minutes for this development session, likewise.
    pub minutes: Option<u32>,
    /// Allow sharing the disposable fixture with agents.
    pub share: bool,
    /// Trust the disposable fixture (language servers, build scripts).
    pub trust: bool,
}

impl Options {
    /// Whether anything here applies only to a disposable copy.
    fn needs_disposable(&self) -> bool {
        self.share || self.trust || self.calls.is_some() || self.minutes.is_some()
    }

    /// The limits to register the external agent with. The person's
    /// budgets still cap them when the run starts, and every per-call
    /// limit stays as it is.
    fn limits(&self) -> Result<ide_ai::agent::AgentLimits, String> {
        let mut limits = ide_ai::agent::AgentLimits::default();
        if let Some(calls) = self.calls {
            if !(1..=MAX_CALLS).contains(&calls) {
                return Err(format!(
                    "a development session makes 1 to {MAX_CALLS} tool calls"
                ));
            }
            limits.max_tool_calls = calls;
        }
        if let Some(minutes) = self.minutes {
            if !(1..=MAX_MINUTES).contains(&minutes) {
                return Err(format!(
                    "a development session lasts 1 to {MAX_MINUTES} minutes"
                ));
            }
            limits.max_wall = std::time::Duration::from_secs(u64::from(minutes) * 60);
        }
        Ok(limits)
    }
}

#[derive(Debug)]
enum Inbound {
    Call { id: u64, tool: String, args: Value },
    Cancel { id: u64 },
    Refused(String),
    Closed,
}

/// Parse one line from the adapter.
fn parse(line: &str) -> Inbound {
    let Some(body) = line.strip_prefix(PREFIX) else {
        return Inbound::Refused("a bridge line starts with SORITE-BRIDGE/1".into());
    };
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Inbound::Refused("a bridge line holds one JSON object".into());
    };
    let id = value.get("id").and_then(Value::as_u64);
    match (value.get("t").and_then(Value::as_str), id) {
        (Some("call"), Some(id)) => {
            let tool = value.get("tool").and_then(Value::as_str);
            let args = value.get("args").cloned().unwrap_or_else(|| json!({}));
            match tool {
                Some(tool) => Inbound::Call {
                    id,
                    tool: tool.to_owned(),
                    args,
                },
                None => Inbound::Refused("a call names its tool".into()),
            }
        }
        (Some("cancel"), Some(id)) => Inbound::Cancel { id },
        _ => Inbound::Refused("unknown bridge message".into()),
    }
}

/// Read lines from `input` into the inbox until it closes. Blocks on a
/// full inbox (backpressure on the adapter); wakes the window after each
/// message.
fn read_lines(
    input: impl std::io::Read,
    inbox: SyncSender<Inbound>,
    wake: impl Fn() + Send + 'static,
) {
    let mut reader = std::io::BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        // Read at most MAX_LINE + 1 bytes of one line.
        let read =
            std::io::Read::take(&mut reader, MAX_LINE as u64 + 1).read_until(b'\n', &mut line);
        let message = match read {
            Ok(0) | Err(_) => Inbound::Closed,
            Ok(_) if line.len() > MAX_LINE && line.last() != Some(&b'\n') => {
                // Skip the rest of the oversized line.
                let mut rest = Vec::new();
                let _ = reader.read_until(b'\n', &mut rest);
                Inbound::Refused(format!("a bridge line is at most {MAX_LINE} bytes"))
            }
            Ok(_) => match std::str::from_utf8(&line) {
                Ok(text) => parse(text.trim_end_matches(['\r', '\n'])),
                Err(_) => Inbound::Refused("a bridge line is UTF-8".into()),
            },
        };
        let closed = matches!(message, Inbound::Closed);
        if inbox.send(message).is_err() || closed {
            wake();
            return;
        }
        wake();
    }
}

/// Write one bridge line to `out`.
fn send(out: &mut dyn Write, message: &Value) {
    let _ = writeln!(out, "{PREFIX}{message}");
    let _ = out.flush();
}

/// The bridge as an external agent: requests come from the adapter,
/// replies and the tool list go back to it.
pub struct BridgeAgent {
    inbox: Receiver<Inbound>,
    out: Box<dyn Write + Send>,
    /// The call in flight (one at a time).
    pending: Option<u64>,
    closed: bool,
}

impl BridgeAgent {
    /// A bridge over this process's standard input and output.
    pub fn over_stdio(wake: impl Fn() + Send + 'static) -> Result<Self, String> {
        Self::over(std::io::stdin(), Box::new(std::io::stdout()), wake)
    }

    /// A bridge over `input` and `out` (tests use pipes).
    pub fn over(
        input: impl std::io::Read + Send + 'static,
        out: Box<dyn Write + Send>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let (inbox, rx) = mpsc::sync_channel(INBOX);
        std::thread::Builder::new()
            .name("agent-bridge-reader".into())
            .spawn(move || read_lines(input, inbox, wake))
            .map_err(|e| format!("could not start the bridge reader: {e}"))?;
        Ok(Self {
            inbox: rx,
            out,
            pending: None,
            closed: false,
        })
    }

    fn refuse(&mut self, id: Option<u64>, why: &str) {
        send(
            &mut self.out,
            &json!({"t": "result", "id": id, "error": why}),
        );
    }
}

impl ExternalAgent for BridgeAgent {
    fn info(&self) -> AdapterInfo {
        AdapterInfo {
            id: ADAPTER_ID.into(),
            name: "Development agent bridge".into(),
        }
    }

    fn start(&mut self, _objective: &str) -> Result<(), String> {
        send(&mut self.out, &json!({"t": "hello", "version": 1}));
        Ok(())
    }

    fn next_request(&mut self) -> Option<AgentRequest> {
        loop {
            if self.closed {
                return None;
            }
            let message = match self.inbox.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Inbound::Closed,
            };
            match message {
                Inbound::Call { id, tool, args } => {
                    if self.pending.is_some() {
                        self.refuse(Some(id), "one call at a time");
                        continue;
                    }
                    self.pending = Some(id);
                    return Some(AgentRequest::ToolCall { id, tool, args });
                }
                Inbound::Cancel { id } => return Some(AgentRequest::Cancel { id }),
                Inbound::Refused(why) => self.refuse(None, &why),
                Inbound::Closed => {
                    self.closed = true;
                    return Some(AgentRequest::Finish {
                        summary: "the external agent disconnected".into(),
                    });
                }
            }
        }
    }

    fn reply(&mut self, reply: AgentReply) {
        match reply {
            AgentReply::ToolResult { id, output } => {
                if self.pending == Some(id) {
                    self.pending = None;
                }
                let message = match output {
                    Ok(text) => json!({"t": "result", "id": id, "ok": text}),
                    Err(why) => json!({"t": "result", "id": id, "error": why}),
                };
                send(&mut self.out, &message);
            }
            AgentReply::Proposed { id, outcome } => {
                let message = match outcome {
                    Ok(proposal) => json!({"t": "proposed", "id": id, "proposal": proposal}),
                    Err(why) => json!({"t": "proposed", "id": id, "error": why}),
                };
                send(&mut self.out, &message);
            }
        }
    }

    fn offer_tools(&mut self, tools: Vec<ExternalTool>) {
        let tools: Vec<Value> = tools
            .into_iter()
            .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.input_schema}))
            .collect();
        send(&mut self.out, &json!({"t": "tools", "tools": tools}));
    }

    fn cancel(&mut self) {
        self.pending = None;
        send(&mut self.out, &json!({"t": "ended"}));
    }
}

/// Where the bridge is in this window's life.
#[derive(Debug)]
pub enum Bridge {
    /// Waiting for the workspace to open.
    Pending(Options),
    /// Its external run.
    Running(ide_core::ai::run::RunId),
    /// The run ended; the window closes.
    Done,
}

impl super::SoriteApp {
    /// One frame of the bridge: start its run once the fixture is open,
    /// close the window once the run ended (the instance is disposable).
    pub(super) fn bridge_frame(&mut self, ctx: &eframe::egui::Context) {
        let Some(state) = self.bridge.take() else {
            return;
        };
        self.bridge = Some(match state {
            Bridge::Pending(options) => {
                if self.ide.workspace().is_none() {
                    Bridge::Pending(options)
                } else {
                    match self.start_bridge(options, ctx) {
                        Ok(run) => Bridge::Running(run),
                        Err(err) => {
                            log::error!("agent bridge: {err}");
                            // The adapter relays why to its client.
                            send(
                                &mut std::io::stdout(),
                                &json!({"t": "refused", "error": err}),
                            );
                            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                            Bridge::Done
                        }
                    }
                }
            }
            Bridge::Running(run) => {
                let live = self
                    .ide
                    .ai()
                    .external_runs(&self.ide)
                    .iter()
                    .any(|r| r.run == run);
                if live {
                    Bridge::Running(run)
                } else {
                    // Tell the adapter why, so its client sees the reason.
                    let why = self
                        .ide
                        .ai()
                        .runs()
                        .get(run)
                        .and_then(|r| r.reason.clone())
                        .unwrap_or_else(|| "the run ended".to_owned());
                    send(&mut std::io::stdout(), &json!({"t": "ended", "why": why}));
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                    Bridge::Done
                }
            }
            Bridge::Done => Bridge::Done,
        });
    }

    fn start_bridge(
        &mut self,
        options: Options,
        ctx: &eframe::egui::Context,
    ) -> Result<ide_core::ai::run::RunId, String> {
        let root = self
            .ide
            .workspace()
            .map(|w| w.root().to_path_buf())
            .ok_or("no folder is open")?;
        let marker = root.join(FIXTURE_MARKER);
        let disposable = marker.is_file() && !marker.is_symlink();
        if options.needs_disposable() && !disposable {
            return Err(format!(
                "the --bridge options apply only to a disposable copy (no {FIXTURE_MARKER} in {})",
                root.display()
            ));
        }
        let limits = options.limits()?;
        // The operator's own choices for this disposable copy, made on the
        // command line before any agent connects (never by the agent).
        if options.trust {
            self.ide
                .set_workspace_trust(true)
                .map_err(|e| e.to_string())?;
        }
        if options.share {
            self.ide
                .set_workspace_sharing(true)
                .map_err(|e| e.to_string())?;
        }
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let agent = BridgeAgent::over_stdio(wake)?;
        let run = self.ide.with_ai(|ai, ide| {
            let id = ai.register_external_agent_with(
                Box::new(agent),
                "External agent (development bridge)",
                limits,
            )?;
            ai.start_external_agent(ide, &id, "External agent through the development bridge")
        })?;
        self.run_ai_workbench_command("sorite.ai.showAgents");
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn session_limits_have_a_ceiling_and_default_to_the_built_in_agents() {
        let default = ide_ai::agent::AgentLimits::default();
        assert_eq!(Options::default().limits().unwrap(), default);
        assert!(!Options::default().needs_disposable());
        let asked = Options {
            calls: Some(MAX_CALLS),
            minutes: Some(MAX_MINUTES),
            ..Options::default()
        };
        assert!(asked.needs_disposable());
        let limits = asked.limits().unwrap();
        assert_eq!(limits.max_tool_calls, MAX_CALLS);
        assert_eq!(limits.max_wall.as_secs(), u64::from(MAX_MINUTES) * 60);
        // Nothing else grows with them.
        assert_eq!(
            ide_ai::agent::AgentLimits {
                max_tool_calls: default.max_tool_calls,
                max_wall: default.max_wall,
                ..limits
            },
            default
        );
        for (calls, minutes) in [
            (Some(0), None),
            (Some(MAX_CALLS + 1), None),
            (None, Some(0)),
            (None, Some(MAX_MINUTES + 1)),
        ] {
            let refused = Options {
                calls,
                minutes,
                ..Options::default()
            };
            assert!(refused.limits().is_err(), "{refused:?}");
        }
    }

    #[derive(Clone, Default)]
    struct Out(Arc<Mutex<Vec<u8>>>);
    impl Write for Out {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Out {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l.strip_prefix(PREFIX).unwrap()).unwrap())
                .collect()
        }
    }

    fn bridge(input: &str) -> (BridgeAgent, Out) {
        let out = Out::default();
        let agent = BridgeAgent::over(
            std::io::Cursor::new(input.as_bytes().to_vec()),
            Box::new(out.clone()),
            || {},
        )
        .unwrap();
        (agent, out)
    }

    fn drain(agent: &mut BridgeAgent) -> Vec<AgentRequest> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut got = Vec::new();
        while std::time::Instant::now() < deadline {
            match agent.next_request() {
                Some(r) => {
                    let finished = matches!(r, AgentRequest::Finish { .. });
                    got.push(r);
                    if finished {
                        break;
                    }
                }
                None => std::thread::yield_now(),
            }
        }
        got
    }

    #[test]
    fn calls_one_at_a_time_refusals_and_disconnect() {
        let input = format!(
            "{PREFIX}{{\"t\":\"call\",\"id\":1,\"tool\":\"sorite__list_files__v1\",\"args\":{{}}}}\n\
             {PREFIX}{{\"t\":\"call\",\"id\":2,\"tool\":\"x\"}}\n\
             not a bridge line\n\
             {PREFIX}{{\"t\":\"approve\",\"id\":3}}\n\
             {PREFIX}{{\"t\":\"cancel\",\"id\":1}}\n"
        );
        let (mut agent, out) = bridge(&input);
        let got = drain(&mut agent);
        assert!(
            matches!(&got[0], AgentRequest::ToolCall { id: 1, tool, .. } if tool == "sorite__list_files__v1")
        );
        assert!(matches!(got[1], AgentRequest::Cancel { id: 1 }));
        assert!(
            matches!(&got[2], AgentRequest::Finish { summary } if summary.contains("disconnected"))
        );
        let lines = out.lines();
        let errors: Vec<&str> = lines.iter().filter_map(|l| l["error"].as_str()).collect();
        assert_eq!(
            errors,
            [
                "one call at a time",
                "a bridge line starts with SORITE-BRIDGE/1",
                "unknown bridge message"
            ]
        );
        assert_eq!(lines[0]["id"], 2);
    }

    #[test]
    fn oversized_lines_are_refused_and_reading_goes_on() {
        let big = "x".repeat(MAX_LINE + 10);
        let input = format!(
            "{PREFIX}{big}\n{PREFIX}{{\"t\":\"call\",\"id\":7,\"tool\":\"t\",\"args\":{{}}}}\n"
        );
        let (mut agent, out) = bridge(&input);
        let got = drain(&mut agent);
        assert!(
            matches!(got[0], AgentRequest::ToolCall { id: 7, .. }),
            "{got:?}"
        );
        assert!(
            out.lines()[0]["error"]
                .as_str()
                .unwrap()
                .contains("at most")
        );
    }

    #[test]
    fn results_and_the_tool_list_go_back_framed() {
        let (mut agent, out) = bridge("");
        agent.start("x").unwrap();
        agent.offer_tools(vec![ExternalTool {
            name: "sorite__list_files__v1".into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
        }]);
        agent.reply(AgentReply::ToolResult {
            id: 4,
            output: Ok("files".into()),
        });
        agent.cancel();
        let lines = out.lines();
        assert_eq!(lines[0]["t"], "hello");
        assert_eq!(lines[1]["tools"][0]["name"], "sorite__list_files__v1");
        assert_eq!(lines[2]["ok"], "files");
        assert_eq!(lines[3]["t"], "ended");
    }
}
