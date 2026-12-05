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
//! - `--sleeper` just sleeps (used as the spawned child).
//!
//! It is not a general-purpose server and is never shipped to users.

use std::collections::HashMap;
use std::io::{self, BufReader};

use ide_text::{Document, Edit, EditGroupHint, Selection, Utf16Position};
use lsp_server::{Message, Notification, Response};
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().collect();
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
    let full_sync = args.iter().any(|a| a == "--full-sync");
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut stdout = io::stdout();
    let mut documents: HashMap<String, Document> = HashMap::new();

    while let Ok(Some(message)) = Message::read(&mut reader) {
        match message {
            Message::Request(request) => {
                let result = match request.method.as_str() {
                    "initialize" => json!({
                        "capabilities": {
                            "textDocumentSync": if full_sync { 1 } else { 2 },
                            "definitionProvider": true,
                        },
                        "serverInfo": { "name": "ide-fake-lsp" }
                    }),
                    "shutdown" if ignore_shutdown => continue,
                    "shutdown" => Value::Null,
                    "textDocument/definition" => definition(&documents, &request.params),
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
                "exit" if ignore_shutdown => {}
                "exit" => return,
                "textDocument/didOpen" => {
                    let item = &notification.params["textDocument"];
                    let uri = item["uri"].as_str().unwrap_or_default().to_owned();
                    let text = item["text"].as_str().unwrap_or_default();
                    let version = item["version"].as_i64().unwrap_or(0);
                    documents.insert(uri.clone(), Document::from_text(text));
                    publish(&mut stdout, &documents, &uri, version);
                }
                "textDocument/didChange" => {
                    let id = &notification.params["textDocument"];
                    let uri = id["uri"].as_str().unwrap_or_default().to_owned();
                    let version = id["version"].as_i64().unwrap_or(0);
                    if let Some(doc) = documents.get_mut(&uri) {
                        for change in notification.params["contentChanges"]
                            .as_array()
                            .into_iter()
                            .flatten()
                        {
                            apply_change(doc, change);
                        }
                    }
                    publish(&mut stdout, &documents, &uri, version);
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

fn publish(
    stdout: &mut io::Stdout,
    documents: &HashMap<String, Document>,
    uri: &str,
    version: i64,
) {
    let Some(doc) = documents.get(uri) else {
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
    let params = json!({ "uri": uri, "version": version, "diagnostics": diagnostics });
    let _ = Message::Notification(Notification::new(
        "textDocument/publishDiagnostics".into(),
        params,
    ))
    .write(stdout);
}

fn definition(documents: &HashMap<String, Document>, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let Some(doc) = documents.get(uri) else {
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
        let candidate = &documents[candidate_uri];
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
