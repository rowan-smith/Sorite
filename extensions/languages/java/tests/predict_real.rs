//! Java predictions checked against a real JVM (task 020).
//!
//! Each case is a method whose parameters stand for the locals a debugger
//! would show when paused on its first statement. The prediction is made
//! from the source and those values alone, then the same method runs on
//! the JVM with the same arguments, and the outcome (the value returned or
//! the exception thrown) must match. A stepped comparison through
//! java-debug is not possible: the released plugin (0.53.1) listens on all
//! interfaces and Sorite refuses it (ADR 0066 amendments).
//!
//! Needs `java` (JDK 11 or later, for single-file launch) on PATH. Opt-in:
//! `cargo test -p ide-lang-java --test predict_real -- --ignored`.

use std::process::Command;
use std::sync::Arc;

use ide_language_api::predict::testing::input;
use ide_language_api::predict::{IntType, PredictEnd, Value};
use ide_language_api::prelude::{CancelToken, LanguageProvider, ProviderRole};

struct Case {
    ret: &'static str,
    /// (type, name, value) of each parameter.
    params: &'static [(&'static str, &'static str, &'static str)],
    body: &'static str,
}

const fn case(
    ret: &'static str,
    params: &'static [(&'static str, &'static str, &'static str)],
    body: &'static str,
) -> Case {
    Case { ret, params, body }
}

const CASES: &[Case] = &[
    case(
        "long",
        &[("int", "a", "7")],
        "var b = a * 2 - 1; if (b > 10) return b / 3; else { int c = b % 4; return c; }",
    ),
    case(
        "long",
        &[("int", "a", "-3")],
        "var b = a * 2 - 1; if (b > 10) return b / 3; else { int c = b % 4; return c; }",
    ),
    case(
        "long",
        &[("int", "a", "2147483647")],
        "int b = a + 1; return b;",
    ),
    case(
        "long",
        &[("int", "a", "65536")],
        "long b = a * a; return b;",
    ),
    case(
        "long",
        &[("int", "a", "65536")],
        "long b = a * 65536L; return b;",
    ),
    case("long", &[], "int b = 2147483647 + 1; return b;"),
    case("long", &[("int", "a", "2147483647")], "a++; return a;"),
    case("long", &[("byte", "b", "127")], "b += 1; return b;"),
    case("long", &[("short", "s", "20000")], "s *= 3; return s;"),
    case(
        "long",
        &[("int", "a", "200")],
        "int x = (byte) a; return x;",
    ),
    case(
        "long",
        &[("long", "a", "4294967301")],
        "int x = (int) a; return x;",
    ),
    case("long", &[], "byte c = 100; short d = -300; return c + d;"),
    case(
        "long",
        &[("int", "a", "1"), ("int", "z", "0")],
        "return a / z;",
    ),
    case(
        "long",
        &[("long", "a", "1"), ("long", "z", "0")],
        "return a % z;",
    ),
    case(
        "long",
        &[("int", "a", "-2147483648"), ("int", "z", "-1")],
        "return a / z;",
    ),
    case(
        "long",
        &[("int", "a", "-2147483648"), ("int", "z", "-1")],
        "return a % z;",
    ),
    case("long", &[("int", "a", "1")], "return a << 33;"),
    case("long", &[("long", "a", "1")], "return a << 33;"),
    case("long", &[("int", "a", "-8")], "return a >> 1;"),
    case("long", &[("int", "a", "-1")], "return a >>> 28;"),
    case("long", &[("long", "a", "-1")], "return a >>> 60;"),
    case(
        "long",
        &[("int", "a", "1"), ("long", "d", "32")],
        "return a << d;",
    ),
    case("long", &[], "long x = 0xFFFFFFFF; return x;"),
    case("long", &[], "long x = 017 + 0b101 + 0x7fff_ffff; return x;"),
    case("long", &[], "long x = -2147483648; return x;"),
    case("long", &[], "long x = -9223372036854775808L; return x;"),
    case("long", &[("int", "a", "4")], "int x; x = a + 1; return x;"),
    case("long", &[("int", "a", "-5")], "return -a + ~a;"),
    case(
        "long",
        &[("long", "a", "-9223372036854775808")],
        "return -a;",
    ),
    case(
        "boolean",
        &[("int", "a", "3"), ("boolean", "f", "true")],
        "boolean ok = a > 2 & !f | a == 3; return ok ^ f;",
    ),
    case("boolean", &[("String", "s", "null")], "return s == null;"),
    case(
        "long",
        &[("String", "s", "null")],
        "int n = s.length(); return n;",
    ),
    case(
        "long",
        &[("String", "s", "null")],
        "String t = s.trim(); return 0;",
    ),
    case(
        "long",
        &[("int", "a", "10")],
        "if (a > 5) { a -= 20; if (a < 0) return a * a; } return a;",
    ),
];

fn prediction() -> Arc<dyn LanguageProvider> {
    ide_lang_java::providers()
        .into_iter()
        .find(|p| p.roles().contains(&ProviderRole::Prediction))
        .expect("Java prediction provider")
}

#[test]
#[ignore = "requires a JDK on PATH"]
fn predictions_match_what_the_jvm_does() {
    let provider = prediction();
    let mut source = String::from("public class Cases {\n");
    let mut expected = Vec::new();
    for (i, case) in CASES.iter().enumerate() {
        let params: Vec<String> = case
            .params
            .iter()
            .map(|(ty, name, _)| format!("{ty} {name}"))
            .collect();
        source.push_str(&format!(
            "  static {} f{i}({}) {{\n",
            case.ret,
            params.join(", ")
        ));
        // The paused line: the body's first statement.
        let line = u32::try_from(source.lines().count() + 1).unwrap();
        source.push_str(&format!("    {}\n  }}\n", case.body));
        let locals: Vec<(&str, Value)> = case
            .params
            .iter()
            .map(|(ty, name, value)| {
                let value = provider
                    .prediction_value("java", Some(ty), value)
                    .unwrap_or_else(|e| panic!("case {i}: {e}"));
                (*name, value)
            })
            .collect();
        let mut text = source.clone();
        text.push_str("}\n");
        let result = provider
            .predict(&input(&text, line, &locals), &CancelToken::new())
            .unwrap();
        let outcome = match result.end {
            PredictEnd::Returns {
                value: Some(value), ..
            } => format!("returns {value}"),
            PredictEnd::Fails { message, .. } => {
                let class = message.split(':').next().unwrap_or("").to_owned();
                format!("fails {class}")
            }
            other => panic!("case {i} ({}): not predicted: {other:?}", case.body),
        };
        expected.push(outcome);
    }
    source.push_str("  public static void main(String[] args) {\n");
    for (i, case) in CASES.iter().enumerate() {
        let args: Vec<String> = case
            .params
            .iter()
            .map(|(ty, _, value)| match *ty {
                "long" => format!("{value}L"),
                "byte" | "short" => format!("({ty}) {value}"),
                "String" => "(String) null".into(),
                _ if *value == "-2147483648" => "Integer.MIN_VALUE".into(),
                _ => (*value).into(),
            })
            .map(|a| {
                if a == "-9223372036854775808L" {
                    "Long.MIN_VALUE".into()
                } else {
                    a
                }
            })
            .collect();
        source.push_str(&format!(
            "    try {{ System.out.println(\"returns \" + f{i}({})); }} catch (Throwable t) {{ System.out.println(\"fails \" + t.getClass().getName()); }}\n",
            args.join(", ")
        ));
    }
    source.push_str("  }\n}\n");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Cases.java");
    std::fs::write(&file, &source).unwrap();
    let out = Command::new("java")
        .arg(&file)
        .env_remove("JAVA_TOOL_OPTIONS")
        .output()
        .expect("java on PATH");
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
        assert_eq!(predicted, ran, "case {i}: {}", CASES[i].body);
    }
    // The cases cover both ends.
    assert!(
        expected
            .iter()
            .any(|e| e.starts_with("fails java.lang.Arith"))
    );
    assert!(
        expected
            .iter()
            .any(|e| e.starts_with("fails java.lang.NullP"))
    );
}

#[test]
fn literal_types_are_what_the_debugger_reports() {
    // `prediction_value` reads java-debug's primitive types exactly.
    let provider = prediction();
    assert_eq!(
        provider.prediction_value("java", Some("short"), "-300"),
        Ok(Value::Int {
            value: -300,
            ty: IntType::fixed(true, 16)
        })
    );
}
