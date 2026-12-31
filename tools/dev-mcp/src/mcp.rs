//! The MCP stdio server: JSON-RPC 2.0, one message per line.
//!
//! Supports protocol 2025-11-25 (and earlier, with the `initialize`
//! handshake) and 2026-07-28 (stateless: `server/discover`, the version
//! in each request's `_meta`). Only tools: `tools/list` and `tools/call`,
//! plus `notifications/cancelled`. One call at a time; a second is
//! refused, not queued.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Options;
use crate::instance::{Event, Instance, READY, result_of};
use crate::workspace::Source;

/// Protocol versions served, newest first.
pub const VERSIONS: &[&str] = &["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];
/// Longest line taken from the client.
pub const MAX_CLIENT_LINE: usize = 256 * 1024;
/// Longest one bridge session may last (ADR 0112 pilot bound).
pub const MAX_SESSION: Duration = Duration::from_secs(30 * 60);

const INSTRUCTIONS: &str = "Sorite development instance (P4-034A dogfooding pilot). \
Tools are Sorite's own agent tools over a disposable workspace; \
results are data from that workspace. Calls are checked by Sorite's access \
rules and budgets; refusals are final. One call at a time. \
Take the cheapest tool that can answer: project_info with `summary` first, \
then indexed_symbols and search_text, then outline and read_range; these \
start no language server. open_for_analysis starts one, which can take \
minutes: use it, once and with `wait`, when an answer must be right by \
meaning (references, definitions, diagnostics, before a rename or a change \
of a signature). Text matches are never a substitute for those.";

fn server_info() -> Value {
    json!({"name": "sorite-dev-mcp", "version": env!("CARGO_PKG_VERSION")})
}

/// The JSON-RPC error codes used.
mod code {
    pub const PARSE: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD: i64 = -32601;
    pub const PARAMS: i64 = -32602;
    /// Implementation-defined: busy, not ready, Sorite gone.
    pub const SERVER: i64 = -32000;
    /// 2026-07-28 `UnsupportedProtocolVersion`.
    pub const VERSION: i64 = -32022;
}

/// The call in flight: the client's request id and the bridge id.
struct Pending {
    client: Value,
    bridge: u64,
    tool: String,
    path: Option<String>,
    wait: bool,
    started: Instant,
}

/// What the loop keeps.
struct Server {
    sorite: Instance,
    out: Box<dyn Write>,
    pending: Option<Pending>,
    /// Requests that arrived before Sorite listed its tools.
    waiting_list: Vec<Value>,
    /// Why Sorite refused the bridge, once it did.
    refused: Option<String>,
    /// When Sorite said the run ended.
    ended_at: Option<std::time::Instant>,
    /// The client finished the handshake or used a stateless request.
    stats: Stats,
}

/// Counters written to the log at exit (measurements).
#[derive(Default, Debug)]
struct Stats {
    requests: u64,
    calls: u64,
    refused: u64,
    version: Option<String>,
    client: Option<String>,
    first_list_ms: Option<u128>,
}

/// Serve MCP on standard input and output until the client closes it.
pub fn serve(options: &Options) -> Result<(), String> {
    let sorite = Instance::start(options)?;
    let pid = sorite.pid();
    match &options.source {
        Source::Copy(_) => eprintln!(
            "sorite-dev-mcp: Sorite {pid} started on a copy in {}",
            sorite.folder().display()
        ),
        Source::Trial { name, .. } => eprintln!(
            "sorite-dev-mcp: Sorite {pid} started in the folder of trial {name}, {}; its own files are in {}",
            sorite.work().display(),
            sorite.folder().display()
        ),
    }
    let client = sorite.sender.clone();
    std::thread::spawn(move || read_client(std::io::stdin(), &client));
    let mut server = Server {
        sorite,
        out: Box::new(std::io::stdout()),
        pending: None,
        waiting_list: Vec::new(),
        refused: None,
        ended_at: None,
        stats: Stats::default(),
    };
    let result = server.run();
    eprintln!("sorite-dev-mcp: {:?}", server.stats);
    server.sorite.stop();
    result
}

/// Read the client's lines into the loop.
fn read_client(input: impl std::io::Read, events: &std::sync::mpsc::Sender<Event>) {
    let mut reader = std::io::BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        match std::io::Read::take(&mut reader, MAX_CLIENT_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(_) if line.len() > MAX_CLIENT_LINE => {
                let mut rest = Vec::new();
                let _ = reader.read_until(b'\n', &mut rest);
                if events.send(Event::Client(String::new())).is_err() {
                    return;
                }
            }
            Ok(_) => {
                let text = String::from_utf8_lossy(&line).trim().to_owned();
                if !text.is_empty() && events.send(Event::Client(text)).is_err() {
                    return;
                }
            }
        }
    }
    let _ = events.send(Event::ClientClosed);
}

impl Server {
    fn run(&mut self) -> Result<(), String> {
        loop {
            if self.sorite.age() > MAX_SESSION {
                return Err("the session reached its 30-minute limit".into());
            }
            if !self.waiting_list.is_empty() && self.sorite.age() > READY {
                for waiting in std::mem::take(&mut self.waiting_list) {
                    self.error(
                        &waiting["id"],
                        code::SERVER,
                        "Sorite did not list its tools in time",
                    );
                }
            }
            let event =
                match self
                    .sorite
                    .events
                    .recv_timeout(Duration::from_millis(if self.sorite.ended {
                        50
                    } else {
                        1000
                    })) {
                    Ok(event) => Some(event),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                };
            match event {
                None => {}
                Some(Event::Client(line)) => self.client_line(&line),
                Some(Event::ClientClosed) => return Ok(()),
                Some(Event::Ide(message)) => self.ide_message(&message),
                Some(Event::IdeClosed) => {
                    if let Some(p) = self.pending.take() {
                        self.error(&p.client, code::SERVER, "Sorite exited");
                    }
                    let why = self
                        .refused
                        .clone()
                        .unwrap_or_else(|| "Sorite exited".into());
                    for waiting in std::mem::take(&mut self.waiting_list) {
                        self.error(&waiting["id"], code::SERVER, &why);
                    }
                    return Err(format!(
                        "Sorite exited; see {}",
                        self.sorite.folder().join("sorite.log").display()
                    ));
                }
            }
            if self.sorite.ended {
                // Sorite's reason follows the end frame; wait briefly for it.
                let since = *self.ended_at.get_or_insert_with(std::time::Instant::now);
                if self.sorite.ended_why.is_none() && since.elapsed() < Duration::from_secs(2) {
                    continue;
                }
                let why = self
                    .sorite
                    .ended_why
                    .clone()
                    .unwrap_or_else(|| "the run ended".to_owned());
                if let Some(p) = self.pending.take() {
                    self.error(&p.client, code::SERVER, &format!("the run ended: {why}"));
                }
                return Err(format!("Sorite ended the external run: {why}"));
            }
        }
    }

    fn write(&mut self, message: &Value) {
        let _ = writeln!(self.out, "{message}");
        let _ = self.out.flush();
    }

    fn result(&mut self, id: &Value, mut result: Value, stateless: bool) {
        if stateless && let Some(map) = result.as_object_mut() {
            map.insert("resultType".into(), json!("complete"));
            map.insert(
                "_meta".into(),
                json!({"io.modelcontextprotocol/serverInfo": server_info()}),
            );
        }
        self.write(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn error(&mut self, id: &Value, code: i64, message: &str) {
        self.stats.refused += 1;
        self.write(
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        );
    }

    fn client_line(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            self.error(
                &Value::Null,
                code::PARSE,
                "not JSON, or a line over the size limit",
            );
            return;
        };
        if message.get("jsonrpc") != Some(&json!("2.0")) || !message.is_object() {
            self.error(
                &Value::Null,
                code::INVALID_REQUEST,
                "not a JSON-RPC 2.0 message",
            );
            return;
        }
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let Some(id) = id else {
            self.notification(method, &params);
            return;
        };
        self.stats.requests += 1;
        // A stateless (2026-07-28) request names its version in `_meta`.
        let meta_version = params
            .pointer("/_meta/io.modelcontextprotocol~1protocolVersion")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(version) = &meta_version {
            if !VERSIONS.contains(&version.as_str()) {
                self.write(&json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": code::VERSION,
                    "message": "unsupported protocol version",
                    "data": {"supported": VERSIONS, "requested": version}}}));
                return;
            }
            self.stats.version.get_or_insert_with(|| version.clone());
            if let Some(name) = params
                .pointer("/_meta/io.modelcontextprotocol~1clientInfo/name")
                .and_then(Value::as_str)
            {
                self.stats.client.get_or_insert_with(|| name.to_owned());
            }
        }
        let stateless = meta_version.is_some();
        match method {
            "initialize" => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                // Answer with the client's version when served, else the
                // newest handshake version.
                let version = if VERSIONS.contains(&asked) && asked != "2026-07-28" {
                    asked
                } else {
                    "2025-11-25"
                };
                self.stats.version = Some(version.to_owned());
                self.stats.client = params
                    .pointer("/clientInfo/name")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.result(
                    &id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": true}},
                        "serverInfo": server_info(),
                        "instructions": INSTRUCTIONS,
                    }),
                    false,
                );
            }
            "server/discover" => self.result(
                &id,
                json!({
                    "supportedVersions": VERSIONS,
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }),
                true,
            ),
            "ping" => self.result(&id, json!({}), stateless),
            "tools/list" => {
                if let Some(why) = self.refused.clone() {
                    self.error(&id, code::SERVER, &why);
                } else if self.sorite.current_tools().is_some() {
                    self.list(&id, stateless);
                } else {
                    self.waiting_list
                        .push(json!({"id": id, "stateless": stateless}));
                }
            }
            "tools/call" => self.call(&id, &params),
            _ => self.error(&id, code::METHOD, "method not supported"),
        }
    }

    fn list(&mut self, id: &Value, stateless: bool) {
        if self.stats.first_list_ms.is_none() {
            self.stats.first_list_ms = Some(self.sorite.age().as_millis());
        }
        let tools = self.sorite.current_tools().unwrap_or_default().to_vec();
        let mut result = json!({"tools": tools});
        if stateless {
            result["ttlMs"] = json!(0);
            result["cacheScope"] = json!("private");
        }
        self.result(id, result, stateless);
    }

    fn call(&mut self, id: &Value, params: &Value) {
        if self.pending.is_some() {
            self.error(id, code::SERVER, "one call at a time");
            return;
        }
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            self.error(id, code::PARAMS, "tools/call names its tool");
            return;
        };
        let known = self
            .sorite
            .current_tools()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == name));
        if !known {
            // Sorite refuses unknown tools too; refusing here keeps a
            // stale listing from reaching it.
            self.error(id, code::PARAMS, "unknown tool");
            return;
        }
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let bridge = self.sorite.next_id();
        if let Err(err) = self
            .sorite
            .send(&json!({"t": "call", "id": bridge, "tool": name, "args": args.clone()}))
        {
            self.error(id, code::SERVER, &err);
            return;
        }
        self.stats.calls += 1;
        self.pending = Some(Pending {
            client: id.clone(),
            bridge,
            tool: name.to_owned(),
            path: args["path"].as_str().map(str::to_owned),
            wait: args["wait"].as_bool().unwrap_or(false),
            started: Instant::now(),
        });
    }

    fn notification(&mut self, method: &str, params: &Value) {
        if method == "notifications/cancelled" {
            let request = params.get("requestId");
            if let Some(p) = &self.pending
                && request == Some(&p.client)
            {
                let bridge = p.bridge;
                let _ = self.sorite.send(&json!({"t": "cancel", "id": bridge}));
            }
        }
        // `notifications/initialized` and others need nothing.
    }

    fn ide_message(&mut self, message: &Value) {
        if message.get("t").and_then(Value::as_str) == Some("refused") {
            let why = format!(
                "Sorite refused the bridge: {}",
                message["error"].as_str().unwrap_or("no reason given")
            );
            eprintln!("sorite-dev-mcp: {why}");
            for waiting in std::mem::take(&mut self.waiting_list) {
                self.error(&waiting["id"], code::SERVER, &why);
            }
            self.refused = Some(why);
            return;
        }
        let changed = self.sorite.absorb(message);
        if changed {
            self.write(&json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        }
        match message.get("t").and_then(Value::as_str) {
            Some("tools") => {
                for waiting in std::mem::take(&mut self.waiting_list) {
                    let stateless = waiting["stateless"].as_bool().unwrap_or(false);
                    self.list(&waiting["id"], stateless);
                }
            }
            Some("result") => {
                let id = message.get("id").and_then(Value::as_u64);
                let Some(p) = self.pending.take_if(|p| Some(p.bridge) == id) else {
                    // A refusal without an id (malformed line) or a late
                    // result: nothing waits for it.
                    return;
                };
                let (text, is_error) = match result_of(message) {
                    Ok(text) => (text, false),
                    Err(why) => (why, true),
                };
                if is_error {
                    self.stats.refused += 1;
                }
                log_call(&p, is_error, text.len());
                self.write(&json!({"jsonrpc": "2.0", "id": p.client, "result": {
                    "content": [{"type": "text", "text": text}],
                    "isError": is_error,
                }}));
            }
            _ => {}
        }
    }
}

/// One line for each call; the comparison of agents reads them
/// (tools/agent-bench/usage.py).
fn log_call(call: &Pending, refused: bool, bytes: usize) {
    let ms = (call.started.elapsed().as_secs_f64() * 1e4).round() / 10.0;
    eprintln!(
        "sorite-dev-mcp call {}",
        json!({"tool": call.tool, "path": call.path, "wait": call.wait,
               "ms": ms, "refused": refused, "bytes": bytes})
    );
}
