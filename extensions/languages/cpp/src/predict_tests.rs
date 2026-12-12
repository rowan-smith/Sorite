use std::path::PathBuf;

use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, int, unreachable};

fn run_in(path: &str, source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    let mut i = input(source, line, locals);
    i.path = PathBuf::from(path);
    predict(&i, &CancelToken::new())
}

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    run_in("main.cpp", source, line, locals)
}

fn end(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictEnd {
    run(source, line, locals).end
}

fn returns(line: u32, value: &str) -> PredictEnd {
    PredictEnd::Returns {
        line,
        value: Some(value.into()),
    }
}

fn unknown_because(result: PredictEnd, why: &str) {
    match result {
        PredictEnd::Unknown { reason, .. } => assert!(reason.contains(why), "{reason}"),
        other => panic!("expected unknown ({why}), got {other:?}"),
    }
}

/// `body` as the statements of `long long f()`, starting on line 2.
fn function(body: &str) -> String {
    format!("long long f() {{\n{body}\n}}\n")
}

const U16: IntType = IntType::fixed(false, 16);
const I16: IntType = IntType::fixed(true, 16);

const FUNCTION: &str = "int classify(int a, int b) {
    int c = a * 2 - b;
    if (c > 10) {
        return c / 3;
    }
    int d = c % 4;
    return d;
}
";

#[test]
fn assignment_branch_and_return() {
    let r = run(FUNCTION, 2, &[("a", int(9, INT)), ("b", int(2, INT))]);
    assert_eq!(assigned(&r), [("c".to_string(), "16".to_string())]);
    assert_eq!(conditions(&r), [(3, true)]);
    assert_eq!(unreachable(&r), []);
    assert_eq!(r.end, returns(4, "5"));
    let r = run(FUNCTION, 2, &[("a", int(-3, INT)), ("b", int(1, INT))]);
    assert_eq!(
        assigned(&r),
        [("c".into(), "-7".into()), ("d".into(), "-3".into())]
    );
    assert_eq!(r.end, returns(7, "-3"));
    // The same in C.
    let r = run_in(
        "main.c",
        FUNCTION,
        2,
        &[("a", int(9, INT)), ("b", int(2, INT))],
    );
    assert_eq!(r.end, returns(4, "5"));
}

#[test]
fn undefined_behaviour_is_never_guessed() {
    let max = int(i32::MAX.into(), INT);
    for (body, locals, why) in [
        (
            "  int b = a + 1;\n  return b;",
            vec![("a", max)],
            "signed overflow",
        ),
        ("  a++;\n  return a;", vec![("a", max)], "signed overflow"),
        (
            "  return -a;",
            vec![("a", int(i32::MIN.into(), INT))],
            "signed overflow",
        ),
        (
            "  return a / z;",
            vec![("a", int(1, INT)), ("z", int(0, INT))],
            "division by zero",
        ),
        (
            "  return a % z;",
            vec![("a", int(1, INT)), ("z", int(0, INT))],
            "division by zero",
        ),
        (
            "  return a / z;",
            vec![("a", int(i32::MIN.into(), INT)), ("z", int(-1, INT))],
            "MIN / -1",
        ),
        (
            "  return a << 32;",
            vec![("a", int(1, INT))],
            "too large count",
        ),
        (
            "  return a << z;",
            vec![("a", int(1, INT)), ("z", int(-1, INT))],
            "negative",
        ),
        (
            "  return a << 1;",
            vec![("a", int(-1, INT))],
            "negative value",
        ),
        (
            "  return a >> 1;",
            vec![("a", int(-1, INT))],
            "negative value",
        ),
        ("  return a << 1;", vec![("a", max)], "signed overflow"),
        ("  int x;\n  return x + 1;", vec![], "before it is assigned"),
        (
            "  short s = a;\n  return s;",
            vec![("a", int(40_000, INT))],
            "implementation-defined",
        ),
        (
            "  s += 1;\n  return s;",
            vec![("s", int(32_767, I16))],
            "implementation-defined",
        ),
    ] {
        unknown_because(end(&function(body), 2, &locals), why);
    }
    // A non-void function that reaches its end.
    let src = "int f(int a) {\n  a = 1;\n}\n";
    unknown_because(end(src, 2, &[("a", int(0, INT))]), "without returning");
}

#[test]
fn unsigned_arithmetic_wraps_and_conversions_apply() {
    let src = function("  unsigned u = a - 1;\n  return u;");
    assert_eq!(
        end(&src, 2, &[("a", int(0, UINT))]),
        returns(3, "4294967295")
    );
    let src = function("  return a * 2u;");
    assert_eq!(end(&src, 2, &[("a", int(1 << 31, UINT))]), returns(2, "0"));
    // -1 < 1u is false: -1 converts to unsigned.
    let src = function("  bool b = a < 1u;\n  return b;");
    assert_eq!(end(&src, 2, &[("a", int(-1, INT))]), returns(3, "0"));
    // unsigned short promotes to int: no wrap at 65535 + 1.
    let src = function("  int x = s + 1;\n  return x;");
    assert_eq!(
        end(&src, 2, &[("s", int(65_535, U16))]),
        returns(3, "65536")
    );
    // Converting to unsigned wraps; to signed keeps a value that fits.
    let src = function("  unsigned char c = 300;\n  short d = -5;\n  return c + d;");
    assert_eq!(end(&src, 2, &[]), returns(4, "39"));
    let src = function("  unsigned x = (unsigned) a;\n  return x;");
    assert_eq!(
        end(&src, 2, &[("a", int(-2, INT))]),
        returns(3, "4294967294")
    );
    let src = function("  return ~u;");
    assert_eq!(
        end(&src, 2, &[("u", int(0, UINT))]),
        returns(2, "4294967295")
    );
    let src = function("  return a >> 1;");
    assert_eq!(
        end(&src, 2, &[("a", int(u32::MAX.into(), UINT))]),
        returns(2, "2147483647")
    );
    // long long and unsigned long long mix as unsigned.
    let src = function("  return (long long) (a + b > 0);");
    assert_eq!(
        end(&src, 2, &[("a", int(-1, LL)), ("b", int(0, ULL))]),
        returns(2, "1")
    );
}

#[test]
fn literals_and_booleans() {
    for (literal, value) in [
        ("0x10", "16"),
        ("017", "15"),
        ("0b101", "5"),
        ("1'000", "1000"),
        ("4294967295u", "4294967295"),
        ("0", "0"),
    ] {
        let src = function(&format!("  long long x = {literal};\n  return x;"));
        assert_eq!(end(&src, 2, &[]), returns(3, value), "{literal}");
    }
    // 0xFFFFFFFF is unsigned int: + 1 wraps.
    let src = function("  return 0xFFFFFFFF + 1;");
    assert_eq!(end(&src, 2, &[]), returns(2, "0"));
    // 2147483648 is a long (or long long): no overflow.
    let src = function("  return 2147483648 + 1;");
    assert_eq!(end(&src, 2, &[]), returns(2, "2147483649"));
    for literal in ["1.5", "'a'", "1e3", "nullptr"] {
        let src = function(&format!("  long long x = {literal};"));
        assert!(
            matches!(end(&src, 2, &[]), PredictEnd::Unknown { .. }),
            "{literal}"
        );
    }
    // bool: a C++ comparison is a bool; in C it is an int.
    let src = "bool f(int a) {\n  bool ok = a > 1 && a < 5;\n  return ok;\n}\n";
    let r = run(src, 2, &[("a", int(3, INT))]);
    assert_eq!(assigned(&r), [("ok".into(), "true".into())]);
    assert_eq!(r.end, returns(3, "true"));
    let src = "int f(int a) {\n  int ok = a > 1;\n  return ok;\n}\n";
    let r = run_in("main.c", src, 2, &[("a", int(3, INT))]);
    assert_eq!(assigned(&r), [("ok".into(), "1".into())]);
    // Returning converts to the declared type.
    let src = "unsigned char f(int a) {\n  return a;\n}\n";
    assert_eq!(end(src, 2, &[("a", int(257, INT))]), returns(2, "1"));
    let src = "bool f(int a) {\n  return a;\n}\n";
    assert_eq!(end(src, 2, &[("a", int(7, INT))]), returns(2, "true"));
}

#[test]
fn scopes_main_void_and_unsupported() {
    // An inner `a` ends with its block.
    let src = function("  int a = 1;\n  {\n    int a = 2;\n    a += 5;\n  }\n  return a;");
    assert_eq!(end(&src, 2, &[]), returns(7, "1"));
    let src = function("  int a = 1;\n  {\n    a = 2;\n  }\n  return a;");
    assert_eq!(end(&src, 2, &[]), returns(6, "2"));
    // Paused inside a block: the outer variable after it is not known.
    let src = function("  int a = 1;\n  {\n    int a = 2;\n    a++;\n  }\n  return a;");
    assert!(matches!(
        end(&src, 5, &[("a", int(2, INT))]),
        PredictEnd::Unknown { line: 7, .. }
    ));
    let src = "int main() {\n  int a = 1;\n}\n";
    assert_eq!(end(src, 2, &[]), returns(3, "0"));
    let src = "void f(int a) {\n  a = 1;\n}\n";
    assert_eq!(
        end(src, 2, &[("a", int(0, INT))]),
        PredictEnd::Returns {
            line: 3,
            value: None
        }
    );
    for (body, why) in [
        ("  while (a > 0) { }", "loops"),
        ("  double d = 1.5;", "not modelled"),
        ("  char c = 1;", "not modelled"),
        ("  int x = g(a);", "calls"),
        ("  int *p = &a;", "pointers"),
        ("  int &r = a;", "not modelled"),
        ("  static int s = 0;", "static"),
        ("  volatile int v = 0;", "volatile"),
        ("  int x = y;", "not a local"),
        ("  int x = N;", "macro"),
        ("  int x{5};", "not modelled"),
        ("  auto x = a;\n  x += 1;\n  return x + s.y;", "fields"),
    ] {
        let src = format!("#define N 5\n{}", function(body));
        let PredictEnd::Unknown { reason, .. } = end(&src, 3, &[("a", int(1, INT))]) else {
            panic!("{body}")
        };
        assert!(reason.contains(why), "{body}: {reason}");
    }
    let src = "void f() {\n  auto g = [] {\n    int a = 1;\n  };\n}\n";
    assert!(matches!(end(src, 3, &[]), PredictEnd::Unknown { .. }));
    let src = function("  for (;;) {\n    int a = 1;\n  }");
    unknown_because(end(&src, 3, &[]), "loop");
}

#[test]
fn debugger_values_are_validated() {
    let p = CppPrediction::new();
    assert_eq!(
        p.prediction_value("lldb-dap", Some("int"), "-7"),
        Ok(int(-7, INT))
    );
    assert_eq!(
        p.prediction_value(
            "lldb-dap",
            Some("unsigned long long"),
            "18446744073709551615"
        ),
        Ok(int(u64::MAX.into(), ULL))
    );
    assert_eq!(
        p.prediction_value("gdb", Some("const short"), "-3"),
        Ok(int(-3, I16))
    );
    assert_eq!(
        p.prediction_value("lldb-dap", Some("bool"), "true"),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        p.prediction_value("lldb-dap", Some("std::size_t"), "5"),
        Ok(int(5, IntType::fixed(false, PTR_BITS)))
    );
    for (ty, value) in [
        ("char", "'a'"),
        ("unsigned char", "'\\x05'"),
        ("int *", "0x0000000000000000"),
        ("int &", "5"),
        ("unsigned int", "-1"),
        ("float", "1"),
        ("long long long", "1"),
        ("MyInt", "1"),
    ] {
        assert!(
            p.prediction_value("lldb-dap", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
    assert!(p.prediction_value("pwa-node", Some("int"), "1").is_err());
}
