//! Deterministic debug adapter for tests. Never shipped.
//!
//! It "runs" the launch argument `program` (a text file) line by line:
//! - breakpoints on non-empty lines that exist are verified, others are
//!   not (with a message);
//! - `configurationDone` and `continue` run to the next breakpoint after
//!   the current line (`stopped`, reason `breakpoint`), or to the end
//!   (`exited` 0, `terminated`); a line containing `raise` stops with
//!   reason `exception`;
//! - `next`, `stepIn` and `stepOut` move one line (`stopped`, `step`);
//! - `pause` stops at once;
//! - one thread; `stackTrace` reports the current line plus
//!   `--frames <n>` (default 3) more frames, paged by `startFrame`/`levels`;
//! - scopes `Locals` (100) and `Globals` (200, expensive); variables 100:
//!   `line`, `obj` (101, `--children <n>` children, default 3) and `getter`
//!   (lazy); 200: `G`;
//! - `evaluate`: `line` gives the current line, `boom` fails, anything
//!   else echoes `value of <expr>`; every evaluation is appended to the
//!   `--record` file as `EVAL <expr>`.
//!
//! The `initialized` event is sent before the `launch` response (events
//! before responses), and `stopped` before a step's response.
//!
//! Misbehaviour flags: `--fail-launch`, `--malformed-after-init`,
//! `--oversized-after-init`, `--truncate-after-init`, `--truncate-at-exit`
//! (the output stops partway through a message), `--stays` (the end of the
//! program ends nothing, as a page in a browser), `--reverse-requests`, `--crash-on-continue`,
//! `--duplicate-responses`, `--ignore-disconnect`, `--no-terminate`,
//! `--delay <command>=<ms>` (repeatable), `--spawn-child <pid-file>`,
//! `--record <file>` (every received message, one JSON per line), `--note
//! <text>` (a variable `note` with that value among the locals).
//!
//! Breakpoints (019): a source breakpoint's `condition` is `true`,
//! `false` or `line == N`; `hitCondition` N stops from the Nth hit;
//! `logMessage` is written as `console` output (`{line}` becomes the line's
//! text) instead of stopping. A line `again N` jumps back to line 1 the
//! first N times it runs, so a line can be hit more than once. Function
//! breakpoints stop at a line `fn <name>`. `dataBreakpointInfo` offers
//! `obj` (write only) and refuses anything else; a data breakpoint on it
//! stops at the next line that contains `obj =`. A `raise` line stops only
//! while some exception filter is on (the defaults until set). `--basic`
//! advertises none of these breakpoint kinds.
//!
//! `attach` is answered like `launch`, with `program` optional (the
//! "process" is the program, if given). `--echo-launch` makes `launch` and
//! `attach` report what they were given as `stdout` output: `REQUEST
//! launch|attach`, `ARGS <args joined by spaces>`, `CWD <cwd>`,
//! `PROCESS <processId>` and one `ENV <name>=<value>` per variable of an
//! `env` object (sorted).
//!
//! Inspection (019): `--threads` adds thread 2 `worker`, whose stack is
//! `worker` (the program, line 1), an async boundary (`presentationHint`
//! `label`) and `spawn` in `gen.js` (served by reference 7, line 2); with
//! `--blocked`, `worker(int)` waits for a mutex instead.
//! `--first-threads` answers the first `threads` with thread 1 only, the
//! list from before the program ran (as lldb-dap does since LLVM 21).
//! `evaluate` with context `repl` answers like a watch, and `obj` has
//! children (reference 101). `loadedSources` lists the program and
//! `gen.js` (reference 7); a line containing `load` sends a `loadedSource`
//! event for `late.js` (reference 8). `--orders <n>` adds a local `orders`
//! (reference 110) of n elements, each with an `id` and a `total`
//! (references from 1000), and records what lists them as `LIST
//! <reference>`. `source` serves references 7 and 8
//! and refuses others. `--basic` advertises no loaded sources.
//!
//! Native (019): `--native` adds a `Registers` scope (300: `rip`), a
//! memory reference `0x2000` on `obj` and an instruction pointer
//! `0x1000` on the top frame, and advertises `readMemory` (memory
//! `0x2000`..`0x2040` holds bytes 0..64, the rest is unreadable; other
//! references fail), `disassemble` (two `nop` per program line, the source
//! written only on the first) and stepping by instruction (recorded as
//! `STEP <command> <granularity>`). `--overread` answers a memory read with
//! more bytes than asked for.
//!
//! Server (019): `--server` listens on a loopback port, prints
//! `Debug server listening at 127.0.0.1:<port>` (after `--announce-after
//! <ms>`, or never with `--never-announce`) and serves each connection as
//! one session. With `--child`, a session's `configurationDone` asks the
//! client for a child session (`startDebugging`, configuration with
//! `__pendingTargetId`) instead of running; the child runs the program
//! (`--child-config <json>` sends that configuration instead). `--bind
//! <host>` listens elsewhere than `127.0.0.1`; `--token <t>` serves only a
//! connection that first sends `AUTH <t>` and a newline.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufReader, Write};
use std::time::Duration;

/// Children a server session asked for: pending target id -> program.
static PENDING: std::sync::LazyLock<std::sync::Mutex<HashMap<String, String>>> =
    std::sync::LazyLock::new(Default::default);

use ide_debug::protocol::{Message, frame};
use ide_process::framing::{FrameLimits, read_frame};
use serde_json::{Value, json};

struct Adapter {
    out: Box<dyn Write + Send>,
    /// Launched for a `startDebugging` request of another connection.
    is_child: bool,
    seq: i64,
    record: Option<String>,
    duplicate: bool,
    truncate_at_exit: bool,
    /// What is debugged stays open at its end, as a browser does.
    stays: bool,
    program: Vec<String>,
    program_path: String,
    breakpoints: BTreeMap<String, Vec<Value>>,
    hits: HashMap<(String, u32), u32>,
    functions: Vec<String>,
    data: Vec<String>,
    filters: Option<Vec<String>>,
    again: HashMap<u32, u32>,
    line: u32,
    extra_frames: usize,
    children: usize,
    threads: bool,
    /// The next `threads` is answered as before the program ran.
    first_threads: bool,
    native: bool,
}

impl Adapter {
    fn write(&mut self, message: &Message) {
        let bytes = frame(message);
        let _ = self.out.write_all(&bytes);
        let _ = self.out.flush();
    }

    fn next_seq(&mut self) -> i64 {
        self.seq += 1;
        self.seq
    }

    fn event(&mut self, event: &str, body: Value) {
        let seq = self.next_seq();
        self.write(&Message::Event {
            seq,
            event: event.into(),
            body,
        });
    }

    fn respond(&mut self, request_seq: i64, command: &str, result: Result<Value, String>) {
        let seq = self.next_seq();
        let (success, message, body) = match result {
            Ok(body) => (true, None, body),
            Err(message) => (false, Some(message), Value::Null),
        };
        let response = Message::Response {
            seq,
            request_seq,
            success,
            command: command.into(),
            message,
            body,
        };
        self.write(&response);
        if self.duplicate {
            self.write(&response);
        }
    }

    fn note(&self, text: &str) {
        if let Some(path) = &self.record {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("record file");
            // One write per line: connections of a server record at the
            // same time, and separate writes could splice their lines.
            let _ = file.write_all(format!("{text}\n").as_bytes());
        }
    }

    fn line_text(&self, line: u32) -> Option<&str> {
        self.program
            .get((line as usize).checked_sub(1)?)
            .map(String::as_str)
    }

    /// Run from after the current line to the next breakpoint or the end.
    fn run(&mut self) {
        let breakpoints = self
            .breakpoints
            .get(&self.program_path)
            .cloned()
            .unwrap_or_default();
        let mut line = self.line + 1;
        while line <= self.program.len() as u32 {
            let text = self.line_text(line).unwrap_or_default().to_owned();
            let stop = |adapter: &mut Adapter, reason: &str| {
                adapter.line = line;
                adapter.event(
                    "stopped",
                    json!({ "reason": reason, "threadId": 1, "allThreadsStopped": true }),
                );
            };
            if text.contains("load") {
                self.event(
                    "loadedSource",
                    json!({ "reason": "new", "source": { "name": "late.js", "sourceReference": 8 } }),
                );
            }
            if text.contains("raise") && self.filters.as_ref().is_none_or(|f| !f.is_empty()) {
                self.line = line;
                self.event(
                    "stopped",
                    json!({ "reason": "exception", "threadId": 1, "text": "ValueError: bad" }),
                );
                return;
            }
            if let Some(name) = text.trim_start().strip_prefix("fn ")
                && self.functions.iter().any(|f| f == name.trim())
            {
                return stop(self, "function breakpoint");
            }
            if self.data.iter().any(|d| text.contains(&format!("{d} ="))) {
                return stop(self, "data breakpoint");
            }
            if let Some(b) = breakpoints
                .iter()
                .find(|b| b["line"].as_u64() == Some(line as u64))
            {
                let key = (self.program_path.clone(), line);
                let hits = {
                    let h = self.hits.entry(key).or_insert(0);
                    *h += 1;
                    *h
                };
                let condition = match b["condition"].as_str() {
                    None | Some("true") => true,
                    Some("false") => false,
                    Some(c) => c
                        .strip_prefix("line == ")
                        .and_then(|n| n.trim().parse::<u32>().ok())
                        .is_some_and(|n| n == line),
                };
                let counted = b["hitCondition"]
                    .as_str()
                    .and_then(|n| n.trim().parse::<u32>().ok())
                    .is_none_or(|n| hits >= n);
                if condition && counted {
                    if let Some(message) = b["logMessage"].as_str() {
                        let message = message.replace("{line}", &text);
                        self.event(
                            "output",
                            json!({
                                "category": "console",
                                "output": format!("{message}\n"),
                                "source": { "path": self.program_path },
                                "line": line,
                            }),
                        );
                    } else {
                        return stop(self, "breakpoint");
                    }
                }
            }
            // `flood N`: N output events of 256 bytes, as a program that
            // prints in a tight loop (AG-011 flooding adapter).
            if let Some(n) = text
                .trim()
                .strip_prefix("flood ")
                .and_then(|n| n.parse::<u32>().ok())
            {
                let chunk = "x".repeat(255);
                for i in 0..n {
                    self.event(
                        "output",
                        json!({ "category": "stdout", "output": format!("{:08} {}\n", i, &chunk[9..]) }),
                    );
                }
            }
            if let Some(n) = text
                .trim()
                .strip_prefix("again ")
                .and_then(|n| n.parse::<u32>().ok())
            {
                let done = self.again.entry(line).or_insert(0);
                if *done < n {
                    *done += 1;
                    line = 1;
                    continue;
                }
            }
            line += 1;
        }
        if self.stays {
            return;
        }
        self.event(
            "output",
            json!({ "category": "stdout", "output": "done\n" }),
        );
        self.event("exited", json!({ "exitCode": 0 }));
        if self.truncate_at_exit {
            // Die partway through a message, as lldb-dap sometimes does
            // while tearing down.
            let _ = self.out.write_all(b"Content-Length: 40\r\n\r\n{\"seq\":");
            let _ = self.out.flush();
            std::process::exit(0);
        }
        self.event("terminated", json!({}));
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    if flag("--sleeper") {
        std::thread::sleep(Duration::from_secs(3600));
        return;
    }
    if let Some(pid_file) = value("--spawn-child") {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--sleeper")
            .spawn()
            .expect("spawn child");
        std::fs::write(pid_file, child.id().to_string()).unwrap();
        // Left running on purpose: the test checks the tree is killed.
        std::mem::forget(child);
    }
    if flag("--server") {
        let host = value("--bind").unwrap_or_else(|| "127.0.0.1".into());
        let listener = std::net::TcpListener::bind((host.as_str(), 0)).expect("bind");
        let port = listener.local_addr().unwrap().port();
        if let Some(delay) = value("--announce-after") {
            std::thread::sleep(Duration::from_millis(delay.parse().unwrap_or(0)));
        }
        if !flag("--never-announce") {
            println!("starting up");
            println!("Debug server listening at 127.0.0.1:{port}");
        }
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let args = args.clone();
            let token = value("--token");
            std::thread::spawn(move || {
                let mut input = stream.try_clone().expect("clone stream");
                // As java-debug after 0.53.1: the client proves it is the
                // one that started the session before anything else.
                if let Some(token) = token {
                    let expected = format!("AUTH {token}\n");
                    let mut got = vec![0u8; expected.len()];
                    if io::Read::read_exact(&mut input, &mut got).is_err()
                        || got != expected.as_bytes()
                    {
                        return;
                    }
                }
                serve(&args, Box::new(input), Box::new(stream));
            });
        }
        return;
    }
    serve(&args, Box::new(io::stdin()), Box::new(io::stdout()));
}

fn serve(args: &[String], input: Box<dyn io::Read + Send>, out: Box<dyn Write + Send>) {
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let delays: HashMap<String, Duration> = args
        .windows(2)
        .filter(|w| w[0] == "--delay")
        .filter_map(|w| {
            let (command, ms) = w[1].split_once('=')?;
            Some((command.to_owned(), Duration::from_millis(ms.parse().ok()?)))
        })
        .collect();
    let mut adapter = Adapter {
        out,
        is_child: false,
        seq: 0,
        record: value("--record"),
        duplicate: flag("--duplicate-responses"),
        truncate_at_exit: flag("--truncate-at-exit"),
        stays: flag("--stays"),
        program: Vec::new(),
        program_path: String::new(),
        breakpoints: BTreeMap::new(),
        hits: HashMap::new(),
        functions: Vec::new(),
        data: Vec::new(),
        filters: None,
        again: HashMap::new(),
        line: 0,
        extra_frames: value("--frames").and_then(|n| n.parse().ok()).unwrap_or(3),
        children: value("--children")
            .and_then(|n| n.parse().ok())
            .unwrap_or(3),
        threads: flag("--threads"),
        first_threads: flag("--first-threads"),
        native: flag("--native"),
    };
    let mut reader = BufReader::new(input);
    let limits = FrameLimits::default();
    while let Ok(Some(bytes)) = read_frame(&mut reader, &limits) {
        let Ok(message) = Message::parse(&bytes) else {
            std::process::exit(4);
        };
        if let Some(path) = &adapter.record {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("record file");
            let line = format!("{}\n", String::from_utf8_lossy(&bytes));
            let _ = file.write_all(line.as_bytes());
        }
        let (seq, command, arguments) = match message {
            Message::Request {
                seq,
                command,
                arguments,
            } => (seq, command, arguments),
            Message::Response {
                command, success, ..
            } => {
                adapter.note(&format!("ANSWER {command} {success}"));
                continue;
            }
            Message::Event { .. } => continue,
        };
        if let Some(delay) = delays.get(&command) {
            std::thread::sleep(*delay);
        }
        match command.as_str() {
            "initialize" => {
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({
                        "supportsConfigurationDoneRequest": true,
                        "supportsTerminateRequest": !flag("--no-terminate"),
                        "supportsExceptionInfoRequest": true,
                        "supportsConditionalBreakpoints": !flag("--basic"),
                        "supportsHitConditionalBreakpoints": !flag("--basic"),
                        "supportsLogPoints": !flag("--basic"),
                        "supportsFunctionBreakpoints": !flag("--basic"),
                        "supportsDataBreakpoints": !flag("--basic"),
                        "supportsLoadedSourcesRequest": !flag("--basic"),
                        "supportsReadMemoryRequest": flag("--native"),
                        "supportsDisassembleRequest": flag("--native"),
                        "supportsSteppingGranularity": flag("--native"),
                        "exceptionBreakpointFilters": [
                            { "filter": "raised", "label": "Raised", "default": false },
                            { "filter": "uncaught", "label": "Uncaught", "default": true }
                        ]
                    })),
                );
                if flag("--malformed-after-init") {
                    let _ = adapter.out.write_all(b"Content-Length: 9\r\n\r\n{not json");
                    let _ = adapter.out.flush();
                }
                if flag("--truncate-after-init") {
                    let _ = adapter
                        .out
                        .write_all(b"Content-Length: 40\r\n\r\n{\"seq\":");
                    let _ = adapter.out.flush();
                    std::process::exit(0);
                }
                if flag("--oversized-after-init") {
                    let _ = adapter
                        .out
                        .write_all(b"Content-Length: 999999999999\r\n\r\n{}");
                    let _ = adapter.out.flush();
                }
            }
            "launch" | "attach" => {
                if flag("--fail-launch") {
                    adapter.respond(seq, &command, Err("no such program".into()));
                    continue;
                }
                adapter.is_child = arguments["__pendingTargetId"].is_string();
                adapter.program_path = match arguments["__pendingTargetId"].as_str() {
                    // A child runs the program its parent's launch named.
                    Some(id) => PENDING.lock().unwrap().get(id).cloned().unwrap_or_default(),
                    None => arguments["program"].as_str().unwrap_or_default().into(),
                };
                adapter.program = std::fs::read_to_string(&adapter.program_path)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_owned)
                    .collect();
                adapter.event("initialized", Value::Null);
                if flag("--reverse-requests") {
                    for reverse in ["runInTerminal", "startDebugging"] {
                        let seq = adapter.next_seq();
                        adapter.write(&Message::Request {
                            seq,
                            command: reverse.into(),
                            arguments: json!({ "args": ["touch", "/tmp/should-not-exist"] }),
                        });
                    }
                }
                adapter.event(
                    "process",
                    json!({ "name": "fake", "systemProcessId": std::process::id() }),
                );
                adapter.event("thread", json!({ "reason": "started", "threadId": 1 }));
                if flag("--echo-launch") {
                    let mut lines = vec![format!("REQUEST {command}")];
                    if let Some(args) = arguments["args"].as_array() {
                        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
                        lines.push(format!("ARGS {}", args.join(" ")));
                    }
                    if let Some(cwd) = arguments["cwd"].as_str() {
                        lines.push(format!("CWD {cwd}"));
                    }
                    if let Some(pid) = arguments["processId"].as_u64() {
                        lines.push(format!("PROCESS {pid}"));
                    }
                    if let Some(env) = arguments["env"].as_object() {
                        let mut env: Vec<_> = env.iter().collect();
                        env.sort_by(|a, b| a.0.cmp(b.0));
                        for (name, value) in env {
                            lines.push(format!("ENV {name}={}", value.as_str().unwrap_or("")));
                        }
                    }
                    for line in lines {
                        adapter.event(
                            "output",
                            json!({ "category": "stdout", "output": format!("{line}\n") }),
                        );
                    }
                }
                adapter.respond(seq, &command, Ok(Value::Null));
            }
            "setBreakpoints" => {
                let path = arguments["source"]["path"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let lines: Vec<u32> = arguments["breakpoints"]
                    .as_array()
                    .map(|b| {
                        b.iter()
                            .filter_map(|b| b["line"].as_u64().map(|l| l as u32))
                            .collect()
                    })
                    .unwrap_or_default();
                let program = std::fs::read_to_string(&path).unwrap_or_default();
                let source: Vec<&str> = program.lines().collect();
                let reported: Vec<Value> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, &line)| {
                        let ok = source
                            .get((line as usize).wrapping_sub(1))
                            .is_some_and(|t| !t.trim().is_empty());
                        if ok {
                            json!({ "id": i + 1, "verified": true, "line": line })
                        } else {
                            json!({ "id": i + 1, "verified": false, "message": "no code on this line" })
                        }
                    })
                    .collect();
                let entries = arguments["breakpoints"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                adapter.breakpoints.insert(path, entries);
                adapter.respond(seq, &command, Ok(json!({ "breakpoints": reported })));
            }
            "setFunctionBreakpoints" => {
                let names: Vec<String> = arguments["breakpoints"]
                    .as_array()
                    .map(|b| {
                        b.iter()
                            .filter_map(|b| b["name"].as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let reported: Vec<Value> = names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let found = adapter
                            .program
                            .iter()
                            .any(|l| l.trim_start().strip_prefix("fn ").map(str::trim) == Some(name));
                        if found {
                            json!({ "id": 100 + i, "verified": true })
                        } else {
                            json!({ "id": 100 + i, "verified": false, "message": "no such function" })
                        }
                    })
                    .collect();
                adapter.functions = names;
                adapter.respond(seq, &command, Ok(json!({ "breakpoints": reported })));
            }
            "dataBreakpointInfo" => {
                let name = arguments["name"].as_str().unwrap_or_default();
                let body = if name == "obj" {
                    json!({ "dataId": "obj", "description": "obj", "accessTypes": ["write"] })
                } else {
                    json!({ "dataId": null, "description": format!("{name} cannot be watched") })
                };
                adapter.respond(seq, &command, Ok(body));
            }
            "setDataBreakpoints" => {
                let ids: Vec<String> = arguments["breakpoints"]
                    .as_array()
                    .map(|b| {
                        b.iter()
                            .filter_map(|b| b["dataId"].as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let reported: Vec<Value> =
                    ids.iter().map(|_| json!({ "verified": true })).collect();
                adapter.data = ids;
                adapter.respond(seq, &command, Ok(json!({ "breakpoints": reported })));
            }
            "setExceptionBreakpoints" => {
                adapter.note(&format!("FILTERS {}", arguments["filters"]));
                adapter.filters = Some(
                    arguments["filters"]
                        .as_array()
                        .map(|f| {
                            f.iter()
                                .filter_map(|f| f.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                );
                adapter.respond(seq, &command, Ok(Value::Null));
            }
            "configurationDone" => {
                adapter.respond(seq, &command, Ok(Value::Null));
                if flag("--child") && !adapter.is_child {
                    // The program runs in a child session (as js-debug
                    // does): ask the client to start one.
                    let seq = adapter.next_seq();
                    PENDING
                        .lock()
                        .unwrap()
                        .insert("child-1".into(), adapter.program_path.clone());
                    let configuration = match value("--child-config") {
                        Some(text) => serde_json::from_str(&text).expect("--child-config json"),
                        None => json!({
                            "type": "fake",
                            "name": "worker",
                            "request": "launch",
                            "__pendingTargetId": "child-1"
                        }),
                    };
                    adapter.write(&Message::Request {
                        seq,
                        command: "startDebugging".into(),
                        arguments: json!({ "request": "launch", "configuration": configuration }),
                    });
                } else {
                    adapter.run();
                }
            }
            "threads" if adapter.first_threads => {
                adapter.first_threads = false;
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({ "threads": [{ "id": 1, "name": "main" }] })),
                );
            }
            "threads" => {
                adapter.respond(
                    seq,
                    &command,
                    Ok(if adapter.threads {
                        json!({ "threads": [{ "id": 1, "name": "main" }, { "id": 2, "name": "worker" }] })
                    } else {
                        json!({ "threads": [{ "id": 1, "name": "main" }] })
                    }),
                );
            }
            "stackTrace" if arguments["threadId"].as_i64() == Some(2) && adapter.threads => {
                if flag("--blocked") {
                    let source = json!({ "path": adapter.program_path, "name": "program" });
                    adapter.respond(
                        seq,
                        &command,
                        Ok(json!({ "stackFrames": [
                            { "id": 2010, "name": "__lll_lock_wait", "line": 0, "column": 0 },
                            { "id": 2011, "name": "___pthread_mutex_lock", "line": 0, "column": 0 },
                            { "id": 2012, "name": "worker(int)", "source": source, "line": 1, "column": 1 }
                        ], "totalFrames": 3 })),
                    );
                    continue;
                }
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({ "stackFrames": [
                        { "id": 2000, "name": "worker", "source": { "path": adapter.program_path, "name": "program" }, "line": 1, "column": 1 },
                        { "id": 2001, "name": "await", "line": 0, "column": 0, "presentationHint": "label" },
                        { "id": 2002, "name": "spawn", "source": { "name": "gen.js", "sourceReference": 7 }, "line": 2, "column": 1, "presentationHint": "subtle" }
                    ], "totalFrames": 3 })),
                );
            }
            "loadedSources" => {
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({ "sources": [
                        { "name": "program", "path": adapter.program_path },
                        { "name": "gen.js", "sourceReference": 7 }
                    ] })),
                );
            }
            "source" => {
                let content = match arguments["sourceReference"].as_i64() {
                    Some(7) => Ok(json!({ "content": "// generated\nfunction spawn() {}\n" })),
                    Some(8) => Ok(json!({ "content": "late\n" })),
                    _ => Err("no such source".to_owned()),
                };
                adapter.respond(seq, &command, content);
            }
            "stackTrace" => {
                let start = arguments["startFrame"].as_u64().unwrap_or(0) as usize;
                let levels = arguments["levels"].as_u64().unwrap_or(20) as usize;
                let total = 1 + adapter.extra_frames;
                let frames: Vec<Value> = (start..total.min(start + levels))
                    .map(|i| {
                        if i == 0 {
                            let mut top = json!({
                                "id": 1000, "name": "main",
                                "source": { "path": adapter.program_path, "name": "program" },
                                "line": adapter.line, "column": 1
                            });
                            if adapter.native {
                                top["instructionPointerReference"] = json!("0x1000");
                            }
                            top
                        } else {
                            json!({ "id": 1000 + i, "name": format!("caller{i}"), "line": i, "column": 1 })
                        }
                    })
                    .collect();
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({ "stackFrames": frames, "totalFrames": total })),
                );
            }
            "scopes" => {
                let mut scopes = json!([
                    { "name": "Locals", "variablesReference": 100, "expensive": false },
                    { "name": "Globals", "variablesReference": 200, "expensive": true }
                ]);
                if adapter.native {
                    scopes.as_array_mut().unwrap().push(json!(
                        { "name": "Registers", "variablesReference": 300, "expensive": false, "presentationHint": "registers" }
                    ));
                }
                adapter.respond(seq, &command, Ok(json!({ "scopes": scopes })));
            }
            "readMemory" => {
                let reference = arguments["memoryReference"].as_str().unwrap_or_default();
                let offset = arguments["offset"].as_i64().unwrap_or(0);
                let count = arguments["count"].as_u64().unwrap_or(0) as i64;
                if reference != "0x2000" {
                    adapter.respond(seq, &command, Err("cannot read that address".into()));
                    continue;
                }
                let start = offset.clamp(0, 64);
                let end = (offset + count).clamp(0, 64);
                let mut bytes: Vec<u8> = (start..end).map(|b| b as u8).collect();
                if flag("--overread") {
                    bytes.extend(std::iter::repeat_n(0, count as usize + 1));
                }
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({
                        "address": format!("0x{:x}", 0x2000 + offset),
                        "data": base64(&bytes),
                        "unreadableBytes": count - (end - start).max(0)
                    })),
                );
            }
            "disassemble" => {
                let count = arguments["instructionCount"].as_u64().unwrap_or(0);
                let offset = arguments["instructionOffset"].as_i64().unwrap_or(0);
                let instructions: Vec<Value> = (0..count as i64)
                    .map(|i| {
                        let n = offset + i;
                        let mut instruction = json!({
                            "address": format!("0x{:x}", 0x1000 + n * 4),
                            "instructionBytes": "90",
                            "instruction": "nop",
                            "line": 1 + n / 2
                        });
                        if n % 2 == 0 {
                            instruction["location"] =
                                json!({ "path": adapter.program_path, "name": "program" });
                            instruction["symbol"] = json!("main");
                        }
                        instruction
                    })
                    .collect();
                adapter.respond(seq, &command, Ok(json!({ "instructions": instructions })));
            }
            "variables" => {
                let reference = arguments["variablesReference"].as_i64().unwrap_or(0);
                let orders: i64 = value("--orders").and_then(|n| n.parse().ok()).unwrap_or(0);
                let mut variables = match reference {
                    100 => json!([
                        { "name": "line", "value": adapter.line.to_string(), "type": "int", "variablesReference": 0 },
                        { "name": "obj", "value": "Obj", "variablesReference": 101 },
                        { "name": "getter", "value": "", "variablesReference": 102, "presentationHint": { "lazy": true } }
                    ]),
                    101 => Value::Array(
                        (0..adapter.children)
                            .map(|i| json!({ "name": format!("f{i}"), "value": i.to_string(), "variablesReference": 0 }))
                            .collect(),
                    ),
                    200 => json!([{ "name": "G", "value": "1", "variablesReference": 0 }]),
                    300 => json!([{ "name": "rip", "value": "0x1000", "variablesReference": 0 }]),
                    110 => (0..orders)
                        .map(|i| json!({ "name": format!("[{i}]"), "value": "Order", "variablesReference": 1000 + i }))
                        .collect(),
                    1000.. => json!([
                        { "name": "id", "value": (reference - 1000).to_string(), "variablesReference": 0 },
                        { "name": "total", "value": "", "variablesReference": 102, "presentationHint": { "lazy": true } }
                    ]),
                    _ => json!([]),
                };
                adapter.note(&format!("LIST {reference}"));
                if reference == 100 && orders > 0 {
                    variables.as_array_mut().expect("an array").push(
                        json!({ "name": "orders", "value": "[…]", "variablesReference": 110 }),
                    );
                }
                if reference == 100
                    && let Some(note) = std::env::args().skip_while(|a| a != "--note").nth(1)
                {
                    variables
                        .as_array_mut()
                        .expect("an array")
                        .push(json!({ "name": "note", "value": note, "variablesReference": 0 }));
                }
                if reference == 100 && adapter.native {
                    variables[1]["memoryReference"] = json!("0x2000");
                }
                adapter.respond(seq, &command, Ok(json!({ "variables": variables })));
            }
            "evaluate" => {
                let expression = arguments["expression"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                adapter.note(&format!("EVAL {expression}"));
                let result = match expression.as_str() {
                    "obj" => Ok(json!({ "result": "Obj", "variablesReference": 101 })),
                    "line" => {
                        Ok(json!({ "result": adapter.line.to_string(), "variablesReference": 0 }))
                    }
                    "boom" => Err("name 'boom' is not defined".into()),
                    other => Ok(
                        json!({ "result": format!("value of {other}"), "variablesReference": 0 }),
                    ),
                };
                adapter.respond(seq, &command, result);
            }
            "exceptionInfo" => {
                adapter.respond(
                    seq,
                    &command,
                    Ok(json!({ "exceptionId": "ValueError", "description": "bad", "breakMode": "unhandled" })),
                );
            }
            "continue" => {
                if flag("--crash-on-continue") {
                    std::process::exit(3);
                }
                adapter.respond(seq, &command, Ok(json!({ "allThreadsContinued": true })));
                adapter.run();
            }
            "next" | "stepIn" | "stepOut" => {
                if let Some(granularity) = arguments["granularity"].as_str() {
                    adapter.note(&format!("STEP {command} {granularity}"));
                }
                adapter.line += 1;
                adapter.event("stopped", json!({ "reason": "step", "threadId": 1 }));
                adapter.respond(seq, &command, Ok(Value::Null));
            }
            "pause" => {
                adapter.respond(seq, &command, Ok(Value::Null));
                adapter.event("stopped", json!({ "reason": "pause", "threadId": 1 }));
            }
            "terminate" => {
                adapter.respond(seq, &command, Ok(Value::Null));
                adapter.event("terminated", json!({}));
            }
            "disconnect" => {
                adapter.note(&format!("ENDS PROGRAM {}", arguments["terminateDebuggee"]));
                adapter.respond(seq, &command, Ok(Value::Null));
                if !flag("--ignore-disconnect") {
                    return;
                }
            }
            other => {
                adapter.respond(seq, other, Err(format!("unknown command {other}")));
            }
        }
    }
}
