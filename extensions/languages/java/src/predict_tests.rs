use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, int, unreachable};

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    predict(&input(source, line, locals), &CancelToken::new())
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

/// `body` as the statements of `static long f(...)` starting on line 3.
fn method(body: &str) -> String {
    format!("class A {{\n  static long f() {{\n{body}\n  }}\n}}\n")
}

const METHOD: &str = "class A {
    static int f(int a) {
        var b = a * 2 - 1;
        if (b > 10)
            return b / 3;
        else {
            int c = b % 4;
            return c;
        }
    }
}
";

#[test]
fn assignment_branch_and_return() {
    let r = run(METHOD, 3, &[("a", int(7, INT))]);
    assert_eq!(assigned(&r), [("b".to_string(), "13".to_string())]);
    assert_eq!(conditions(&r), [(4, true)]);
    assert_eq!(unreachable(&r), [(6, 9)]);
    assert_eq!(r.end, returns(5, "4"));
    // Java's % keeps the dividend's sign; / truncates toward zero.
    let r = run(METHOD, 3, &[("a", int(-3, INT))]);
    assert_eq!(
        assigned(&r),
        [("b".into(), "-7".into()), ("c".into(), "-3".into())]
    );
    assert_eq!(r.end, returns(8, "-3"));
}

#[test]
fn overflow_always_wraps() {
    let src = method("    int b = a + 1;\n    return b;");
    let max = int(i32::MAX.into(), INT);
    assert_eq!(
        end(&src, 3, &[("a", max)]),
        returns(4, &i32::MIN.to_string())
    );
    // int * int overflows in int even when stored in a long.
    let src = method("    long b = a * a;\n    return b;");
    assert_eq!(end(&src, 3, &[("a", int(65_536, INT))]), returns(4, "0"));
    // A long operand makes the product long.
    let src = method("    long b = a * 65536L;\n    return b;");
    assert_eq!(
        end(&src, 3, &[("a", int(65_536, INT))]),
        returns(4, "4294967296")
    );
    // Constant expressions wrap too: they are not compile errors in Java.
    let src = method("    int b = 2147483647 + 1;\n    return b;");
    assert_eq!(end(&src, 3, &[]), returns(4, &i32::MIN.to_string()));
    let src = method("    a++;\n    return a;");
    assert_eq!(
        end(&src, 3, &[("a", max)]),
        returns(4, &i32::MIN.to_string())
    );
}

#[test]
fn narrowing_compound_assignment_and_casts() {
    // `b += 1` on a byte is `b = (byte) (b + 1)`.
    let src = method("    b += 1;\n    return b;");
    assert_eq!(end(&src, 3, &[("b", int(127, BYTE))]), returns(4, "-128"));
    let src = method("    s *= 3;\n    return s;");
    assert_eq!(
        end(&src, 3, &[("s", int(20_000, SHORT))]),
        returns(4, "-5536")
    );
    let src = method("    int x = (byte) a;\n    return x;");
    assert_eq!(end(&src, 3, &[("a", int(200, INT))]), returns(4, "-56"));
    let src = method("    int x = (int) a;\n    return x;");
    assert_eq!(
        end(&src, 3, &[("a", int(1 << 32 | 5, LONG))]),
        returns(4, "5")
    );
    // A byte + byte is an int: assigning it back needs a cast.
    let src = method("    byte c = b + b;\n    return c;");
    assert!(matches!(
        end(&src, 3, &[("b", int(1, BYTE))]),
        PredictEnd::Unknown { line: 3, ref reason } if reason.contains("cast")
    ));
    // An int constant that fits narrows implicitly.
    let src = method("    byte c = 100;\n    short d = -300;\n    return c + d;");
    assert_eq!(end(&src, 3, &[]), returns(5, "-200"));
}

#[test]
fn division_and_remainder() {
    let src = method("    return a / z;");
    assert_eq!(
        end(&src, 3, &[("a", int(1, INT)), ("z", int(0, INT))]),
        PredictEnd::Fails {
            line: 3,
            message: DIVIDE_BY_ZERO.into()
        }
    );
    let src = method("    return a % z;");
    assert_eq!(
        end(&src, 3, &[("a", int(1, LONG)), ("z", int(0, LONG))]),
        PredictEnd::Fails {
            line: 3,
            message: DIVIDE_BY_ZERO.into()
        }
    );
    // MIN / -1 is MIN and MIN % -1 is 0 (JLS 15.17.2, 15.17.3).
    let min = [("a", int(i32::MIN.into(), INT)), ("z", int(-1, INT))];
    assert_eq!(
        end(&method("    return a / z;"), 3, &min),
        returns(3, &i32::MIN.to_string())
    );
    assert_eq!(end(&method("    return a % z;"), 3, &min), returns(3, "0"));
}

#[test]
fn shifts_mask_their_distance() {
    let src = method("    return a << 33;");
    assert_eq!(end(&src, 3, &[("a", int(1, INT))]), returns(3, "2"));
    let src = method("    return a << 33;");
    assert_eq!(
        end(&src, 3, &[("a", int(1, LONG))]),
        returns(3, "8589934592")
    );
    let src = method("    return a >> 1;");
    assert_eq!(end(&src, 3, &[("a", int(-8, INT))]), returns(3, "-4"));
    let src = method("    return a >>> 28;");
    assert_eq!(end(&src, 3, &[("a", int(-1, INT))]), returns(3, "15"));
    let src = method("    return a >>> 60;");
    assert_eq!(end(&src, 3, &[("a", int(-1, LONG))]), returns(3, "15"));
    // The shift's type is the left operand's, not the distance's.
    let src = method("    return a << d;");
    assert_eq!(
        end(&src, 3, &[("a", int(1, INT)), ("d", int(32, LONG))]),
        returns(3, "1")
    );
}

#[test]
fn literals() {
    for (literal, value) in [
        ("0xFFFFFFFF", "-1"),
        ("0x7fff_ffff", "2147483647"),
        ("017", "15"),
        ("0b101", "5"),
        ("0", "0"),
        ("-2147483648", "-2147483648"),
        ("0xFFFFFFFFFFFFFFFFL", "-1"),
        ("-9223372036854775808L", "-9223372036854775808"),
        ("1_000L", "1000"),
    ] {
        let src = method(&format!("    long x = {literal};\n    return x;"));
        assert_eq!(end(&src, 3, &[]), returns(4, value), "{literal}");
    }
    // Too large for their type: compile errors, never guessed.
    for literal in ["2147483648", "0x1FFFFFFFF", "9223372036854775808L"] {
        let src = method(&format!("    long x = {literal};\n    return x;"));
        assert!(
            matches!(end(&src, 3, &[]), PredictEnd::Unknown { .. }),
            "{literal}"
        );
    }
}

#[test]
fn declarations_without_values_and_short_circuit() {
    let src = method("    int x;\n    x = a + 1;\n    return x;");
    let r = run(&src, 3, &[("a", int(4, INT))]);
    assert_eq!(assigned(&r), [("x".into(), "5".into())]);
    assert_eq!(r.end, returns(5, "5"));
    // Reading it first is not predicted.
    let src = method("    int x;\n    x += 1;\n    return x;");
    assert!(matches!(
        end(&src, 3, &[]),
        PredictEnd::Unknown { line: 4, .. }
    ));
    let src = method("    boolean ok = a > 0 && check(a);\n    return 0;");
    assert_eq!(end(&src, 3, &[("a", int(0, INT))]), returns(4, "0"));
    assert!(matches!(
        end(&src, 3, &[("a", int(1, INT))]),
        PredictEnd::Unknown { .. }
    ));
}

#[test]
fn null_receivers() {
    let src = method("    int n = s.length();\n    return n;");
    assert_eq!(
        end(&src, 3, &[("s", Value::Null)]),
        PredictEnd::Fails {
            line: 3,
            message: NULL_POINTER.into()
        }
    );
    // A method with arguments, or one not known to be an instance
    // method, is not proven to throw.
    for call in ["s.charAt(0)", "s.custom()", "s.valueOf()"] {
        let src = method(&format!("    var n = {call};\n    return 0;"));
        assert!(
            matches!(
                end(&src, 3, &[("s", Value::Null)]),
                PredictEnd::Unknown { .. }
            ),
            "{call}"
        );
    }
    let src = method("    boolean b = s == null;\n    return 0;");
    let r = run(&src, 3, &[("s", Value::Null)]);
    assert_eq!(assigned(&r), [("b".into(), "true".into())]);
}

#[test]
fn constructors_void_methods_and_unsupported() {
    let src = "class A {\n  A(int a) {\n    int b = a + 1;\n  }\n}\n";
    let r = run(src, 3, &[("a", int(1, INT))]);
    assert_eq!(assigned(&r), [("b".into(), "2".into())]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 4,
            value: None
        }
    );
    for (body, why) in [
        ("    while (a > 0) { }", "loops"),
        ("    double d = 1.5;", "not modelled"),
        ("    char c = 'a';", "not modelled"),
        ("    int x = y;", "not a local"),
        ("    int x = this.f;", "fields"),
        ("    int[] x = new int[1];", "not modelled"),
        ("    String s = \"a\";", "strings"),
    ] {
        let PredictEnd::Unknown { reason, .. } = end(&method(body), 3, &[("a", int(1, INT))])
        else {
            panic!("{body}")
        };
        assert!(reason.contains(why), "{body}: {reason}");
    }
    // Inside a lambda: not a method's own statement.
    let src =
        "class A {\n  void f() {\n    Runnable r = () -> {\n      int x = 1;\n    };\n  }\n}\n";
    assert!(matches!(end(src, 4, &[]), PredictEnd::Unknown { .. }));
    // Paused inside a loop body: the loop may run again.
    let src = method("    for (;;) {\n      int x = 1;\n    }");
    assert!(matches!(
        end(&src, 4, &[]),
        PredictEnd::Unknown { ref reason, .. } if reason.contains("loop")
    ));
}

#[test]
fn java_debug_values_are_validated() {
    let p = JavaPrediction::new();
    assert_eq!(
        p.prediction_value("java", Some("int"), "-7"),
        Ok(int(-7, INT))
    );
    assert_eq!(
        p.prediction_value("java", Some("long"), "9223372036854775807"),
        Ok(int(i64::MAX.into(), LONG))
    );
    assert_eq!(
        p.prediction_value("java", Some("boolean"), "false"),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        p.prediction_value("java", Some("String"), "null"),
        Ok(Value::Null)
    );
    for (ty, value) in [
        ("String", "\"hi\""),
        ("Integer", "5"),
        ("byte", "128"),
        ("char", "a"),
        ("double", "1.0"),
    ] {
        assert!(
            p.prediction_value("java", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
    assert!(p.prediction_value("coreclr", Some("int"), "1").is_err());
}
