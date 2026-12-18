use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, int, unreachable};

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    predict(&input(source, line, locals), &CancelToken::new())
}

fn end(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictEnd {
    run(source, line, locals).end
}

const METHOD: &str = "static int F(int a)
{
    var b = a * 2 - 1;
    if (b > 10)
        return b / 3;
    else
    {
        int c = b % 4;
        return c;
    }
}
";

#[test]
fn assignment_branch_and_return() {
    let r = run(METHOD, 3, &[("a", int(7, INT))]);
    assert_eq!(assigned(&r), [("b".to_string(), "13".to_string())]);
    assert_eq!(conditions(&r), [(4, true)]);
    assert_eq!(unreachable(&r), [(7, 10)]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 5,
            value: Some("4".into())
        }
    );
    let r = run(METHOD, 3, &[("a", int(-3, INT))]);
    assert_eq!(
        assigned(&r),
        [("b".into(), "-7".into()), ("c".into(), "-3".into())]
    );
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 9,
            value: Some("-3".into())
        }
    );
}

#[test]
fn checked_unchecked_and_unknown_overflow() {
    let src = "static int F(int a)\n{\n    var b = a + 1;\n    return b;\n}\n";
    let max = int(i32::MAX.into(), INT);
    assert!(matches!(
        end(src, 3, &[("a", max)]),
        PredictEnd::Unknown { line: 3, .. }
    ));
    let src = "static int F(int a)\n{\n    unchecked\n    {\n        var b = a + 1;\n        return b;\n    }\n}\n";
    assert_eq!(
        end(src, 5, &[("a", max)]),
        PredictEnd::Returns {
            line: 6,
            value: Some(i32::MIN.to_string())
        }
    );
    let src = "static int F(int a)\n{\n    checked\n    {\n        var b = a + 1;\n        return b;\n    }\n}\n";
    assert_eq!(
        end(src, 5, &[("a", max)]),
        PredictEnd::Fails {
            line: 5,
            message: OVERFLOW.into()
        }
    );
    let src = "static int F(int a)\n{\n    return checked(a * 2);\n}\n";
    assert_eq!(
        end(src, 3, &[("a", max)]),
        PredictEnd::Fails {
            line: 3,
            message: OVERFLOW.into()
        }
    );
    // With the project setting known.
    let mut i = input(
        "static int F(int a)\n{\n    a++;\n    return a;\n}\n",
        3,
        &[("a", max)],
    );
    i.build.overflow_checks = Some(false);
    assert_eq!(
        predict(&i, &CancelToken::new()).end,
        PredictEnd::Returns {
            line: 4,
            value: Some(i32::MIN.to_string())
        }
    );
}

#[test]
fn division_cases() {
    let src = "static int F(int a, int z)\n{\n    return a / z;\n}\n";
    assert_eq!(
        end(src, 3, &[("a", int(1, INT)), ("z", int(0, INT))]),
        PredictEnd::Fails {
            line: 3,
            message: DIVIDE_BY_ZERO.into()
        }
    );
    assert_eq!(
        end(src, 3, &[("a", int(-7, INT)), ("z", int(2, INT))]),
        PredictEnd::Returns {
            line: 3,
            value: Some("-3".into())
        }
    );
    // int.MinValue / -1 is implementation-defined when unchecked.
    let min = [("a", int(i32::MIN.into(), INT)), ("z", int(-1, INT))];
    assert!(matches!(end(src, 3, &min), PredictEnd::Unknown { .. }));
    let src = "static int F(int a, int z)\n{\n    return checked(a % z);\n}\n";
    assert_eq!(
        end(src, 3, &min),
        PredictEnd::Fails {
            line: 3,
            message: OVERFLOW.into()
        }
    );
}

#[test]
fn promotion_and_short_circuit() {
    // byte + byte is int: no overflow at 255 + 1.
    let src = "static int F(byte a)\n{\n    var b = a + a;\n    return b;\n}\n";
    assert_eq!(
        end(src, 3, &[("a", int(200, BYTE))]),
        PredictEnd::Returns {
            line: 4,
            value: Some("400".into())
        }
    );
    // uint + int variable is long.
    let src = "static long F(uint u, int i)\n{\n    var r = u + i;\n    return r;\n}\n";
    let r = run(
        src,
        3,
        &[("u", int(u32::MAX.into(), UINT)), ("i", int(1, INT))],
    );
    assert_eq!(assigned(&r), [("r".into(), "4294967296".into())]);
    let src = "static bool F(int a)\n{\n    var ok = a > 0 && Check(a);\n    return ok;\n}\n";
    assert_eq!(
        end(src, 3, &[("a", int(0, INT))]),
        PredictEnd::Returns {
            line: 4,
            value: Some("false".into())
        }
    );
    assert!(matches!(
        end(src, 3, &[("a", int(1, INT))]),
        PredictEnd::Unknown { .. }
    ));
}

#[test]
fn null_receivers() {
    let src = "static int F(string s)\n{\n    var n = s.Length;\n    return n;\n}\n";
    assert_eq!(
        end(src, 3, &[("s", Value::Null)]),
        PredictEnd::Fails {
            line: 3,
            message: NULL_REFERENCE.into()
        }
    );
    let src = "static string F(string s)\n{\n    var t = s.Trim();\n    return t;\n}\n";
    assert_eq!(
        end(src, 3, &[("s", Value::Null)]),
        PredictEnd::Fails {
            line: 3,
            message: NULL_REFERENCE.into()
        }
    );
    // An unknown member could be an extension: not proven.
    let src = "static int F(string s)\n{\n    var n = s.Custom();\n    return n;\n}\n";
    assert!(matches!(
        end(src, 3, &[("s", Value::Null)]),
        PredictEnd::Unknown { .. }
    ));
    let src = "static bool F(string s)\n{\n    return s == null;\n}\n";
    assert_eq!(
        end(src, 3, &[("s", Value::Null)]),
        PredictEnd::Returns {
            line: 3,
            value: Some("true".into())
        }
    );
}

#[test]
fn top_level_statements_and_unsupported() {
    let src = "var a = 2;\nvar b = a * 3;\nSystem.Console.WriteLine(b);\n";
    let r = run(src, 1, &[]);
    assert_eq!(
        assigned(&r),
        [("a".into(), "2".into()), ("b".into(), "6".into())]
    );
    assert!(matches!(&r.end, PredictEnd::Unknown { line: 3, reason } if reason.contains("calls")));
    for (src, why) in [
        (
            "static void F(int a)\n{\n    while (a > 0) { }\n}\n",
            "loops",
        ),
        (
            "static void F(int a)\n{\n    double d = 1.5;\n}\n",
            "floating",
        ),
        (
            "static void F(int a)\n{\n    var x = (long)a;\n}\n",
            "casts",
        ),
        (
            "static void F(int a)\n{\n    var x = y;\n}\n",
            "not a local",
        ),
    ] {
        let PredictEnd::Unknown { reason, .. } = end(src, 3, &[("a", int(1, INT))]) else {
            panic!("{src}")
        };
        assert!(reason.contains(why), "{src}: {reason}");
    }
}

#[test]
fn netcoredbg_values_are_validated() {
    let p = CSharpPrediction::new();
    assert_eq!(
        p.prediction_value("coreclr", Some("int"), "-7"),
        Ok(int(-7, INT))
    );
    assert_eq!(
        p.prediction_value("coreclr", Some("bool"), "false"),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        p.prediction_value("coreclr", Some("string"), "null"),
        Ok(Value::Null)
    );
    for (ty, value) in [
        ("string", "\"hi\""),
        ("int?", "5"),
        ("byte", "256"),
        ("char", "97 'a'"),
        ("double", "1"),
    ] {
        assert!(
            p.prediction_value("coreclr", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
}
