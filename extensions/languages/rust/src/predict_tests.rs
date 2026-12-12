use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, int, unreachable};

const I32: IntType = IntType::fixed(true, 32);
const U8: IntType = IntType::fixed(false, 8);

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    predict(&input(source, line, locals), &CancelToken::new())
}

fn with_checks(
    source: &str,
    line: u32,
    locals: &[(&str, Value)],
    checks: Option<bool>,
) -> PredictResult {
    let mut input = input(source, line, locals);
    input.build.overflow_checks = checks;
    predict(&input, &CancelToken::new())
}

const BRANCH: &str = "fn f(a: i32) -> i32 {
    let b = a * 2 - 1;
    if b > 10 {
        return b / 3;
    } else {
        let c = b % 4;
        return c;
    }
}
";

#[test]
fn assignment_branch_and_return() {
    let r = run(BRANCH, 2, &[("a", int(7, I32))]);
    assert_eq!(assigned(&r), [("b".to_string(), "13".to_string())]);
    assert_eq!(conditions(&r), [(3, true)]);
    assert_eq!(unreachable(&r), [(5, 8)]);
    assert_eq!(r.path, [2, 3, 4]);
    assert_eq!(r.next_line(), Some(3));
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 4,
            value: Some("4".into())
        }
    );
    assert_eq!(r.evidence, ["a = 7 (observed, Locals.a)"]);

    // Negative: truncating division and a remainder with the dividend's sign.
    let r = run(BRANCH, 2, &[("a", int(-3, I32))]);
    assert_eq!(
        assigned(&r),
        [("b".into(), "-7".into()), ("c".into(), "-3".into())]
    );
    assert_eq!(conditions(&r), [(3, false)]);
    assert_eq!(unreachable(&r), [(3, 5)]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 7,
            value: Some("-3".into())
        }
    );
}

#[test]
fn division_and_overflow() {
    let src = "fn f(a: i32, z: i32) -> i32 {\n    let q = a / z;\n    q\n}\n";
    let r = run(src, 2, &[("a", int(5, I32)), ("z", int(0, I32))]);
    assert_eq!(
        r.end,
        PredictEnd::Fails {
            line: 2,
            message: "attempt to divide by zero".into()
        }
    );
    // A definite failure ends the prediction: nothing after it.
    assert_eq!(r.path, [2]);
    let r = run(
        src,
        2,
        &[("a", int(i32::MIN.into(), I32)), ("z", int(-1, I32))],
    );
    assert_eq!(
        r.end,
        PredictEnd::Fails {
            line: 2,
            message: "attempt to divide with overflow".into()
        }
    );
    let r = run(src, 2, &[("a", int(-7, I32)), ("z", int(2, I32))]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 3,
            value: Some("-3".into())
        }
    );

    let add = "fn f(b: u8) -> u8 {\n    let c = b + 100;\n    c\n}\n";
    let locals = [("b", int(200, U8))];
    // Unknown build mode: overflow is not guessed.
    assert!(matches!(
        run(add, 2, &locals).end,
        PredictEnd::Unknown { line: 2, .. }
    ));
    assert_eq!(
        with_checks(add, 2, &locals, Some(true)).end,
        PredictEnd::Fails {
            line: 2,
            message: "attempt to add with overflow".into()
        }
    );
    assert_eq!(
        with_checks(add, 2, &locals, Some(false)).end,
        PredictEnd::Returns {
            line: 3,
            value: Some("44".into())
        }
    );
    // Zero is not overflow.
    let r = with_checks(add, 2, &[("b", int(0, U8))], None);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 3,
            value: Some("100".into())
        }
    );
    // Negating MIN overflows too.
    let neg = "fn f(a: i32) -> i32 {\n    -a\n}\n";
    assert_eq!(
        with_checks(neg, 2, &[("a", int(i32::MIN.into(), I32))], Some(true)).end,
        PredictEnd::Fails {
            line: 2,
            message: "attempt to negate with overflow".into()
        }
    );
}

#[test]
fn short_circuit_skips_the_unknown_side() {
    let src = "fn f(a: i32) -> bool {\n    let ok = a > 0 && expensive(a);\n    ok\n}\n";
    let r = run(src, 2, &[("a", int(-1, I32))]);
    assert_eq!(assigned(&r), [("ok".into(), "false".into())]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 3,
            value: Some("false".into())
        }
    );
    // When the right side is needed, the call makes it unknown.
    let r = run(src, 2, &[("a", int(1, I32))]);
    let PredictEnd::Unknown { line: 2, reason } = &r.end else {
        panic!("{:?}", r.end)
    };
    assert!(reason.contains("calls"), "{reason}");
    assert!(
        r.items
            .iter()
            .any(|i| matches!(i.kind, PredictKind::Unknown(_)))
    );
}

#[test]
fn unsupported_code_stops_with_a_reason() {
    for (src, line, why) in [
        ("fn f(a: i32) {\n    let b = g(a);\n}\n", 2, "calls"),
        ("fn f(a: i32) {\n    println!(\"{a}\");\n}\n", 2, "macros"),
        ("fn f(a: i32) {\n    while a > 0 {}\n}\n", 2, "loops"),
        ("fn f(a: S) {\n    let b = a.x;\n}\n", 2, "field"),
        ("fn f(a: i32) {\n    let b = a as u8;\n}\n", 2, "casts"),
        ("fn f(a: i32) {\n    let b = None;\n}\n", 2, "not a local"),
        (
            "fn f(a: i32) {\n    let b = 5;\n    let c = b * 2;\n}\n",
            2,
            "inferred",
        ),
        ("fn f(a: i32) {\n    let c = a << 2;\n}\n", 2, "shifts"),
    ] {
        let r = run(src, line, &[("a", int(1, I32))]);
        let PredictEnd::Unknown { reason, .. } = &r.end else {
            panic!("{src}: {:?}", r.end)
        };
        assert!(reason.contains(why), "{src}: {reason}");
    }
    // A loop body ends with "may run again", not a guess.
    let src = "fn f(mut a: i32) {\n    while a > 0 {\n        a -= 1;\n    }\n}\n";
    let r = run(src, 3, &[("a", int(2, I32))]);
    assert_eq!(assigned(&r), [("a".into(), "1".into())]);
    assert!(matches!(&r.end, PredictEnd::Unknown { reason, .. } if reason.contains("loop")));
}

#[test]
fn shadowed_locals_and_paused_mid_statement_are_unknown() {
    let src = "fn f(a: i32) -> i32 {\n    let a = a + 1;\n    a\n}\n";
    let r = run(src, 2, &[("a", int(1, I32)), ("a", int(9, I32))]);
    assert!(
        matches!(&r.end, PredictEnd::Unknown { reason, .. } if reason.contains("more than one"))
    );
    let src = "fn f(a: i32) -> i32 {\n    let b = a\n        + 1;\n    b\n}\n";
    let r = run(src, 3, &[("a", int(1, I32))]);
    assert!(r.items.is_empty() && matches!(r.end, PredictEnd::Unknown { .. }));
}

#[test]
fn nested_blocks_continue_after_the_branch() {
    let src = "fn f(a: i32) -> i32 {
    let mut b = a;
    if a > 0 {
        b += 10;
        let b = 99;
    }
    b * 2
}
";
    // Paused inside the branch: the shadowing `let` goes out of scope.
    let r = run(src, 4, &[("a", int(1, I32)), ("b", int(1, I32))]);
    assert_eq!(
        assigned(&r),
        [("b".into(), "11".into()), ("b".into(), "99".into())]
    );
    assert_eq!(r.path, [4, 5, 7]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 7,
            value: Some("22".into())
        }
    );
    // if/else as the function's value.
    let src = "fn f(a: i32) -> i32 {\n    if a == 0 { 1 } else { 2 }\n}\n";
    assert_eq!(
        run(src, 2, &[("a", int(0, I32))]).end,
        PredictEnd::Returns {
            line: 2,
            value: Some("1".into())
        }
    );
}

#[test]
fn limits_and_cancellation() {
    let mut i = input(BRANCH, 2, &[("a", int(7, I32))]);
    i.limits.max_nodes = 3;
    assert!(matches!(
        predict(&i, &CancelToken::new()).end,
        PredictEnd::Limit(_)
    ));
    let mut i = input(BRANCH, 2, &[("a", int(7, I32))]);
    i.limits.max_depth = 1;
    assert!(matches!(
        predict(&i, &CancelToken::new()).end,
        PredictEnd::Limit(_)
    ));
    let mut i = input(BRANCH, 2, &[("a", int(7, I32))]);
    i.limits.max_source_bytes = 10;
    assert!(matches!(
        predict(&i, &CancelToken::new()).end,
        PredictEnd::Unknown { .. }
    ));
    let mut i = input(BRANCH, 2, &[("a", int(7, I32))]);
    i.limits.max_items = 1;
    let r = predict(&i, &CancelToken::new());
    assert!(r.truncated && r.items.len() == 1);
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = predict(&input(BRANCH, 2, &[("a", int(7, I32))]), &cancel);
    assert_eq!(r.end, PredictEnd::Limit("cancelled".into()));
}

#[test]
fn lldb_values_are_validated() {
    let p = RustPrediction::new();
    assert_eq!(
        p.prediction_value("lldb-dap", Some("int"), "-7"),
        Ok(int(-7, I32))
    );
    assert_eq!(
        p.prediction_value("lldb-dap", Some("unsigned long"), "5"),
        Ok(int(5, IntType::fixed(false, 64)))
    );
    assert_eq!(
        p.prediction_value("lldb-dap", Some("bool"), "true"),
        Ok(Value::Bool(true))
    );
    for (ty, value) in [
        ("unsigned char", "'\\xc8'"),
        ("char", "'\\x80'"),
        ("int", "0x10"),
        ("int", "4294967296"),
        ("unsigned int", "-1"),
        ("core::option::Option<i32>", "Some(3)"),
        ("double", "1.5"),
        ("bool", "1"),
    ] {
        assert!(
            p.prediction_value("lldb-dap", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
    assert!(p.prediction_value("lldb-dap", None, "1").is_err());
    assert!(p.prediction_value("debugpy", Some("int"), "1").is_err());
}
