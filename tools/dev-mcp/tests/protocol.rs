//! End-to-end protocol test of the development MCP adapter (P4-034A):
//! a scripted MCP client drives `sorite-dev-mcp`, which starts a real
//! Sorite built with the `dev-agent-bridge` feature.
//!
//! Ignored by default: it needs that build and a display. Run with
//! `cargo build -p sorite-desktop --features dev-agent-bridge` then
//! `SORITE_DEV_MCP_SORITE=target/debug/sorite xvfb-run -a cargo test -p sorite-dev-mcp -- --ignored`.
//! A scripted client is independent evidence of the protocol, not proof
//! that any particular MCP client connected.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Client {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    lines: mpsc::Receiver<Value>,
    stderr: mpsc::Receiver<String>,
    /// Responses read while waiting for another.
    early: std::cell::RefCell<Vec<Value>>,
}

impl Client {
    fn start(sorite: &str, fixture: &std::path::Path, share: bool) -> Self {
        Self::start_with(sorite, fixture, if share { &["--share"] } else { &[] })
    }

    fn start_with(sorite: &str, fixture: &std::path::Path, extra: &[&str]) -> Self {
        let fixture = fixture.to_str().unwrap();
        Self::start_on(sorite, &["--fixture", fixture], extra)
    }

    fn start_on(sorite: &str, workspace: &[&str], extra: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sorite-dev-mcp"));
        command.args(["--sorite", sorite]).args(workspace);
        command.args(extra);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = mpsc::channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let value: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|_| panic!("stdout carries only JSON-RPC: {line}"));
                if tx.send(value).is_err() {
                    return;
                }
            }
        });
        let (etx, stderr) = mpsc::channel();
        let err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = etx.send(line);
            }
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            stderr,
            early: std::cell::RefCell::default(),
        }
    }

    fn send_raw(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    fn send(&mut self, message: &Value) {
        self.send_raw(&message.to_string());
    }

    /// The response to request `id` (notifications are skipped).
    fn response(&self, id: &Value) -> Value {
        let mut early = self.early.borrow_mut();
        if let Some(at) = early.iter().position(|m| m.get("id") == Some(id)) {
            return early.remove(at);
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self
                .lines
                .recv_timeout(left)
                .unwrap_or_else(|e| panic!("a response to {id} in time: {e}"));
            if message.get("id") == Some(id) {
                return message;
            }
            if message.get("id").is_some() {
                early.push(message);
            }
        }
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.response(&json!(id))
    }

    /// One tool call: whether it was answered, and its text.
    fn call(&mut self, id: u64, tool: &str, arguments: Value) -> (bool, String) {
        let name = format!("sorite__{tool}__v1");
        let params = json!({"name": name, "arguments": arguments});
        let got = self.request(id, "tools/call", params);
        let text = got["result"]["content"][0]["text"].as_str();
        (
            got["result"]["isError"] == false,
            text.map_or_else(|| got.to_string(), str::to_owned),
        )
    }

    /// Close the client's side; the adapter and Sorite end.
    fn finish(mut self) -> Vec<String> {
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the adapter exits");
            std::thread::sleep(Duration::from_millis(50));
        }
        self.stderr.iter().collect()
    }
}

fn meta(version: &str) -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": version,
           "io.modelcontextprotocol/clientInfo": {"name": "protocol-test", "version": "1"}})
}

fn fixture() -> tempfile_lite::Dir {
    let dir = tempfile_lite::Dir::new();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "/// Adds VAT.\npub fn with_vat(net: i64) -> i64 {\n    net * 12 / 10\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    dir
}

/// A temporary folder without a dependency.
mod tempfile_lite {
    pub struct Dir(std::path::PathBuf);
    impl Dir {
        pub fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("dev-mcp-fixture-{stamp}"));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn sorite() -> Option<String> {
    std::env::var("SORITE_DEV_MCP_SORITE")
        .ok()
        .filter(|s| !s.is_empty())
}

#[test]
#[ignore = "needs Sorite built with dev-agent-bridge and a display"]
fn handshake_listing_calls_refusals_and_cleanup() {
    let Some(sorite) = sorite() else {
        panic!("set SORITE_DEV_MCP_SORITE to a Sorite built with --features dev-agent-bridge");
    };
    let fixture = fixture();
    let mut c = Client::start(&sorite, fixture.path(), true);

    // 2026-07-28: discovery, versions in `_meta`.
    let discover = c.request(1, "server/discover", json!({"_meta": meta("2026-07-28")}));
    let versions = &discover["result"]["supportedVersions"];
    assert!(
        versions.as_array().unwrap().contains(&json!("2026-07-28")),
        "{discover}"
    );
    assert_eq!(discover["result"]["resultType"], "complete");
    // 2025-11-25: the handshake.
    let init = c.request(
        2,
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25", "{init}");
    c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = c.request(3, "tools/list", json!({"_meta": meta("2026-07-28")}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"sorite__read_range__v1"), "{names:?}");
    assert!(
        !names.contains(&"sorite__run_task__v1"),
        "acting tools are not listed"
    );
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "a deterministic order");

    // A real read, through Sorite's checks.
    let read = c.request(
        4,
        "tools/call",
        json!({"name": "sorite__read_range__v1",
               "arguments": {"path": "src/lib.rs", "start_line": 2, "end_line": 2}}),
    );
    assert_eq!(read["result"]["isError"], false, "{read}");
    let text = read["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("pub fn with_vat"), "{text}");

    // Refusals: Sorite's (escape, forged field), the adapter's (unknown
    // tool, missing name, bad version, malformed line).
    let escape = c.request(
        5,
        "tools/call",
        json!({"name": "sorite__read_range__v1",
               "arguments": {"path": "../../etc/hostname", "start_line": 1, "end_line": 1}}),
    );
    assert_eq!(escape["result"]["isError"], true, "{escape}");
    let forged = c.request(
        6,
        "tools/call",
        json!({"name": "sorite__read_range__v1",
               "arguments": {"path": "src/lib.rs", "start_line": 1, "end_line": 1, "caller": "user"}}),
    );
    assert_eq!(forged["result"]["isError"], true, "{forged}");
    let unknown = c.request(
        7,
        "tools/call",
        json!({"name": "sorite__run_task__v1", "arguments": {}}),
    );
    assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
    let nameless = c.request(8, "tools/call", json!({}));
    assert_eq!(nameless["error"]["code"], -32602, "{nameless}");
    let version = c.request(9, "tools/list", json!({"_meta": meta("1999-01-01")}));
    assert_eq!(version["error"]["code"], -32022, "{version}");
    c.send_raw("{not json");
    let parse = c.response(&Value::Null);
    assert_eq!(parse["error"]["code"], -32700, "{parse}");
    let approve = c.request(10, "approvals/approve", json!({}));
    assert_eq!(
        approve["error"]["code"], -32601,
        "no approval method exists"
    );

    // Two calls at once: the second is refused, never queued.
    c.send(&json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call",
                   "params": {"name": "sorite__search_text__v1", "arguments": {"query": "with_vat"}}}));
    c.send(&json!({"jsonrpc": "2.0", "id": 12, "method": "tools/call",
                   "params": {"name": "sorite__list_files__v1", "arguments": {}}}));
    let first = c.response(&json!(11));
    let second = c.response(&json!(12));
    assert!(first["result"].is_object(), "{first}");
    assert!(
        second["result"].is_object() || second["error"]["message"] == "one call at a time",
        "{second}"
    );

    // Disconnect: Sorite exits and the disposable folder is removed.
    c.stdin = None;
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = c.child.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the adapter exits after the client closes"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{status}");
    let log: Vec<String> = c.stderr.try_iter().collect();
    let started = log
        .iter()
        .find_map(|l| {
            l.split_once("started on a copy in ")
                .map(|(_, p)| p.to_owned())
        })
        .expect("the adapter names its folder");
    assert!(
        !std::path::Path::new(&started).exists(),
        "{started} removed"
    );
    let pid: u32 = log
        .iter()
        .find_map(|l| {
            l.strip_prefix("sorite-dev-mcp: Sorite ")?
                .split(' ')
                .next()?
                .parse()
                .ok()
        })
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "Sorite {pid} exited"
    );
    let _ = pid;
}

#[test]
#[ignore = "needs Sorite built with dev-agent-bridge and a display"]
fn without_the_operators_sharing_grant_nothing_is_served() {
    let Some(sorite) = sorite() else {
        panic!("set SORITE_DEV_MCP_SORITE");
    };
    let fixture = fixture();
    let mut c = Client::start(&sorite, fixture.path(), false);
    let list = c.request(1, "tools/list", json!({"_meta": meta("2026-07-28")}));
    let message = list["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("allow sharing"), "{list}");
}

/// P4-034B: the operator may give a development session more (or fewer)
/// calls than the built-in agent has, up to Sorite's own ceiling. The new
/// analysis tool arrives over MCP from the shared registry.
#[test]
#[ignore = "needs Sorite built with dev-agent-bridge and a display"]
fn a_session_ends_at_the_operators_limit_and_none_exceeds_the_ceiling() {
    let Some(sorite) = sorite() else {
        panic!("set SORITE_DEV_MCP_SORITE");
    };
    let fixture = fixture();
    let limited = ["--share", "--calls", "2", "--minutes", "5"];
    let mut c = Client::start_with(&sorite, fixture.path(), &limited);
    c.request(1, "tools/list", json!({"_meta": meta("2026-07-28")}));
    let open = c.request(
        2,
        "tools/call",
        json!({"name": "sorite__open_for_analysis__v1",
               "arguments": {"path": "src/lib.rs", "wait": true}}),
    );
    let text = open["result"]["content"][0]["text"].as_str().unwrap();
    // Offered, and held to the same trust as everywhere: this copy was not
    // trusted by the operator.
    assert_eq!(open["result"]["isError"], true, "{open}");
    assert!(text.contains("is restricted"), "{open}");
    let read = json!({"name": "sorite__read_range__v1",
                      "arguments": {"path": "src/lib.rs", "start_line": 1, "end_line": 1}});
    let second = c.request(3, "tools/call", read.clone());
    assert_eq!(second["result"]["isError"], false, "{second}");
    let third = c.request(4, "tools/call", read);
    assert!(
        third["result"]["isError"] == true || third["error"].is_object(),
        "{third}"
    );
    assert!(third.to_string().contains("limit"), "{third}");

    // More than an agent may otherwise make (24) is really given.
    let raised = ["--share", "--calls", "26"];
    let mut c = Client::start_with(&sorite, fixture.path(), &raised);
    c.request(1, "tools/list", json!({}));
    for n in 1..=27 {
        let (ok, text) = c.call(n + 1, "list_files", json!({}));
        assert_eq!(ok, n <= 26, "call {n}: {text}");
        assert_eq!(text.contains("tool call limit"), n == 27, "{text}");
    }

    let mut c = Client::start_with(&sorite, fixture.path(), &["--share", "--calls", "121"]);
    let list = c.request(1, "tools/list", json!({"_meta": meta("2026-07-28")}));
    let message = list["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("1 to 120 tool calls"), "{list}");
}

/// Every file under `root` with its text.
fn files(root: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                let text = std::fs::read_to_string(&path).unwrap();
                out.insert(name.replace('\\', "/"), text);
            }
        }
    }
    out
}

/// P4-034B, for P4H-018: in a benchmark trial the agent edits the very
/// folder Sorite has open. What it edits, renames, deletes and configures
/// is what the next question is answered from; the folder stays its
/// runner's. The "agent" here is this test, writing with ordinary file
/// operations.
#[test]
#[ignore = "needs Sorite built with dev-agent-bridge, a display and rust-analyzer"]
fn a_trials_folder_is_shared_with_the_agent_and_left_as_it_made_it() {
    let Some(sorite) = sorite() else {
        panic!("set SORITE_DEV_MCP_SORITE");
    };
    let trial = fixture();
    let root = std::fs::canonicalize(trial.path()).unwrap();
    let at = |name: &str| root.join(name);
    let folder = ["--workspace", root.to_str().unwrap(), "--trial", "t-1"];
    // Without the runner's marker it is just somebody's folder.
    let mut c = Client::start_on(&sorite, &folder, &["--share", "--trust"]);
    assert!(!c.child.wait().unwrap().success());
    let why: Vec<String> = c.stderr.iter().collect();
    assert!(why[0].contains("not a trial folder"), "{why:?}");

    let write = |name: &str, text: &str| std::fs::write(at(name), text).unwrap();
    write(".sorite-dogfood-fixture", "sorite-trial/1 t-1\n");
    write(
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"shop\"\nversion = \"0.1.0\"\n",
    );
    write(
        "src/lib.rs",
        "pub mod till;\npub fn with_vat(net: i64) -> i64 {\n    net * 12 / 10\n}\n",
    );
    write(
        "src/till.rs",
        "pub fn total(net: i64) -> i64 {\n    crate::with_vat(net)\n}\n",
    );
    let mut c = Client::start_on(&sorite, &folder, &["--share", "--trust"]);
    c.request(0, "tools/list", json!({}));
    let lib = json!({"path": "src/lib.rs", "wait": true});
    let (ok, text) = c.call(1, "open_for_analysis", lib.clone());
    assert!(ok, "{text}");
    let uses = json!({"path": "src/lib.rs", "line": 2, "column": 10});
    let (ok, text) = c.call(2, "references", uses.clone());
    assert!(ok && text.contains("src/till.rs:2"), "{text}");
    let (ok, text) = c.call(3, "diagnostics", lib.clone());
    assert!(ok && text.contains("No problems."), "{text}");

    // An edit that breaks a caller in another file.
    let lib_text = std::fs::read_to_string(at("src/lib.rs")).unwrap();
    write("src/lib.rs", &lib_text.replace("with_vat", "add_vat"));
    // Not analysed is said, never "no problems".
    let till = json!({"path": "src/till.rs", "wait": true});
    let (ok, text) = c.call(4, "diagnostics", till.clone());
    assert!(ok && text.contains("it has not been checked"), "{text}");
    c.call(20, "open_for_analysis", till.clone());
    let (ok, text) = c.call(5, "diagnostics", till);
    assert!(ok && text.contains("with_vat"), "{text}");
    write(
        "src/till.rs",
        "pub fn total(net: i64) -> i64 {\n    crate::add_vat(net)\n}\n",
    );
    let (ok, text) = c.call(6, "diagnostics", lib.clone());
    assert!(ok && text.contains("No problems."), "{text}");

    // A file renamed, another one's text following it.
    std::fs::rename(at("src/till.rs"), at("src/desk.rs")).unwrap();
    let lib_text = std::fs::read_to_string(at("src/lib.rs")).unwrap();
    write("src/lib.rs", &lib_text.replace("mod till", "mod desk"));
    let (ok, text) = c.call(7, "diagnostics", lib.clone());
    assert!(ok && text.contains("No problems."), "{text}");
    let (ok, text) = c.call(8, "references", uses);
    assert!(ok && text.contains("src/desk.rs:2"), "{text}");
    assert!(!text.contains("till.rs"), "the old name is gone: {text}");

    // Deleted: no answer from the text that was there.
    write(
        "src/lib.rs",
        "pub fn add_vat(net: i64) -> i64 {\n    net\n}\n",
    );
    let desk = json!({"path": "src/desk.rs", "wait": true});
    let (ok, text) = c.call(9, "open_for_analysis", desk.clone());
    assert!(ok, "{text}");
    std::fs::remove_file(at("src/desk.rs")).unwrap();
    let (ok, text) = c.call(10, "diagnostics", desk);
    assert!(!text.contains("No problems."), "{ok}: {text}");
    let at_total = json!({"path": "src/desk.rs", "line": 1, "column": 8});
    let (ok, text) = c.call(21, "references", at_total);
    assert!(!ok && text.contains("was deleted"), "{text}");
    let read = json!({"path": "src/desk.rs", "start_line": 1, "end_line": 1});
    let (ok, text) = c.call(11, "read_range", read);
    assert!(!ok, "{text}");

    // The project's configuration.
    std::fs::create_dir_all(at("tax/src")).unwrap();
    write("tax/src/lib.rs", "pub fn rate() -> i64 {\n    20\n}\n");
    write(
        "tax/Cargo.toml",
        "[package]\nname = \"tax\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let manifest = std::fs::read_to_string(at("Cargo.toml")).unwrap();
    write(
        "Cargo.toml",
        &format!("{manifest}\n[dependencies]\ntax = {{ path = \"tax\" }}\n"),
    );
    write(
        "src/lib.rs",
        "pub fn add_vat(net: i64) -> i64 {\n    net * (100 + tax::rate()) / 100\n}\n",
    );
    let (ok, text) = c.call(12, "project_info", json!({"wait": true}));
    assert!(ok && text.contains("tax"), "{text}");
    let (ok, text) = c.call(13, "diagnostics", lib);
    assert!(ok && text.contains("No problems."), "{text}");

    let mut made = files(&root);
    let log = c.finish();
    // The folder is what the agent made of it; the adapter's own files
    // are gone, and there was never a copy among them.
    let mut left = files(&root);
    assert!(made.remove("Cargo.lock").is_some() && left.remove("Cargo.lock").is_some());
    assert_eq!(left, made);
    let expected = [
        ".sorite-dogfood-fixture",
        "Cargo.toml",
        "src/lib.rs",
        "tax/Cargo.toml",
        "tax/src/lib.rs",
    ];
    assert_eq!(left.keys().collect::<Vec<_>>(), expected);
    let own = log
        .iter()
        .find_map(|l| l.split_once("its own files are in ").map(|(_, p)| p))
        .expect("the adapter names its folder");
    assert!(!std::path::Path::new(own).exists(), "{own} removed");
}

/// One Sorite for separate command lines (P4-035): what one call opened
/// is there for the next, a short name is enough, refusals are answers,
/// and closing leaves no process.
#[test]
#[ignore = "needs Sorite built with dev-agent-bridge and a display"]
fn a_session_answers_separate_command_lines_and_closes() {
    let Some(sorite) = sorite() else {
        panic!("set SORITE_DEV_MCP_SORITE");
    };
    let fixture = fixture();
    let place = tempfile_lite::Dir::new();
    let folder = std::fs::canonicalize(place.path()).unwrap().join("session");
    let folder = folder.to_str().unwrap();
    let adapter = || Command::new(env!("CARGO_BIN_EXE_sorite-dev-mcp"));
    let mut session = adapter()
        .args(["--sorite", &sorite, "--fixture"])
        .arg(fixture.path())
        .args(["--share", "--calls", "4", "cli", "session", folder])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // `ask` waits for a session that is starting, not for one that never
    // took its folder.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !std::path::Path::new(folder).join("session.lock").exists() {
        assert!(Instant::now() < deadline, "no session");
        std::thread::sleep(Duration::from_millis(20));
    }
    let ask = |args: &[&str]| {
        let out = adapter()
            .args(["cli", "ask", folder])
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    };
    // The lock is taken a moment after its file is there.
    let listed = loop {
        let (ok, out, err) = ask(&["list"]);
        if ok {
            break out;
        }
        assert!(Instant::now() < deadline, "{err}");
    };
    assert!(listed.contains("sorite__read_range__v1: "), "{listed}");
    assert!(!listed.contains("run_task"), "{listed}");
    let range = r#"{"path":"src/lib.rs","start_line":1,"end_line":2}"#;
    let (ok, out, _) = ask(&["call", "read_range", range]);
    assert!(ok && out.contains("with_vat"), "{out}");
    let pid = |text: &str| {
        let state: Value = serde_json::from_str(text).unwrap();
        state["sorite"].as_u64().unwrap()
    };
    let first = pid(&ask(&["status"]).1);
    let (ok, _, err) = ask(&["call", "run_task", "{}"]);
    assert!(!ok && err.contains("unknown tool"), "{err}");
    let (ok, _, err) = ask(&[
        "call",
        "read_range",
        r#"{"path":"../x","start_line":1,"end_line":2}"#,
    ]);
    assert!(!ok && err.contains("refused"), "{err}");
    let (ok, out, _) = ask(&["call", "indexed_symbols", r#"{"query":"with_vat"}"#]);
    assert!(ok && out.contains("src/lib.rs:2"), "{out}");
    let (_, status, _) = ask(&["status"]);
    assert_eq!(pid(&status), first, "the same Sorite all along");
    let record = std::fs::read_to_string(format!("{folder}/calls.jsonl")).unwrap();
    assert_eq!(record.lines().count(), 3, "{record}");
    let (ok, _, err) = ask(&["close"]);
    assert!(ok, "{err}");
    assert!(session.wait().unwrap().success());
    let (ok, _, err) = ask(&["list"]);
    assert!(!ok && err.contains("closed on request"), "{err}");
    #[cfg(target_os = "linux")]
    assert!(!std::path::Path::new(&format!("/proc/{first}")).exists());
}

/// The processes `parent` started that still run, zombies left out.
#[cfg(target_os = "linux")]
fn children_of(parent: u32) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let mut rest = stat.rsplit(") ").next().unwrap_or_default().split(' ');
            rest.next() != Some("Z") && rest.next() == Some(parent.to_string().as_str())
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn kill(pid: u32) {
    let done = Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
    assert!(done.success());
}

#[cfg(target_os = "linux")]
fn runs(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !s.rsplit(") ").next().unwrap_or_default().starts_with('Z'))
}

/// P4-040: either side can die without a word. A client whose Sorite is
/// killed is answered instead of left waiting, and the copy is removed; a
/// Sorite whose adapter is killed ends itself.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs Sorite built with dev-agent-bridge and a display"]
fn either_side_killed_ends_the_other_and_nothing_waits() {
    let sorite = sorite().expect("SORITE_DEV_MCP_SORITE");
    let fixture = fixture();
    let started = |c: &mut Client| {
        let init = json!({"protocolVersion": "2025-11-25", "capabilities": {},
                          "clientInfo": {"name": "protocol-test", "version": "1"}});
        c.request(1, "initialize", init);
        c.request(3, "tools/list", json!({}));
        let (ok, text) = c.call(4, "list_files", json!({}));
        assert!(ok, "{text}");
        let sorite = children_of(c.child.id());
        assert_eq!(sorite.len(), 1, "one Sorite");
        sorite[0]
    };

    let mut c = Client::start(&sorite, fixture.path(), true);
    let ide = started(&mut c);
    kill(ide);
    let at = Instant::now();
    let answer = c.request(
        2,
        "tools/call",
        json!({"name": "sorite__list_files__v1", "arguments": {}}),
    );
    assert!(
        answer.get("error").is_some() || answer["result"]["isError"] == true,
        "{answer}"
    );
    assert!(at.elapsed() < Duration::from_secs(20), "answered at once");
    let log = c.finish();
    let folder = log
        .iter()
        .find_map(|l| Some(l.split_once("started on a copy in ")?.1.to_owned()))
        .expect("the adapter names its folder");
    assert!(!std::path::Path::new(&folder).exists(), "{folder} removed");

    let mut c = Client::start(&sorite, fixture.path(), true);
    let ide = started(&mut c);
    kill(c.child.id());
    c.child.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while runs(ide) {
        assert!(Instant::now() < deadline, "Sorite ends without its adapter");
        std::thread::sleep(Duration::from_millis(50));
    }
    // A killed adapter cannot tidy up: this test does.
    let folder = c
        .stderr
        .iter()
        .find_map(|l| Some(l.split_once("started on a copy in ")?.1.to_owned()))
        .unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}
