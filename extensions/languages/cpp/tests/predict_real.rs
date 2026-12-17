//! C and C++ predictions checked against compiled programs (task 020).
//!
//! Each case is a function whose parameters stand for the locals a
//! debugger would show when paused on its first statement. The prediction
//! is made from the source and those values alone; then the same function
//! is compiled with the undefined-behaviour sanitizer (so a prediction that
//! relied on undefined behaviour would abort the run) and called with the
//! same arguments, and the value it returns must match. The stepped
//! comparison through lldb-dap is in `ide-core/tests/debug_real.rs`.
//!
//! Needs `c++` and `cc` (GCC or Clang with UBSan) on PATH, or other
//! compilers named by `PREDICT_CXX` and `PREDICT_CC` (Windows CI: LLVM's
//! Clang, since MinGW GCC ships no UBSan runtime). Opt-in:
//! `cargo test -p ide-lang-cpp --test predict_real -- --ignored`.

use std::process::Command;
use std::sync::Arc;

use ide_language_api::predict::testing::input;
use ide_language_api::predict::{PredictEnd, Value};
use ide_language_api::prelude::{CancelToken, LanguageProvider, ProviderRole};

/// Extra flags: `PREDICT_FLAGS` (split on spaces; Windows CI points the
/// linker at Clang's own sanitizer runtime, which MSVC's library folder
/// would otherwise shadow), and on Windows the DLL C runtime that Clang's
/// UBSan runtime is built for.
fn platform_flags() -> Vec<String> {
    let mut flags: Vec<String> = std::env::var("PREDICT_FLAGS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if cfg!(windows) {
        flags.push("-fms-runtime-lib=dll".into());
    }
    flags
}

/// The compiler named by `var`, else `default` from PATH.
fn compiler(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

type Param = (&'static str, &'static str, &'static str);

/// (return type, parameters as (type, name, value), body).
const CASES: &[(&str, &[Param], &str)] = &[
    (
        "int",
        &[("int", "a", "9"), ("int", "b", "2")],
        "int c = a * 2 - b; if (c > 10) { return c / 3; } int d = c % 4; return d;",
    ),
    (
        "int",
        &[("int", "a", "-3"), ("int", "b", "1")],
        "int c = a * 2 - b; if (c > 10) { return c / 3; } int d = c % 4; return d;",
    ),
    (
        "unsigned long long",
        &[("unsigned int", "a", "0")],
        "unsigned u = a - 1; return u;",
    ),
    (
        "unsigned long long",
        &[("unsigned int", "a", "2147483648")],
        "return a * 2u;",
    ),
    ("int", &[("int", "a", "-1")], "int b = a < 1u; return b;"),
    (
        "int",
        &[("unsigned short", "s", "65535")],
        "int x = s + 1; return x;",
    ),
    (
        "int",
        &[],
        "unsigned char c = 300; short d = -5; return c + d;",
    ),
    (
        "unsigned long long",
        &[("int", "a", "-2")],
        "unsigned x = (unsigned) a; return x;",
    ),
    (
        "unsigned long long",
        &[("unsigned int", "u", "0")],
        "return ~u;",
    ),
    (
        "unsigned long long",
        &[("unsigned int", "a", "4294967295")],
        "return a >> 1;",
    ),
    (
        "int",
        &[("long long", "a", "-1"), ("unsigned long long", "b", "0")],
        "return a + b > 0;",
    ),
    ("unsigned long long", &[], "return 0xFFFFFFFF + 1;"),
    ("long long", &[], "return 2147483648 + 1;"),
    ("long long", &[], "return 0x10 + 017 + 0b101 + 1'000;"),
    (
        "bool",
        &[("int", "a", "3")],
        "bool ok = a > 1 && a < 5; return ok;",
    ),
    ("unsigned char", &[("int", "a", "257")], "return a;"),
    ("bool", &[("int", "a", "7")], "return a;"),
    ("int", &[], "int a = 1; { int a = 2; a += 5; } return a;"),
    ("int", &[("int", "a", "1")], "return a << 30;"),
    (
        "int",
        &[("int", "a", "-7"), ("int", "b", "2")],
        "return a / b + a % b;",
    ),
    (
        "int",
        &[("short", "s", "-3"), ("bool", "f", "true")],
        "s *= 4; if (!f) return 0; else s -= f; return s;",
    ),
    (
        "long long",
        &[
            ("long long", "a", "9223372036854775807"),
            ("int", "b", "-1"),
        ],
        "return a & b ^ 5 | 2;",
    ),
];

fn prediction() -> Arc<dyn LanguageProvider> {
    ide_lang_cpp::providers()
        .into_iter()
        .find(|p| p.roles().contains(&ProviderRole::Prediction))
        .expect("C++ prediction provider")
}

fn render(ret: &str, value: &str) -> String {
    match (ret, value) {
        ("bool", "true") => "1".into(),
        ("bool", "false") => "0".into(),
        _ => value.into(),
    }
}

#[test]
#[ignore = "requires a C++ compiler with UBSan"]
fn predictions_match_the_compiled_program() {
    let provider = prediction();
    let mut source = String::from("#include <cstdio>\n");
    let mut expected = Vec::new();
    for (i, (ret, params, body)) in CASES.iter().enumerate() {
        let list: Vec<String> = params
            .iter()
            .map(|(ty, name, _)| format!("{ty} {name}"))
            .collect();
        source.push_str(&format!("{ret} f{i}({}) {{\n", list.join(", ")));
        let line = u32::try_from(source.lines().count() + 1).unwrap();
        source.push_str(&format!("  {body}\n}}\n"));
        let locals: Vec<(&str, Value)> = params
            .iter()
            .map(|(ty, name, value)| {
                let value = provider
                    .prediction_value("lldb-dap", Some(ty), value)
                    .unwrap_or_else(|e| panic!("case {i}: {e}"));
                (*name, value)
            })
            .collect();
        let mut stop = input(&source, line, &locals);
        stop.path = "cases.cpp".into();
        let result = provider.predict(&stop, &CancelToken::new()).unwrap();
        match result.end {
            PredictEnd::Returns {
                value: Some(value), ..
            } => expected.push(render(ret, &value)),
            other => panic!("case {i} ({body}): not predicted: {other:?}"),
        }
    }
    source.push_str("int main() {\n");
    for (i, (_, params, _)) in CASES.iter().enumerate() {
        let args: Vec<String> = params
            .iter()
            .map(|(ty, _, value)| match *ty {
                "long long" => format!("{value}LL"),
                "unsigned long long" => format!("{value}ULL"),
                "unsigned int" => format!("{value}u"),
                "bool" => (*value).into(),
                _ => format!("({ty}) {value}"),
            })
            .collect();
        source.push_str(&format!(
            "  std::printf(\"%s\\n\", std::to_string(f{i}({})).c_str());\n",
            args.join(", ")
        ));
    }
    source.push_str("}\n");
    let source = source.replace(
        "#include <cstdio>\n",
        "#include <cstdio>\n#include <string>\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cases.cpp");
    let exe = dir
        .path()
        .join(format!("cases{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&file, &source).unwrap();
    let compiled = Command::new(compiler("PREDICT_CXX", "c++"))
        .args([
            "-std=c++17",
            "-O0",
            "-fsanitize=undefined",
            "-fno-sanitize-recover=all",
        ])
        .args(platform_flags())
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("c++ on PATH");
    assert!(
        compiled.status.success(),
        "{}\n{source}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let actual: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(actual.len(), CASES.len(), "{actual:?}");
    for (i, (predicted, ran)) in expected.iter().zip(&actual).enumerate() {
        assert_eq!(predicted, ran, "case {i}: {}", CASES[i].2);
    }
}

#[test]
#[ignore = "requires a C compiler with UBSan"]
fn c_comparisons_are_ints() {
    let provider = prediction();
    let source = "int f(int a) {\n  int ok = (a > 1) + (a > 2);\n  return ok * 10 + !a;\n}\n#include <stdio.h>\nint main(void) { printf(\"%d\\n\", f(5)); return 0; }\n";
    let five = provider
        .prediction_value("lldb-dap", Some("int"), "5")
        .unwrap();
    let mut stop = input(source, 2, &[("a", five)]);
    stop.path = "cases.c".into();
    let result = provider.predict(&stop, &CancelToken::new()).unwrap();
    let PredictEnd::Returns {
        value: Some(value), ..
    } = result.end
    else {
        panic!("{result:?}")
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cases.c");
    let exe = dir
        .path()
        .join(format!("cases{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&file, source).unwrap();
    let compiled = Command::new(compiler("PREDICT_CC", "cc"))
        .args([
            "-std=c11",
            "-fsanitize=undefined",
            "-fno-sanitize-recover=all",
        ])
        .args(platform_flags())
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc on PATH");
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), value);
}
