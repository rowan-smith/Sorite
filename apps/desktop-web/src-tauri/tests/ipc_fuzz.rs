//! Malformed and hostile IPC payloads for every command, sent through the
//! app's real invoke handler and permission checks on Tauri's mock
//! runtime: wrong shapes and types, missing and unknown fields, oversized
//! and odd strings, out-of-range numbers and deep nesting. Every request
//! must be answered (no panic, no hang) with a typed refusal or a Tauri
//! argument error, and the session must still work afterwards.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sorite_web::app::{Args, build, end_session};
use sorite_web::contract::COMMANDS;
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::{InvokeRequest, WebviewWindow, WebviewWindowBuilder};

/// Fields of each command's argument object, read from the generated
/// contract (the drift test keeps it equal to the Rust types).
fn argument_fields() -> Vec<(String, Vec<(String, String)>)> {
    let ts = include_str!("../../src/bridge/generated/contract.ts");
    let strip = |s: &str| {
        let mut out = String::new();
        let mut rest = s;
        while let Some(start) = rest.find("/**") {
            out.push_str(&rest[..start]);
            rest = rest[start..].split_once("*/").map_or("", |(_, r)| r);
        }
        out.push_str(rest);
        out
    };
    let ts = strip(ts);
    let types: Vec<(String, String)> = ts
        .split("export type ")
        .skip(1)
        .filter_map(|t| {
            let (name, body) = t.split_once(" = ")?;
            let body = body.trim();
            if body.starts_with("Record<symbol, never>") {
                return Some((name.trim().to_owned(), String::new()));
            }
            let body = body.strip_prefix('{')?;
            // The matching closing brace.
            let mut depth = 1;
            let end = body.char_indices().find_map(|(i, c)| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(i)
            })?;
            Some((name.trim().to_owned(), body[..end].to_owned()))
        })
        .collect();
    let commands = ts.split("export interface Commands {").nth(1).unwrap();
    commands
        .lines()
        .filter_map(|l| {
            let (cmd, rest) = l.trim().split_once(": { args: ")?;
            let args = rest.split(';').next()?.trim();
            let body = types
                .iter()
                .find(|(n, _)| n == args)
                .map(|(_, b)| b.clone())?;
            let fields = top_level(&body)
                .into_iter()
                .filter_map(|f| {
                    let (k, t) = f.split_once(':')?;
                    Some((k.trim().trim_matches('"').to_owned(), t.trim().to_owned()))
                })
                .collect();
            Some((cmd.to_owned(), fields))
        })
        .collect()
}

/// Splits `a: X, b: { c: Y, d: Z }, ` at top-level commas.
fn top_level(body: &str) -> Vec<String> {
    let (mut depth, mut cur, mut out) = (0i32, String::new(), Vec::new());
    for ch in body.chars() {
        match ch {
            '{' | '[' | '<' | '(' => depth += 1,
            '}' | ']' | '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_owned());
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

fn plausible(ty: &str, generation: &str, field: &str) -> Value {
    if field == "generation" {
        return json!(generation);
    }
    match ty {
        "string" => json!("1"),
        "number" | "bigint" => json!(1),
        "boolean" => json!(false),
        t if t.ends_with(" | null") => Value::Null,
        // A string union: its first member.
        t if t.starts_with('"') => json!(t.split('"').nth(1).unwrap_or_default()),
        t if t.starts_with("Array<") => json!([]),
        _ => Value::Null,
    }
}

/// Deterministic, so a failure reproduces.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() % items.len() as u64) as usize]
    }
}

fn hostile_values() -> Vec<Value> {
    let deep = (0..200).fold(json!(1), |v, _| json!([v]));
    vec![
        json!(""),
        json!("-1"),
        json!("18446744073709551616"),
        json!("1e3"),
        json!(" 1"),
        json!("\u{0}"),
        json!("\u{202e}\u{fffd}\u{10ffff}"),
        json!("%2e%2e"),
        json!("a".repeat(2 * 1024 * 1024)),
        json!(-1),
        json!(1.5),
        json!(1e300),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(true),
        json!({}),
        json!([1, 2, 3]),
        Value::Null,
        deep,
    ]
}

/// Commands whose plausible arguments end the process: only malformed
/// payloads are sent to them.
const MALFORMED_ONLY: &[&str] = &["quit"];

fn invoke(webview: &WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
    let (tx, rx) = mpsc::channel();
    let webview = webview.clone();
    let cmd_name = cmd.to_owned();
    let shown = {
        let t = body.to_string();
        t[..t.len().min(200)].to_owned()
    };
    let cmd = cmd.to_owned();
    std::thread::spawn(move || {
        let res = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd,
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: if cfg!(windows) {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                }
                .parse()
                .unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_owned(),
            },
        );
        let _ = tx.send(res.map(|b| b.deserialize::<Value>().unwrap_or(Value::Null)));
    });
    let started = Instant::now();
    rx.recv_timeout(Duration::from_secs(20))
        .unwrap_or_else(|e| {
            panic!(
                "every request is answered: {cmd_name} gave no answer after {:?} ({e}); payload {shown}",
                started.elapsed()
            )
        })
}

/// A refusal is a typed bridge error, or Tauri's own argument error.
fn refusal_shape(err: &Value) -> bool {
    err.as_str().is_some() || err.get("kind").and_then(Value::as_str).is_some()
}

#[test]
fn every_command_answers_malformed_and_hostile_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "alpha\n").unwrap();
    // Anything a command writes stays in the temporary directory.
    std::env::set_current_dir(dir.path()).unwrap();
    let app = build(
        mock_builder(),
        Args {
            path: Some(ws.clone()),
            config: Some(dir.path().join("config")),
            ..Args::default()
        },
        Instant::now(),
        |_| Ok(()),
    );
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let hello = invoke(&webview, "hello", json!({"args": {}})).expect("hello");
    let generation = hello["generation"].as_str().unwrap().to_owned();
    let opened = invoke(
        &webview,
        "open_document",
        json!({"args": {"generation": generation, "path": "a.txt", "request": null}}),
    );
    assert!(opened.is_ok(), "{opened:?}");

    let fields = argument_fields();
    let quit: Vec<&str> = fields
        .iter()
        .find(|(c, _)| c == "quit")
        .map(|(_, f)| f.iter().map(|(k, _)| k.as_str()).collect())
        .unwrap();
    assert_eq!(quit, ["generation", "force", "saveAll"], "contract parsed");
    let listed: Vec<&str> = fields.iter().map(|(c, _)| c.as_str()).collect();
    for cmd in COMMANDS {
        assert!(
            listed.contains(cmd),
            "{cmd}: arguments not found in the contract"
        );
    }
    let hostile = hostile_values();
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    let (mut sent, mut refused) = (0usize, 0usize);
    // The slowest answer per command, printed at the end: evidence for
    // backlog P2-8 (a one-off 20 s wait on macOS).
    let mut slowest: std::collections::BTreeMap<String, Duration> = Default::default();
    for (cmd, fields) in &fields {
        let base: serde_json::Map<String, Value> = fields
            .iter()
            .map(|(k, t)| (k.clone(), plausible(t, &generation, k)))
            .collect();
        let mut cases: Vec<Value> = vec![
            json!({}),
            json!({"args": null}),
            json!({"args": []}),
            json!({"args": "x"}),
            json!({"args": 7}),
            json!({"args": {"unknownField": 1}}),
        ];
        let malformed_only = MALFORMED_ONLY.contains(&cmd.as_str());
        if !malformed_only {
            // Tauri ignores unknown top-level keys: these arguments parse.
            cases.push(json!({"args": Value::Object(base.clone()), "extra": 1}));
        }
        let mut unknown = base.clone();
        unknown.insert("injected".into(), json!("<script>"));
        cases.push(json!({"args": unknown}));
        // The stale-session check comes first.
        if base.contains_key("generation") {
            let mut stale = base.clone();
            stale.insert("generation".into(), json!("0"));
            cases.push(json!({"args": stale}));
        }
        for key in base.keys() {
            let mut missing = base.clone();
            missing.remove(key);
            cases.push(json!({"args": missing}));
        }
        if !malformed_only {
            for key in base.keys().filter(|k| *k != "generation") {
                for value in &hostile {
                    let mut case = base.clone();
                    case.insert(key.clone(), value.clone());
                    cases.push(json!({"args": case}));
                }
            }
            // Several fields at once.
            for _ in 0..12 {
                let mut case = base.clone();
                for key in base.keys().filter(|k| *k != "generation") {
                    if rng.next().is_multiple_of(2) {
                        case.insert(key.clone(), rng.pick(&hostile).clone());
                    }
                }
                cases.push(json!({"args": case}));
            }
        }
        for body in cases {
            sent += 1;
            if std::env::var_os("FUZZ_TRACE").is_some() {
                let t = body.to_string();
                eprintln!("{cmd} {}", &t[..t.len().min(200)]);
            }
            let started = Instant::now();
            let answer = invoke(&webview, cmd, body.clone());
            let took = started.elapsed();
            let slow = slowest.entry(cmd.clone()).or_insert(Duration::ZERO);
            *slow = (*slow).max(took);
            match answer {
                Ok(_) => {}
                Err(err) => {
                    refused += 1;
                    let shown = err.to_string();
                    assert!(
                        refusal_shape(&err),
                        "{cmd}: unexpected error shape {}",
                        &shown[..shown.len().min(300)]
                    );
                    // Arguments that parse meet the stale-session check first.
                    if body["args"].get("generation") == Some(&json!("0")) && err.is_object() {
                        assert_eq!(err["kind"], json!("staleSession"), "{cmd}");
                    }
                }
            }
        }
    }
    // A command that is not in the contract is refused by Tauri.
    assert!(
        invoke(
            &webview,
            "plugin:fs|read_file",
            json!({"path": "/etc/hostname"})
        )
        .is_err()
    );
    assert!(invoke(&webview, "no_such_command", json!({})).is_err());
    eprintln!("{sent} payloads, {refused} refused");
    let mut ranked: Vec<_> = slowest.into_iter().collect();
    ranked.sort_by_key(|b| std::cmp::Reverse(b.1));
    for (cmd, took) in ranked.iter().take(5) {
        eprintln!("ipc_fuzz slowest: {cmd} {} ms", took.as_millis());
    }

    // The session still works, and the workspace file is untouched
    // unless a command wrote it through the core.
    let again = invoke(&webview, "hello", json!({"args": {}})).expect("hello after fuzzing");
    assert_eq!(again["generation"].as_str(), Some(generation.as_str()));
    let files = invoke(
        &webview,
        "list_files",
        json!({"args": {"generation": generation}}),
    );
    assert!(files.is_ok(), "{files:?}");
    end_session(app.handle());
}

/// Phase 3 001: requests over their command's size limit are refused with
/// a typed error before the command runs (so their arguments never wait in
/// the owner's queue), while a large edit under its own limit still works.
#[test]
fn oversized_requests_are_refused_before_their_command_runs() {
    use sorite_web::app::{MAX_REQUEST_BYTES, request_limit};

    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "alpha\n").unwrap();
    let app = build(
        mock_builder(),
        Args {
            path: Some(ws.clone()),
            config: Some(dir.path().join("config")),
            ..Args::default()
        },
        Instant::now(),
        |_| Ok(()),
    );
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let hello = invoke(&webview, "hello", json!({"args": {}})).expect("hello");
    let generation = hello["generation"].as_str().unwrap().to_owned();
    let opened = invoke(
        &webview,
        "open_document",
        json!({"args": {"generation": generation, "path": "a.txt", "request": null}}),
    )
    .expect("open");
    let doc = opened["doc"].as_str().unwrap().to_owned();
    let revision = opened["state"]["revision"].as_str().unwrap().to_owned();

    // An ordinary command with a 2 MiB string: refused as too large.
    assert_eq!(request_limit("find_in_document"), MAX_REQUEST_BYTES);
    let huge = "x".repeat(2 * MAX_REQUEST_BYTES);
    let refused = invoke(
        &webview,
        "close_document",
        json!({"args": {"generation": generation, "doc": huge}}),
    )
    .unwrap_err();
    assert_eq!(refused["kind"], json!("invalid"), "{refused}");
    assert_eq!(refused["detail"], json!("request too large"));

    // A 2 MiB paste is a normal edit: accepted and applied.
    let paste = "p".repeat(2 * MAX_REQUEST_BYTES);
    let synced = invoke(
        &webview,
        "sync_document",
        json!({"args": {
            "generation": generation,
            "doc": doc,
            "base": revision,
            "txn": "t1",
            "updates": [{
                "changes": [{"from": 0, "to": 0, "insert": paste}],
                "hint": "standalone",
                "seal": true,
                "selection": null,
            }],
        }}),
    )
    .expect("a large edit under the sync limit is applied");
    assert_eq!(
        synced["status"],
        json!("applied"),
        "{}",
        &synced.to_string()[..200]
    );

    // Over the sync limit: refused before it is queued.
    let too_big = "q".repeat(request_limit("sync_document") + 1);
    let refused = invoke(
        &webview,
        "sync_document",
        json!({"args": {
            "generation": generation,
            "doc": doc,
            "base": "0",
            "txn": "t2",
            "updates": [{
                "changes": [{"from": 0, "to": 0, "insert": too_big}],
                "hint": "standalone",
                "seal": true,
                "selection": null,
            }],
        }}),
    )
    .unwrap_err();
    assert_eq!(refused["detail"], json!("request too large"));

    // The session still answers.
    assert!(invoke(&webview, "hello", json!({"args": {}})).is_ok());
    end_session(app.handle());
}

/// Tagged input enums refuse fields they do not know (serde
/// `deny_unknown_fields`). The TypeScript generator does not model that
/// attribute on enums, so this guards it directly.
#[test]
fn tagged_inputs_refuse_unknown_fields() {
    fn check<T: serde::de::DeserializeOwned>(name: &str, good: Value) {
        assert!(
            serde_json::from_value::<T>(good.clone()).is_ok(),
            "{name}: {good}"
        );
        let mut bad = good;
        bad.as_object_mut()
            .unwrap()
            .insert("extra".into(), json!(1));
        assert!(
            serde_json::from_value::<T>(bad).is_err(),
            "{name} accepted an extra field"
        );
    }
    check::<sorite_web::debug::WireDebugTarget>(
        "WireDebugTarget",
        json!({"kind": "program", "project": "p", "path": "a.py"}),
    );
    check::<sorite_web::history::WireResourceOp>(
        "WireResourceOp",
        json!({"kind": "move", "from": "a", "to": "b"}),
    );
    check::<sorite_web::terminal::WireTermInput>(
        "WireTermInput",
        json!({"kind": "text", "text": "x"}),
    );
    check::<sorite_web::semantics::WireSemanticRequest>(
        "WireSemanticRequest",
        json!({"kind": "hover", "at": 1}),
    );
    check::<sorite_web::semantics::WireSemanticAction>(
        "WireSemanticAction",
        json!({"kind": "select", "delta": 1}),
    );
    check::<sorite_web::navigation::WireLocationAction>(
        "WireLocationAction",
        json!({"kind": "open", "index": 0}),
    );
}
