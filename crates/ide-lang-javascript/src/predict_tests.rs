use std::path::PathBuf;

use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, int, unreachable};

fn run_in(path: &str, source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    let mut i = input(source, line, locals);
    i.path = PathBuf::from(path);
    predict(&i, &CancelToken::new())
}

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    run_in("main.js", source, line, locals)
}

fn end(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictEnd {
    run(source, line, locals).end
}

fn n(value: i128) -> Value {
    int(value, NUMBER)
}

fn returns(line: u32, value: &str) -> PredictEnd {
    PredictEnd::Returns {
        line,
        value: Some(value.into()),
    }
}

/// `body` as the statements of `function f()`, starting on line 2.
fn function(body: &str) -> String {
    format!("function f() {{\n{body}\n}}\n")
}

fn unknown_because(result: PredictEnd, why: &str) {
    match result {
        PredictEnd::Unknown { reason, .. } => assert!(reason.contains(why), "{reason}"),
        other => panic!("expected unknown ({why}), got {other:?}"),
    }
}

const FUNCTION: &str = "function classify(a) {
  const b = a * 2 - 1;
  if (b > 10)
    return b / 3;
  else {
    let c = b % 4;
    return c;
  }
}
";

#[test]
fn assignment_branch_and_return() {
    let r = run(FUNCTION, 2, &[("a", n(5))]);
    assert_eq!(
        assigned(&r),
        [("b".to_string(), "9".to_string()), ("c".into(), "1".into())]
    );
    assert_eq!(conditions(&r), [(3, false)]);
    assert_eq!(unreachable(&r), [(4, 4)]);
    assert_eq!(r.end, returns(7, "1"));
    // 13 / 3 is a fraction: not held.
    unknown_because(end(FUNCTION, 2, &[("a", n(7))]), "fraction");
    // -7 % 4 is -3 (the dividend's sign); -8 % 4 would be -0.
    assert_eq!(end(FUNCTION, 2, &[("a", n(-3))]), returns(7, "-3"));
    let src = function("  return a % 4;");
    unknown_because(end(&src, 2, &[("a", n(-8))]), "-0");
}

#[test]
fn numbers_stay_exact_or_stop() {
    let src = function("  return a + 1;");
    let max = 1i128 << 53;
    assert_eq!(
        end(&src, 2, &[("a", n(max - 1))]),
        returns(2, &max.to_string())
    );
    unknown_because(end(&src, 2, &[("a", n(max))]), "exact");
    let src = function("  return a / b;");
    unknown_because(end(&src, 2, &[("a", n(1)), ("b", n(0))]), "Infinity");
    assert_eq!(
        end(&src, 2, &[("a", n(-12)), ("b", n(4))]),
        returns(2, "-3")
    );
    unknown_because(end(&src, 2, &[("a", n(0)), ("b", n(-4))]), "-0");
    let src = function("  return a * b;");
    unknown_because(end(&src, 2, &[("a", n(0)), ("b", n(-4))]), "-0");
    let src = function("  return -a;");
    unknown_because(end(&src, 2, &[("a", n(0))]), "-0");
    for literal in ["1.5", "1e3", "5n", "017", "9007199254740993"] {
        let src = function(&format!("  return {literal};"));
        assert!(
            matches!(end(&src, 2, &[]), PredictEnd::Unknown { .. }),
            "{literal}"
        );
    }
    let src = function("  return 0x10 + 0o10 + 0b10 + 1_000;");
    assert_eq!(end(&src, 2, &[]), returns(2, "1026"));
}

#[test]
fn bitwise_operators_use_32_bit_integers() {
    for (expr, value) in [
        ("a | 0", "-2147483648"),
        ("a << 1", "0"),
        ("a >> 31", "-1"),
        ("a >>> 0", "2147483648"),
        ("~a", "2147483647"),
        ("1 << 33", "2"),
        ("-1 >>> 28", "15"),
        ("a ^ -1", "2147483647"),
    ] {
        let src = function(&format!("  return {expr};"));
        assert_eq!(
            end(&src, 2, &[("a", n(1 << 31))]),
            returns(2, value),
            "{expr}"
        );
    }
}

#[test]
fn equality_truthiness_and_operands() {
    for (expr, value) in [
        ("a === 1", "true"),
        ("a === true", "false"),
        ("a == null", "false"),
        ("x == null", "true"),
        ("x === null", "true"),
        ("a !== 2", "true"),
        ("a && 5", "5"),
        ("0 || a", "1"),
        ("x ?? a", "1"),
        ("a ?? 7", "1"),
        ("!x", "true"),
        ("x ? 1 : 2", "2"),
        ("a > 0 ? a + 1 : 0", "2"),
    ] {
        let src = function(&format!("  return {expr};"));
        assert_eq!(
            end(&src, 2, &[("a", n(1)), ("x", Value::Null)]),
            returns(2, value),
            "{expr}"
        );
    }
    // Coercion between types is never guessed.
    for expr in ["a == true", "a + true", "x + 1", "a < x", "-x"] {
        let src = function(&format!("  return {expr};"));
        unknown_because(end(&src, 2, &[("a", n(1)), ("x", Value::Null)]), "converts");
    }
    // An unknown right side matters only when it is evaluated.
    let src = function("  const ok = a > 0 && check(a);\n  return 0;");
    assert_eq!(end(&src, 2, &[("a", n(0))]), returns(3, "0"));
    unknown_because(end(&src, 2, &[("a", n(1))]), "calls");
}

#[test]
fn null_property_reads_throw() {
    let src = function("  const n = s.length;\n  return n;");
    assert_eq!(
        end(&src, 2, &[("s", Value::Null)]),
        PredictEnd::Fails {
            line: 2,
            message: "TypeError: Cannot read properties of null (reading 'length')".into()
        }
    );
    let src = function("  s.trim(other());");
    assert!(matches!(
        end(&src, 2, &[("s", Value::Null)]),
        PredictEnd::Fails { .. }
    ));
    // Optional chaining yields undefined; a non-null receiver may have a
    // getter or be a proxy.
    let src = function("  const n = s?.length;");
    assert!(matches!(
        end(&src, 2, &[("s", Value::Null)]),
        PredictEnd::Unknown { .. }
    ));
    unknown_because(
        end(&function("  const n = a.b;"), 2, &[("a", n(1))]),
        "getters",
    );
}

#[test]
fn block_scopes_and_constants() {
    // The inner `a` ends with its block; the outer one comes back.
    let src = function("  let a = 1;\n  {\n    let a = 2;\n    a += 5;\n  }\n  return a;");
    let r = run(&src, 2, &[]);
    assert_eq!(
        assigned(&r),
        [
            ("a".into(), "1".into()),
            ("a".into(), "2".into()),
            ("a".into(), "7".into())
        ]
    );
    assert_eq!(r.end, returns(7, "1"));
    // Reading a `let` before its declaration throws: not predicted.
    let src = function("  let a = 1;\n  {\n    a = 3;\n    let a = 2;\n  }\n  return a;");
    assert!(matches!(
        end(&src, 2, &[]),
        PredictEnd::Unknown { line: 4, .. }
    ));
    // Paused inside a block: leaving it, the outer binding is not known.
    let src = function("  let a = 1;\n  {\n    let a = 2;\n    a++;\n  }\n  return a;");
    assert!(matches!(
        end(&src, 5, &[("a", n(2))]),
        PredictEnd::Unknown { line: 7, .. }
    ));
    // A const is never assigned; `var` redeclared keeps its value.
    let src = function("  c = 2;\n  const c = 1;");
    unknown_because(end(&src, 2, &[("c", n(1))]), "constant");
    let src = function("  var v = 4;\n  var v;\n  return v;");
    assert_eq!(end(&src, 2, &[]), returns(4, "4"));
    let src = function("  let u;\n  u ??= 3;\n  return u;");
    unknown_because(end(&src, 2, &[]), "undefined");
    let src = function("  let u = null;\n  u ??= 3;\n  u ||= 9;\n  return u;");
    assert_eq!(end(&src, 2, &[]), returns(5, "3"));
}

#[test]
fn typescript_scripts_and_unsupported() {
    let src =
        "function f(a: number): number {\n  const b = (a as number) * 3;\n  return b! + 1;\n}\n";
    let r = run_in("main.ts", src, 2, &[("a", n(2))]);
    assert_eq!(r.end, returns(3, "7"));
    let src =
        "const f = (a: number) => {\n  let b: number = a << 2;\n  return b satisfies number;\n};\n";
    assert_eq!(
        run_in("main.tsx", src, 2, &[("a", n(1))]).end,
        returns(3, "4")
    );
    // Top-level script statements.
    let src = "let a = 2;\nlet b = a * 3;\nconsole.log(b);\n";
    let r = run(src, 1, &[]);
    assert_eq!(
        assigned(&r),
        [("a".into(), "2".into()), ("b".into(), "6".into())]
    );
    unknown_because(r.end, "calls");
    let src = "let a = 2;\n";
    assert_eq!(end(src, 1, &[]), PredictEnd::EndOfCode { line: 1 });
    for (body, why) in [
        ("  while (a > 0) { }", "loops"),
        ("  const s = 'x';", "strings"),
        ("  const t = typeof a;", "typeof"),
        ("  const u = undefined;", "undefined"),
        ("  const [p] = a;", "destructuring"),
        ("  const y = z;", "not a local"),
    ] {
        unknown_because(end(&function(body), 2, &[("a", n(1))]), why);
    }
    // Generators and `with` are not plain code.
    let src = "function* g() {\n  let a = 1;\n}\n";
    assert!(matches!(end(src, 2, &[]), PredictEnd::Unknown { .. }));
    let src = "function f(o) {\n  with (o) {\n    let a = 1;\n  }\n}\n";
    assert!(matches!(end(src, 3, &[]), PredictEnd::Unknown { .. }));
    // Paused in a loop body.
    let src = function("  for (;;) {\n    let a = 1;\n  }");
    unknown_because(end(&src, 3, &[]), "loop");
}

#[test]
fn js_debug_values_are_validated() {
    let p = JsPrediction::new();
    assert_eq!(
        p.prediction_value("pwa-node", Some("number"), "-7"),
        Ok(n(-7))
    );
    assert_eq!(
        p.prediction_value("pwa-node", Some("boolean"), "true"),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        p.prediction_value("pwa-node", Some("object"), "null"),
        Ok(Value::Null)
    );
    for (ty, value) in [
        ("number", "1.5"),
        ("number", "-0"),
        ("number", "1e+21"),
        ("number", "9007199254740993"),
        ("number", "NaN"),
        ("string", "'7'"),
        ("object", "{a: 1}"),
        ("bigint", "5n"),
        ("undefined", "undefined"),
    ] {
        assert!(
            p.prediction_value("pwa-node", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
    assert!(p.prediction_value("java", Some("number"), "1").is_err());
    assert!(p.prediction_value("pwa-node", None, "1").is_err());
}
