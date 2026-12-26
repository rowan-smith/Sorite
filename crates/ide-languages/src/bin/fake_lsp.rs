//! Deterministic Language Server for tests and benchmarks.
//!
//! Behaviour (all positions UTF-16, as in LSP):
//! - every occurrence of `ERROR` produces an error diagnostic;
//! - a document containing `CRASH_NOW` makes the server exit with status 101;
//! - go-to-definition on a word finds the first `fn <word>` or
//!   `function <word>` in any open document;
//! - `--full-sync` advertises full instead of incremental sync;
//! - `--spawn-child <pid-file>` starts a long-sleeping child of its own and
//!   writes the child's pid to `<pid-file>` (process-tree tests);
//! - `--ignore-shutdown` never answers `shutdown` and ignores `exit`;
//! - `--sleeper` just sleeps (used as the spawned child);
//! - `--after-init <action>` misbehaves once the client sends `initialized`:
//!   `oversized`, `bad-json`, `truncated` and `bad-header` write a broken
//!   frame; `flood:<n>` sends `n` diagnostics notifications; `unknown` sends
//!   a response to an unknown id and a `workspace/applyEdit` request;
//!   `stop-reading` stops reading stdin; `stop-reading-once:<file>` does so
//!   only if `<file>` does not exist yet (creating it), so a restarted
//!   server behaves normally; `ask-configuration:<section>` sends a
//!   `workspace/configuration` request for that section (the answer is
//!   recorded with `--record`);
//! - `--never-answer-definition` ignores definition requests;
//! - `--record <file>` appends every message received from the client;
//! - `--position-encoding <kind>` announces that position encoding;
//! - `--definition-delay-ms <n>` answers definitions after `n` ms;
//! - `--delay <method>=<ms>` answers that method (`initialize`,
//!   `workspace/executeCommand` or a semantic request) after `ms` ms;
//! - `--unversioned` publishes diagnostics without a version;
//! - `DIAG[source|code]` in a document publishes a warning from that
//!   source with that code at the marker;
//! - a document containing `BAD_RANGE` gets a diagnostic on a line that
//!   does not exist;
//! - `--semantic` advertises and answers completion, hover, signature help,
//!   references, formatting, rename and code actions (see `semantic.rs`);
//! - `--delay <method>=<ms>` (repeatable) answers that method (a semantic
//!   request or `workspace/executeCommand`) after a delay;
//! - a document containing `PUBLISH_OTHER` also gets a warning published for
//!   `other.rs` in the same folder, which the client never opened.
//! - `workspace/executeCommand`: `fake.echo` answers its arguments;
//!   `fake.refactor` sends its edit back as `workspace/applyEdit`;
//!   `fake.fail` fails; `fake.startServer` starts its arguments as a child
//!   process (a debug adapter server), waits for the loopback port it
//!   prints and answers that port, as JDT LS does for its debugger (an
//!   object as the first argument, `{token, host?}`, answers `{host, port,
//!   authToken}` instead).
//!
//! - `UNUSED` in a document publishes a hint tagged unnecessary there;
//! - each line containing `INACTIVE` is sent as an inactive region
//!   (`textDocument/inactiveRegions`, clangd's extension) after the
//!   diagnostics;
//! - `--server-name <name>` reports that name in `serverInfo`; as
//!   `rust-analyzer` it answers `rust-analyzer/expandMacro` (the word at
//!   the position, expanded as `expanded(<word>)`, or null on a blank),
//!   as `clangd` `textDocument/switchSourceHeader` (`x.cpp` and `x.h`
//!   swap);
//! - `--document-links` advertises document links: each `#include "f"`
//!   links to `f` beside the document.
//!
//! - `--pull-diagnostics` advertises pull diagnostics: the `UNUSED`
//!   hints are then answered to `textDocument/diagnostic` instead of
//!   pushed (as rust-analyzer reports its own), the rest still pushed;
//! - a `solution/open` notification is answered, after its `--delay`,
//!   with `workspace/projectInitializationComplete` (as the Roslyn
//!   language server does when a solution is loaded);
//! - it loads extensions as the Roslyn language server does
//!   (`_vs_activateExtension`, `_vs_dispatchExtensionMessage`):
//!   `--extension-compiler <version>` is the version its extension says it
//!   runs on, and `--extension-broken` finds no handlers in it. Each
//!   `.Where(` in a document is one compiler-backed query. In a document,
//!   `EXT_THROWS`, `EXT_UNLOADS`, `EXT_OTHER_TEXT`, `EXT_CONTRACT` and
//!   `EXT_OUTSIDE` spoil the answer in the way they say.
//!
//! - `--loading <status|progress|log|silent>` starts like a server still
//!   loading its project (contract 3.29): a rename then finds the word only
//!   in the document asked about. `status` reports it as rust-analyzer does
//!   (`experimental/serverStatus` `quiescent`), `progress` as a work-done
//!   progress titled `Loading workspace`, `log` only as the log line
//!   "Found 2 source files" when it ends (as Pyright), `silent` not at all. A document
//!   opened or changed to contain `FINISH_LOADING` ends loading, one with
//!   `START_LOADING` starts it again; `--loading-on-rename` starts it again
//!   just before answering a rename (a project change the server noticed
//!   while computing it).
//! - `--save-check` runs a check once after `initialized` and after every
//!   `textDocument/didSave`, as rust-analyzer runs `cargo check` (contract
//!   3.31): a work-done progress `fake/check/0`, after its `--delay
//!   save-check=<ms>`, during which each `UNBUILDABLE` in the saved
//!   document is published as a problem. Nothing else reports those.
//!
//! It is not a general-purpose server and is never shipped to users.

#[path = "fake_lsp/semantic.rs"]
mod semantic;

use std::collections::HashMap;
use std::io::{self, BufReader};

use semantic::Open;

use ide_text::{Document, Edit, EditGroupHint, Selection, Utf16Position};
use lsp_server::{Message, Notification, Response};
use serde_json::{Value, json};

static UNVERSIONED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
/// Publishing what `--save-check` found.
static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // The arguments exactly as received, one per line (declared adapter
    // tests check that nothing interpreted them).
    if let Some(i) = args.iter().position(|a| a == "--record-args")
        && let Some(path) = args.get(i + 1)
    {
        let _ = std::fs::write(path, args[1..].join("\n"));
    }
    if args.iter().any(|a| a == "--sleeper") {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--spawn-child") {
        let exe = std::env::current_exe().expect("own path");
        // Never waited on: the supervisor must clean it up.
        #[allow(clippy::zombie_processes)]
        let child = std::process::Command::new(exe)
            .arg("--sleeper")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn child");
        if let Some(path) = args.get(i + 1) {
            std::fs::write(path, child.id().to_string()).expect("write pid file");
        }
    }
    let ignore_shutdown = args.iter().any(|a| a == "--ignore-shutdown");
    let never_answer_definition = args.iter().any(|a| a == "--never-answer-definition");
    let value_of = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let after_init = value_of("--after-init");
    let record = value_of("--record");
    let full_sync = args.iter().any(|a| a == "--full-sync");
    let position_encoding = value_of("--position-encoding");
    let definition_delay = value_of("--definition-delay-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .map(std::time::Duration::from_millis);
    let semantic_enabled = args.iter().any(|a| a == "--semantic");
    let document_links = args.iter().any(|a| a == "--document-links");
    let pull = args.iter().any(|a| a == "--pull-diagnostics");
    let _ = PULL.set(pull);
    let server_name = value_of("--server-name").unwrap_or_else(|| "ide-fake-lsp".to_owned());
    // `--indexing`: like a server still indexing, answer inlay hints, code
    // lenses and semantic tokens with nothing until each has been asked
    // once, then ask the client to refresh all three and answer normally.
    // `--refresh-gap <ms>` waits before the second and third request, so
    // what the client asks again after the first is still unanswered then.
    let refresh_gap = value_of("--refresh-gap")
        .and_then(|v| v.parse::<u64>().ok())
        .map(std::time::Duration::from_millis);
    let mut indexing: Option<Vec<&str>> = args.iter().any(|a| a == "--indexing").then(Vec::new);
    let delays: HashMap<String, std::time::Duration> = args
        .windows(2)
        .filter(|w| w[0] == "--delay")
        .filter_map(|w| {
            let (method, ms) = w[1].split_once('=')?;
            Some((
                method.to_owned(),
                std::time::Duration::from_millis(ms.parse().ok()?),
            ))
        })
        .collect();
    let loading_mode = value_of("--loading");
    let mut loading = loading_mode.is_some();
    let loading_on_rename = args.iter().any(|a| a == "--loading-on-rename");
    let save_check = args.iter().any(|a| a == "--save-check");
    let _ = UNVERSIONED.set(args.iter().any(|a| a == "--unversioned"));
    // `--stderr TEXT`: write a line to the error output first (as a server
    // reporting why it is slow to start).
    if let Some(text) = value_of("--stderr") {
        eprintln!("{text}");
    }
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut stdout = io::stdout();
    let mut documents: HashMap<String, Open> = HashMap::new();

    while let Some(message) = read_strict(&mut reader) {
        if let Some(path) = &record {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("record file");
            let _ = writeln!(
                file,
                "{}",
                serde_json::to_string(&message).unwrap_or_default()
            );
        }
        match message {
            Message::Request(request) => {
                let result = match request.method.as_str() {
                    "initialize" => {
                        if let Some(delay) = delays.get("initialize") {
                            std::thread::sleep(*delay);
                        }
                        let mut capabilities = json!({
                            "textDocumentSync": if full_sync { 1 } else { 2 },
                            "definitionProvider": true,
                        });
                        if semantic_enabled
                            && let (Some(target), Value::Object(extra)) =
                                (capabilities.as_object_mut(), semantic::capabilities())
                        {
                            target.extend(extra);
                        }
                        if let Some(encoding) = &position_encoding {
                            capabilities["positionEncoding"] = json!(encoding);
                        }
                        if document_links {
                            capabilities["documentLinkProvider"] = json!({});
                        }
                        if pull {
                            capabilities["diagnosticProvider"] = json!({
                                "interFileDependencies": false,
                                "workspaceDiagnostics": false,
                            });
                        }
                        json!({
                            "capabilities": capabilities,
                            "serverInfo": { "name": server_name, "version": "1.2.0" }
                        })
                    }
                    "workspace/executeCommand" => {
                        if let Some(delay) = delays.get("workspace/executeCommand") {
                            std::thread::sleep(*delay);
                        }
                        let params = &request.params;
                        let arguments = params["arguments"].as_array().cloned().unwrap_or_default();
                        match params["command"].as_str().unwrap_or_default() {
                            "fake.echo" => Value::Array(arguments),
                            // A refactoring computed by the server and sent
                            // back as `workspace/applyEdit` (P4-014):
                            // `[uri, range, newText]`.
                            "fake.refactor" => {
                                let uri = arguments
                                    .first()
                                    .and_then(Value::as_str)
                                    .unwrap_or_default();
                                let edit = json!({ "changes": { uri: [ {
                                    "range": arguments.get(1).cloned().unwrap_or(Value::Null),
                                    "newText": arguments.get(2).cloned().unwrap_or(json!("")),
                                } ] } });
                                let _ = Message::Request(lsp_server::Request::new(
                                    "apply-1".to_owned().into(),
                                    "workspace/applyEdit".into(),
                                    json!({ "label": "Fake refactoring", "edit": edit }),
                                ))
                                .write(&mut stdout);
                                Value::Null
                            }
                            "fake.startServer" => match start_server(&arguments) {
                                // An object first: answer as java-debug
                                // after 0.53.1 does, with its token.
                                Some(port) => match arguments.first().filter(|a| a.is_object()) {
                                    Some(options) => json!({
                                        "host": options.get("host").cloned().unwrap_or(json!("127.0.0.1")),
                                        "port": port,
                                        "authToken": options["token"],
                                    }),
                                    None => json!(port),
                                },
                                None => Value::Null,
                            },
                            other => {
                                let response = Response::new_err(
                                    request.id,
                                    lsp_server::ErrorCode::InvalidParams as i32,
                                    format!("command {other} failed"),
                                );
                                let _ = Message::Response(response).write(&mut stdout);
                                continue;
                            }
                        }
                    }
                    "rust-analyzer/expandMacro" if server_name == "rust-analyzer" => {
                        expand_macro(&documents, &request.params)
                    }
                    "textDocument/switchSourceHeader" if server_name == "clangd" => {
                        let uri = request.params["uri"].as_str().unwrap_or_default();
                        match (uri.strip_suffix(".cpp"), uri.strip_suffix(".h")) {
                            (Some(stem), _) => json!(format!("{stem}.h")),
                            (_, Some(stem)) => json!(format!("{stem}.cpp")),
                            _ => Value::Null,
                        }
                    }
                    "textDocument/diagnostic" if pull => {
                        let uri = request.params["textDocument"]["uri"]
                            .as_str()
                            .unwrap_or_default();
                        match documents.get(uri) {
                            Some(Open { doc, .. }) => {
                                json!({ "kind": "full", "items": unused_hints(doc) })
                            }
                            None => json!({ "kind": "full", "items": [] }),
                        }
                    }
                    "fake/builds" => json!({
                        "builds": [
                            { "name": "one", "id": 1 },
                            { "name": "two", "id": 2 },
                        ]
                    }),
                    "textDocument/documentLink" if document_links => {
                        document_link_answer(&documents, &request.params)
                    }
                    "server/_vs_activateExtension" => {
                        let broken = args.iter().any(|a| a == "--extension-broken");
                        json!({
                            "workspaceMessageHandlers": ["Fake.Hello"],
                            "documentMessageHandlers":
                                if broken { json!([]) } else { json!(["Fake.Queries"]) },
                        })
                    }
                    "workspace/_vs_dispatchExtensionMessage" => {
                        let compiler =
                            value_of("--extension-compiler").unwrap_or_else(|| "9.9.9".into());
                        let hello =
                            json!({ "contract": 1, "extension": "1.0.0", "compiler": compiler });
                        json!({ "response": hello.to_string() })
                    }
                    "textDocument/_vs_dispatchExtensionMessage" => {
                        if let Some(delay) = delays.get(request.method.as_str()) {
                            std::thread::sleep(*delay);
                        }
                        query_answer(&documents, &request.params)
                    }
                    "shutdown" if ignore_shutdown => continue,
                    "shutdown" => Value::Null,
                    "textDocument/definition" if never_answer_definition => continue,
                    "textDocument/definition" => {
                        if let Some(delay) = definition_delay {
                            std::thread::sleep(delay);
                        }
                        definition(&documents, &request.params)
                    }
                    method
                        if semantic_enabled
                            && let Some(waiting) = indexing.as_mut()
                            && let Some(empty) = match method {
                                "textDocument/inlayHint" => Some(Value::Null),
                                "textDocument/codeLens" => Some(json!([])),
                                "textDocument/semanticTokens/full" => Some(json!({ "data": [] })),
                                _ => None,
                            } =>
                    {
                        if !waiting.contains(&method) {
                            waiting.push(match method {
                                "textDocument/inlayHint" => "textDocument/inlayHint",
                                "textDocument/codeLens" => "textDocument/codeLens",
                                _ => "textDocument/semanticTokens/full",
                            });
                        }
                        let _ = Message::Response(Response::new_ok(request.id, empty))
                            .write(&mut stdout);
                        if waiting.len() == 3 {
                            indexing = None;
                            for (i, kind) in ["inlayHint", "codeLens", "semanticTokens"]
                                .iter()
                                .enumerate()
                            {
                                if let Some(gap) = refresh_gap.filter(|_| i > 0) {
                                    std::thread::sleep(gap);
                                }
                                let _ = Message::Request(lsp_server::Request::new(
                                    format!("refresh-{i}").into(),
                                    format!("workspace/{kind}/refresh"),
                                    Value::Null,
                                ))
                                .write(&mut stdout);
                            }
                        }
                        continue;
                    }
                    "textDocument/rename" if semantic_enabled && (loading || loading_on_rename) => {
                        if loading_on_rename && !loading {
                            loading = true;
                            loading_signal(&mut stdout, loading_mode.as_deref(), true);
                        }
                        // Only the document asked about is read yet.
                        let uri = request.params["textDocument"]["uri"]
                            .as_str()
                            .unwrap_or_default();
                        let read: HashMap<String, Open> = documents
                            .iter()
                            .filter(|(u, _)| u.as_str() == uri)
                            .map(|(u, o)| {
                                let doc = Document::from_text(&o.doc.text());
                                (
                                    u.clone(),
                                    Open {
                                        doc,
                                        version: o.version,
                                    },
                                )
                            })
                            .collect();
                        semantic::handle("textDocument/rename", &request.params, &read)
                            .unwrap_or(Value::Null)
                    }
                    method
                        if semantic_enabled
                            && let Some(result) =
                                semantic::handle(method, &request.params, &documents) =>
                    {
                        if let Some(delay) = delays.get(method) {
                            std::thread::sleep(*delay);
                        }
                        result
                    }
                    _ => {
                        let response = Response::new_err(
                            request.id,
                            lsp_server::ErrorCode::MethodNotFound as i32,
                            "unsupported".into(),
                        );
                        let _ = Message::Response(response).write(&mut stdout);
                        continue;
                    }
                };
                if Message::Response(Response::new_ok(request.id, result))
                    .write(&mut stdout)
                    .is_err()
                {
                    return;
                }
            }
            Message::Notification(notification) => match notification.method.as_str() {
                "initialized" => {
                    if loading {
                        loading_signal(&mut stdout, loading_mode.as_deref(), true);
                    }
                    if save_check {
                        check_progress(&mut stdout, true);
                        check_progress(&mut stdout, false);
                    }
                    if let Some(action) = &after_init {
                        misbehave(action, &mut stdout, &mut reader);
                    }
                }
                "solution/open" => {
                    if let Some(delay) = delays.get("solution/open") {
                        std::thread::sleep(*delay);
                    }
                    let _ = Message::Notification(Notification::new(
                        "workspace/projectInitializationComplete".into(),
                        Value::Null,
                    ))
                    .write(&mut stdout);
                }
                "exit" if ignore_shutdown => {}
                "exit" => return,
                "textDocument/didOpen" => {
                    let item = &notification.params["textDocument"];
                    let uri = item["uri"].as_str().unwrap_or_default().to_owned();
                    let text = item["text"].as_str().unwrap_or_default();
                    let version = item["version"].as_i64().unwrap_or(0);
                    documents.insert(
                        uri.clone(),
                        Open {
                            doc: Document::from_text(text),
                            version,
                        },
                    );
                    publish(&mut stdout, &documents, &uri, version);
                    if let Some(next) = loading_marker(&documents[&uri].doc, loading) {
                        loading = next;
                        loading_signal(&mut stdout, loading_mode.as_deref(), next);
                    }
                }
                "textDocument/didChange" => {
                    let id = &notification.params["textDocument"];
                    let uri = id["uri"].as_str().unwrap_or_default().to_owned();
                    let version = id["version"].as_i64().unwrap_or(0);
                    if let Some(open) = documents.get_mut(&uri) {
                        open.version = version;
                        let doc = &mut open.doc;
                        for change in notification.params["contentChanges"]
                            .as_array()
                            .into_iter()
                            .flatten()
                        {
                            apply_change(doc, change);
                        }
                    }
                    publish(&mut stdout, &documents, &uri, version);
                    if let Some(open) = documents.get(&uri)
                        && let Some(next) = loading_marker(&open.doc, loading)
                    {
                        loading = next;
                        loading_signal(&mut stdout, loading_mode.as_deref(), next);
                    }
                }
                "textDocument/didSave" if save_check => {
                    let uri = notification.params["textDocument"]["uri"]
                        .as_str()
                        .unwrap_or_default();
                    check_progress(&mut stdout, true);
                    if let Some(delay) = delays.get("save-check") {
                        std::thread::sleep(*delay);
                    }
                    if let Some(open) = documents.get(uri) {
                        CHECKING.store(true, std::sync::atomic::Ordering::SeqCst);
                        publish(&mut stdout, &documents, uri, open.version);
                        CHECKING.store(false, std::sync::atomic::Ordering::SeqCst);
                    }
                    check_progress(&mut stdout, false);
                }
                "textDocument/didClose" => {
                    let uri = notification.params["textDocument"]["uri"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    documents.remove(&uri);
                    let params = json!({ "uri": uri, "diagnostics": [] });
                    let _ = Message::Notification(Notification::new(
                        "textDocument/publishDiagnostics".into(),
                        params,
                    ))
                    .write(&mut stdout);
                }
                _ => {}
            },
            Message::Response(_) => {}
        }
    }
}

/// Report the start or the end of the check after a save.
fn check_progress(out: &mut impl io::Write, begin: bool) {
    let value = if begin {
        json!({ "kind": "begin", "title": "fake check" })
    } else {
        json!({ "kind": "end" })
    };
    let _ = Message::Notification(Notification::new(
        "$/progress".into(),
        json!({ "token": "fake/check/0", "value": value }),
    ))
    .write(out);
}

/// The loading state a document's markers ask for, when it changes.
fn loading_marker(doc: &Document, loading: bool) -> Option<bool> {
    let text = doc.text();
    if loading && text.contains("FINISH_LOADING") {
        Some(false)
    } else if !loading && text.contains("START_LOADING") {
        Some(true)
    } else {
        None
    }
}

/// Report starting (`busy`) or finishing loading the project, the way
/// `mode` says.
fn loading_signal(out: &mut impl io::Write, mode: Option<&str>, busy: bool) {
    let message = match mode {
        Some("status") => Message::Notification(Notification::new(
            "experimental/serverStatus".into(),
            json!({ "health": "ok", "quiescent": !busy, "message": busy.then_some("Indexing") }),
        )),
        Some("progress") => {
            if busy {
                let _ = Message::Request(lsp_server::Request::new(
                    "load".to_owned().into(),
                    "window/workDoneProgress/create".into(),
                    json!({ "token": "load" }),
                ))
                .write(out);
            }
            let value = if busy {
                json!({ "kind": "begin", "title": "Loading workspace" })
            } else {
                json!({ "kind": "end" })
            };
            Message::Notification(Notification::new(
                "$/progress".into(),
                json!({ "token": "load", "value": value }),
            ))
        }
        // As Pyright does: only a log line once it has listed the project
        // (contract 3.30).
        Some("log") => Message::Notification(Notification::new(
            "window/logMessage".into(),
            json!({
                "type": 3,
                "message": if busy { "Assuming Python version 3.13" } else { "Found 2 source files" },
            }),
        )),
        _ => return,
    };
    let _ = message.write(out);
}

/// Deliberate protocol violations for transport tests.
/// Like `Message::read`, but as strict as real servers: a message without
/// `"jsonrpc": "2.0"` ends the server with an error, so every test against
/// this server checks the client's framing.
fn read_strict(reader: &mut impl io::BufRead) -> Option<Message> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length?];
    io::Read::read_exact(reader, &mut body).ok()?;
    let value: Value = serde_json::from_slice(&body).ok()?;
    if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        eprintln!("fake-lsp: message without \"jsonrpc\": \"2.0\": {value}");
        std::process::exit(3);
    }
    serde_json::from_value(value).ok()
}

fn misbehave(action: &str, stdout: &mut io::Stdout, reader: &mut impl io::BufRead) {
    use std::io::Write as _;
    let raw = |stdout: &mut io::Stdout, bytes: &[u8]| {
        let _ = stdout.write_all(bytes);
        let _ = stdout.flush();
    };
    match action {
        "oversized" => raw(stdout, b"Content-Length: 999999999999\r\n\r\n{}"),
        "bad-json" => raw(stdout, b"Content-Length: 9\r\n\r\n{not json"),
        "bad-header" => raw(stdout, b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"),
        "truncated" => {
            raw(stdout, b"Content-Length: 50\r\n\r\n{\"jsonrpc\"");
            std::process::exit(0);
        }
        ask if ask.starts_with("ask-configuration:") => {
            let section = &ask["ask-configuration:".len()..];
            let _ = Message::Request(lsp_server::Request::new(
                "config-1".to_owned().into(),
                "workspace/configuration".into(),
                json!({ "items": [{ "section": section }] }),
            ))
            .write(stdout);
        }
        "unknown" => {
            let _ = Message::Response(Response::new_ok(999.into(), Value::Null)).write(stdout);
            let _ = Message::Request(lsp_server::Request::new(
                "server-1".to_owned().into(),
                "workspace/applyEdit".into(),
                json!({ "edit": { "changes": {} } }),
            ))
            .write(stdout);
        }
        "stop-reading" => {
            let _ = reader;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
        once if once.starts_with("stop-reading-once:") => {
            let marker = &once["stop-reading-once:".len()..];
            if std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(marker)
                .is_ok()
            {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
        }
        flood if flood.starts_with("flood:") => {
            let n: usize = flood[6..].parse().unwrap_or(1000);
            for i in 0..n {
                let params = json!({ "uri": format!("file:///flood/{i}"), "diagnostics": [] });
                if Message::Notification(Notification::new(
                    "textDocument/publishDiagnostics".into(),
                    params,
                ))
                .write(stdout)
                .is_err()
                {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn position(value: &Value) -> Utf16Position {
    Utf16Position {
        line: value["line"].as_u64().unwrap_or(0) as u32,
        character: value["character"].as_u64().unwrap_or(0) as u32,
    }
}

fn apply_change(doc: &mut Document, change: &Value) {
    let text = change["text"].as_str().unwrap_or_default();
    let range = match change.get("range") {
        Some(range) if !range.is_null() => {
            doc.utf16_to_char(position(&range["start"]))..doc.utf16_to_char(position(&range["end"]))
        }
        _ => 0..doc.len_chars(),
    };
    let _ = doc.apply(
        vec![Edit::replace(range, text)],
        Selection::default(),
        Selection::default(),
        EditGroupHint::Standalone,
    );
}

fn publish(stdout: &mut io::Stdout, documents: &HashMap<String, Open>, uri: &str, version: i64) {
    let Some(Open { doc, .. }) = documents.get(uri) else {
        return;
    };
    let text = doc.text();
    if text.contains("CRASH_NOW") {
        std::process::exit(101);
    }
    let diagnostics: Vec<Value> = text
        .match_indices("ERROR")
        .map(|(byte, _)| {
            let start_char = doc.byte_to_char(byte);
            let start = doc.char_to_utf16(start_char);
            let end = doc.char_to_utf16(start_char + 5);
            json!({
                "range": {
                    "start": { "line": start.line, "character": start.character },
                    "end": { "line": end.line, "character": end.character },
                },
                "severity": 1,
                "source": "fake-lsp",
                "message": "fake error",
            })
        })
        .collect();
    let mut diagnostics = diagnostics;
    if CHECKING.load(std::sync::atomic::Ordering::SeqCst) {
        for (byte, marker) in text.match_indices("UNBUILDABLE") {
            let start = doc.char_to_utf16(doc.byte_to_char(byte));
            let end = doc.char_to_utf16(doc.byte_to_char(byte + marker.len()));
            diagnostics.push(json!({
                "range": {
                    "start": { "line": start.line, "character": start.character },
                    "end": { "line": end.line, "character": end.character },
                },
                "severity": 1,
                "source": "fake-check",
                "message": "does not build",
            }));
        }
    }
    // A linter's warning with a numeric code (inspection settings tests).
    for (byte, _) in text.match_indices("LINT") {
        let start = doc.char_to_utf16(doc.byte_to_char(byte));
        let end = doc.char_to_utf16(doc.byte_to_char(byte) + 4);
        diagnostics.push(json!({
            "range": {
                "start": { "line": start.line, "character": start.character },
                "end": { "line": end.line, "character": end.character },
            },
            "severity": 2,
            "source": "fake-lint",
            "code": 42,
            "message": "lint warning",
        }));
    }
    // `REPEATED`: every finding once more, as from a second target.
    if text.contains("REPEATED") {
        diagnostics.extend(diagnostics.clone());
    }
    // `DIAG[source|code]`: a warning from that tool with that code at the
    // marker (inspection registry and suppression tests).
    for (byte, _) in text.match_indices("DIAG[") {
        let rest = &text[byte + 5..];
        let Some(end) = rest.find(']') else { continue };
        let Some((source, code)) = rest[..end].split_once('|') else {
            continue;
        };
        let start = doc.char_to_utf16(doc.byte_to_char(byte));
        let stop = doc.char_to_utf16(doc.byte_to_char(byte + 5 + end + 1));
        diagnostics.push(json!({
            "range": {
                "start": { "line": start.line, "character": start.character },
                "end": { "line": stop.line, "character": stop.character },
            },
            "severity": 2,
            "source": source,
            "code": code,
            "message": format!("{source} {code}"),
        }));
    }
    if !PULL.get().copied().unwrap_or(false) {
        diagnostics.extend(unused_hints(doc));
    }
    if text.contains("LOG_NOW") {
        // Output channel tests: one log line and one stderr line.
        let _ = Message::Notification(Notification::new(
            "window/logMessage".into(),
            json!({ "type": 2, "message": "fake log line" }),
        ))
        .write(stdout);
        eprintln!("fake stderr line");
    }
    if text.contains("BAD_RANGE") {
        diagnostics.push(json!({
            "range": {
                "start": { "line": 100_000, "character": 0 },
                "end": { "line": 100_000, "character": 1 },
            },
            "severity": 1,
            "message": "out of range",
        }));
    }
    if text.contains("PUBLISH_OTHER") {
        // Diagnostics for a file the client never opened (workspace-wide
        // problems), next to this one.
        let other = match uri.rfind('/') {
            Some(i) => format!("{}/other.rs", &uri[..i]),
            None => "other.rs".to_owned(),
        };
        let params = json!({ "uri": other, "diagnostics": [{
            "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 9 } },
            "severity": 2, "source": "fake-lsp", "message": "problem in a closed file",
        }] });
        let _ = Message::Notification(Notification::new(
            "textDocument/publishDiagnostics".into(),
            params,
        ))
        .write(stdout);
    }
    let params = if UNVERSIONED.get().copied().unwrap_or(false) {
        json!({ "uri": uri, "diagnostics": diagnostics })
    } else {
        json!({ "uri": uri, "version": version, "diagnostics": diagnostics })
    };
    let _ = Message::Notification(Notification::new(
        "textDocument/publishDiagnostics".into(),
        params,
    ))
    .write(stdout);
    // clangd's inactive regions: whole lines holding `INACTIVE`.
    let regions: Vec<Value> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("INACTIVE"))
        .map(|(i, l)| {
            json!({
                "start": { "line": i, "character": 0 },
                "end": { "line": i, "character": l.encode_utf16().count() },
            })
        })
        .collect();
    if !regions.is_empty() {
        let _ = Message::Notification(Notification::new(
            "textDocument/inactiveRegions".into(),
            json!({ "textDocument": { "uri": uri, "version": version }, "regions": regions }),
        ))
        .write(stdout);
    }
}

/// A hint tagged unnecessary at each `UNUSED`.
fn unused_hints(doc: &Document) -> Vec<Value> {
    let text = doc.text();
    text.match_indices("UNUSED")
        .map(|(byte, _)| {
            let start = doc.char_to_utf16(doc.byte_to_char(byte));
            let end = doc.char_to_utf16(doc.byte_to_char(byte) + 6);
            json!({
                "range": {
                    "start": { "line": start.line, "character": start.character },
                    "end": { "line": end.line, "character": end.character },
                },
                "severity": 4,
                "source": "fake-lsp",
                "message": "unused",
                "tags": [1],
            })
        })
        .collect()
}

/// rust-analyzer's macro expansion, faked: the word at the position.
/// What Sorite's extension would answer about a document's queries.
fn query_answer(documents: &HashMap<String, Open>, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let Some(Open { doc, .. }) = documents.get(uri) else {
        return json!({ "response": "" });
    };
    let text = doc.text();
    let failure = json!({ "ClassName": "System.Exception", "Message": "it broke" });
    if text.contains("EXT_THROWS") {
        return json!({ "response": "", "extensionException": failure });
    }
    if text.contains("EXT_UNLOADS") {
        return json!({
            "response": "", "extensionWasUnloaded": true, "extensionException": failure,
        });
    }
    let asked: Value = params["message"]
        .as_str()
        .and_then(|m| serde_json::from_str(m).ok())
        .unwrap_or_default();
    let mut chains = Vec::new();
    for (line, content) in text.lines().enumerate() {
        let Some(byte) = content.find(".Where(") else {
            continue;
        };
        let column = content[..byte].encode_utf16().count();
        let line = if text.contains("EXT_OUTSIDE") {
            9_999
        } else {
            line
        };
        let at = |character: usize| json!({ "line": line, "character": character });
        chains.push(json!({
            "start": at(0), "end": at(column + 7), "form": "method",
            "source": {
                "start": at(0), "end": at(column),
                "type": "List<int>", "element": "int", "flow": "sequence",
            },
            "steps": [{
                "name": "Where", "start": at(column + 1), "end": at(column + 6),
                "symbol": "M:System.Linq.Enumerable.Where``1",
                "container": "System.Linq.Enumerable", "assembly": "System.Linq",
                "type": "IEnumerable<int>", "element": "int", "flow": "sequence",
                "execution": "streaming", "evidence": "operator",
            }],
        }));
    }
    let checksum = if text.contains("EXT_OTHER_TEXT") {
        "0".to_owned()
    } else {
        ide_language_api::queries::checksum(&text)
    };
    let reply = json!({
        "contract": if text.contains("EXT_CONTRACT") { 9 } else { 1 },
        "project": "Fake", "framework": asked["framework"], "frameworks": ["net9.0", "net10.0"],
        "checksum": checksum, "chains": chains,
    });
    json!({ "response": reply.to_string() })
}

fn expand_macro(documents: &HashMap<String, Open>, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let Some(Open { doc, .. }) = documents.get(uri) else {
        return Value::Null;
    };
    let offset = doc.utf16_to_char(position(&params["position"]));
    let word = doc.slice_to_string(doc.word_range_at(offset));
    if word.trim().is_empty() {
        return Value::Null;
    }
    json!({ "name": word, "expansion": format!("expanded({word})") })
}

/// Each `#include "file"` links to `file` beside the document.
fn document_link_answer(documents: &HashMap<String, Open>, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let Some(Open { doc, .. }) = documents.get(uri) else {
        return Value::Null;
    };
    let folder = uri.rfind('/').map(|i| &uri[..i]).unwrap_or_default();
    let links: Vec<Value> = doc
        .text()
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let rest = line.trim_start().strip_prefix("#include \"")?;
            let name = &rest[..rest.find('"')?];
            Some(json!({
                "range": {
                    "start": { "line": i, "character": 0 },
                    "end": { "line": i, "character": line.encode_utf16().count() },
                },
                "target": format!("{folder}/{name}"),
            }))
        })
        .collect();
    json!(links)
}

fn definition(documents: &HashMap<String, Open>, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let Some(Open { doc, .. }) = documents.get(uri) else {
        return Value::Null;
    };
    let offset = doc.utf16_to_char(position(&params["position"]));
    let word = doc.slice_to_string(doc.word_range_at(offset));
    if word.is_empty() {
        return Value::Null;
    }
    // Deterministic order: the requesting document first, then by URI.
    let mut uris: Vec<&String> = documents.keys().collect();
    uris.sort_by_key(|u| (u.as_str() != uri, u.as_str()));
    for candidate_uri in uris {
        let candidate = &documents[candidate_uri].doc;
        let text = candidate.text();
        for prefix in ["fn ", "function "] {
            let needle = format!("{prefix}{word}");
            if let Some(byte) = text.find(&needle) {
                let start_char = candidate.byte_to_char(byte + prefix.len());
                let start = candidate.char_to_utf16(start_char);
                let end = candidate.char_to_utf16(start_char + word.chars().count());
                return json!({
                    "uri": candidate_uri,
                    "range": {
                        "start": { "line": start.line, "character": start.character },
                        "end": { "line": end.line, "character": end.character },
                    }
                });
            }
        }
    }
    Value::Null
}

/// Start a server process (`arguments`: program, then its arguments) and
/// the loopback port it announces. The process lives as long as this one.
fn start_server(arguments: &[Value]) -> Option<u16> {
    use std::io::BufRead;
    let words: Vec<&str> = arguments.iter().filter_map(Value::as_str).collect();
    let (program, rest) = words.split_first()?;
    let mut child = std::process::Command::new(program)
        .args(rest)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let mut out = BufReader::new(child.stdout.take()?);
    let mut port = None;
    for _ in 0..50 {
        let mut line = String::new();
        if out.read_line(&mut line).ok()? == 0 {
            break;
        }
        if let Some(at) = line.find("127.0.0.1:") {
            port = line[at + 10..].trim().parse().ok();
            break;
        }
    }
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut out, &mut std::io::sink());
    });
    // Left running; it ends with this process's tree.
    std::mem::forget(child);
    port
}
