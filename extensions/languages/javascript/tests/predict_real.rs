//! JavaScript predictions checked against Node.js (task 020).
//!
//! Each case is a function whose parameters stand for the locals a
//! debugger would show when paused on its first statement. The prediction
//! is made from the source and those values alone, then the same function
//! runs in Node.js with the same arguments, and the outcome (the value
//! returned, or the error thrown with its message) must match.
//!
//! Needs `node` on PATH. Opt-in:
//! `cargo test -p ide-lang-javascript --test predict_real -- --ignored`.

use std::process::Command;
use std::sync::Arc;

use ide_language_api::predict::testing::input;
use ide_language_api::predict::{PredictEnd, Value};
use ide_language_api::prelude::{CancelToken, LanguageProvider, ProviderRole};

type Param = (&'static str, &'static str, &'static str);

/// (parameters as (debugger type, name, value), body).
const CASES: &[(&[Param], &str)] = &[
    (
        &[("number", "a", "5")],
        "const b = a * 2 - 1; if (b > 10) return b / 3; else { let c = b % 4; return c; }",
    ),
    (
        &[("number", "a", "-3")],
        "const b = a * 2 - 1; if (b > 10) return b / 3; else { let c = b % 4; return c; }",
    ),
    (&[("number", "a", "9007199254740991")], "return a + 1;"),
    (
        &[("number", "a", "-12"), ("number", "b", "4")],
        "return a / b;",
    ),
    (&[("number", "a", "2147483648")], "return a | 0;"),
    (&[("number", "a", "2147483648")], "return a << 1;"),
    (&[("number", "a", "2147483648")], "return a >> 31;"),
    (&[("number", "a", "-1")], "return a >>> 0;"),
    (&[("number", "a", "2147483648")], "return ~a;"),
    (&[], "return 1 << 33;"),
    (&[], "return -1 >>> 28;"),
    (&[], "return 0x10 + 0o10 + 0b10 + 1_000;"),
    (
        &[("number", "a", "-7"), ("number", "b", "3")],
        "return a % b;",
    ),
    (&[("number", "a", "1")], "return a === true;"),
    (
        &[("number", "a", "1"), ("object", "x", "null")],
        "return x == null;",
    ),
    (&[("number", "a", "0")], "return a == null;"),
    (&[("number", "a", "1")], "return a && 5;"),
    (&[("number", "a", "1")], "return 0 || a;"),
    (
        &[("number", "a", "1"), ("object", "x", "null")],
        "return x ?? a;",
    ),
    (&[("object", "x", "null")], "return x ? 1 : 2;"),
    (
        &[("number", "a", "0")],
        "const ok = a > 0 && check(a); return 0;",
    ),
    (&[], "let a = 1; { let a = 2; a += 5; } return a;"),
    (&[], "var v = 4; var v; return v;"),
    (&[], "let u = null; u ??= 3; u ||= 9; return u;"),
    (
        &[("boolean", "f", "true")],
        "let r = 0; if (!f) r = 1; else if (f) r = 2; return r;",
    ),
    (&[("object", "s", "null")], "const n = s.length; return n;"),
    (&[("object", "s", "null")], "s.trim(other()); return 0;"),
];

fn prediction() -> Arc<dyn LanguageProvider> {
    ide_lang_javascript::providers()
        .into_iter()
        .find(|p| p.roles().contains(&ProviderRole::Prediction))
        .expect("JavaScript prediction provider")
}

#[test]
#[ignore = "requires node on PATH"]
fn predictions_match_what_node_does() {
    let provider = prediction();
    let mut source = String::from("'use strict';\n");
    let mut expected = Vec::new();
    for (i, (params, body)) in CASES.iter().enumerate() {
        let names: Vec<&str> = params.iter().map(|(_, name, _)| *name).collect();
        source.push_str(&format!("function f{i}({}) {{\n", names.join(", ")));
        let line = u32::try_from(source.lines().count() + 1).unwrap();
        source.push_str(&format!("  {body}\n}}\n"));
        let locals: Vec<(&str, Value)> = params
            .iter()
            .map(|(ty, name, value)| {
                let value = provider
                    .prediction_value("pwa-node", Some(ty), value)
                    .unwrap_or_else(|e| panic!("case {i}: {e}"));
                (*name, value)
            })
            .collect();
        let mut stop = input(&source, line, &locals);
        stop.path = "cases.js".into();
        let result = provider.predict(&stop, &CancelToken::new()).unwrap();
        expected.push(match result.end {
            PredictEnd::Returns {
                value: Some(value), ..
            } => format!("returns {value}"),
            PredictEnd::Fails { message, .. } => format!("fails {message}"),
            other => panic!("case {i} ({body}): not predicted: {other:?}"),
        });
    }
    for (i, (params, _)) in CASES.iter().enumerate() {
        let args: Vec<&str> = params.iter().map(|(_, _, value)| *value).collect();
        source.push_str(&format!(
            "try {{ console.log('returns ' + String(f{i}({}))); }} catch (e) {{ console.log('fails ' + e.name + ': ' + e.message); }}\n",
            args.join(", ")
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cases.js");
    std::fs::write(&file, &source).unwrap();
    let out = Command::new("node")
        .arg(&file)
        .output()
        .expect("node on PATH");
    assert!(
        out.status.success(),
        "{}\n{source}",
        String::from_utf8_lossy(&out.stderr)
    );
    let actual: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(actual.len(), CASES.len(), "{actual:?}");
    for (i, (predicted, ran)) in expected.iter().zip(&actual).enumerate() {
        assert_eq!(predicted, ran, "case {i}: {}", CASES[i].1);
    }
    assert!(expected.iter().any(|e| e.starts_with("fails TypeError")));
}
