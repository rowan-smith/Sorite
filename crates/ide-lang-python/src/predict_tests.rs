use super::*;
use ide_language_api::predict::testing::{assigned, conditions, input, unreachable};

fn i(v: i128) -> Value {
    Value::Int {
        value: v,
        ty: IntType::Unbounded,
    }
}

fn run(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictResult {
    predict(&input(source, line, locals), &CancelToken::new())
}

fn fails(r: &PredictResult) -> &str {
    match &r.end {
        PredictEnd::Fails { message, .. } => message,
        other => panic!("{other:?}"),
    }
}

const CODE: &str = "def f(a, b):
    c = a // b
    if c > 2 and b:
        d = c % b
    elif c == 0:
        return None
    else:
        pass
    return c
";

#[test]
fn floor_division_modulo_and_branches() {
    let r = run(CODE, 2, &[("a", i(-7)), ("b", i(2))]);
    // Floor division rounds down; the remainder takes the divisor's sign.
    assert_eq!(assigned(&r), [("c".to_string(), "-4".to_string())]);
    assert_eq!(conditions(&r), [(3, false), (5, false)]);
    assert_eq!(unreachable(&r), [(4, 4), (6, 6)]);
    assert_eq!(r.path, [2, 3, 8, 9]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 9,
            value: Some("-4".into())
        }
    );

    let r = run(CODE, 2, &[("a", i(7)), ("b", i(-2))]);
    assert_eq!(assigned(&r), [("c".into(), "-4".into())]);
    let r = run(CODE, 2, &[("a", i(13)), ("b", i(-5))]);
    // 13 // -5 == -3, so c > 2 is false: the right side never runs.
    assert_eq!(conditions(&r), [(3, false), (5, false)]);
    let r = run(
        "def f(a, b):\n    d = a % b\n    return d\n",
        2,
        &[("a", i(-7)), ("b", i(3))],
    );
    assert_eq!(assigned(&r), [("d".into(), "2".into())]);
    let r = run(CODE, 2, &[("a", i(1)), ("b", i(5))]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 6,
            value: Some("None".into())
        }
    );
}

#[test]
fn errors_that_are_certain() {
    assert_eq!(
        fails(&run(CODE, 2, &[("a", i(1)), ("b", i(0))])),
        "ZeroDivisionError: integer division or modulo by zero"
    );
    let r = run("def f(a):\n    return a / 0\n", 2, &[("a", i(1))]);
    assert_eq!(fails(&r), "ZeroDivisionError: division by zero");
    let r = run("def f(a):\n    return a + 1\n", 2, &[("a", Value::Null)]);
    assert_eq!(
        fails(&r),
        "TypeError: unsupported operand type(s) for +: 'NoneType' and 'int'"
    );
    let r = run("def f(a):\n    return a < 1\n", 2, &[("a", Value::Null)]);
    assert_eq!(
        fails(&r),
        "TypeError: '<' not supported between instances of 'NoneType' and 'int'"
    );
    let r = run("def f(a):\n    return a.real\n", 2, &[("a", Value::Null)]);
    assert_eq!(
        fails(&r),
        "AttributeError: 'NoneType' object has no attribute 'real'"
    );
    // A float result is unknown, not a guess.
    let r = run("def f(a):\n    return a / 2\n", 2, &[("a", i(1))]);
    assert!(matches!(&r.end, PredictEnd::Unknown { reason, .. } if reason.contains("float")));
}

#[test]
fn booleans_none_and_identity() {
    let src = "def f(a, n, t):\n    x = a and n\n    y = n or a\n    z = n is None\n    w = t + t\n    v = a is 1\n";
    let r = run(
        src,
        2,
        &[("a", i(3)), ("n", Value::Null), ("t", Value::Bool(true))],
    );
    assert_eq!(
        assigned(&r),
        [
            ("x".into(), "None".into()),
            ("y".into(), "3".into()),
            ("z".into(), "True".into()),
            ("w".into(), "2".into()),
        ]
    );
    // Identity of small integers is an implementation detail.
    assert!(matches!(&r.end, PredictEnd::Unknown { line: 6, .. }));
    // Short circuit: the call is never reached.
    let r = run(
        "def f(a):\n    x = a > 5 and g()\n    return x\n",
        2,
        &[("a", i(1))],
    );
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 3,
            value: Some("False".into())
        }
    );
    // Chained comparison.
    let r = run("def f(a):\n    return 1 < a <= 3\n", 2, &[("a", i(3))]);
    assert_eq!(
        r.end,
        PredictEnd::Returns {
            line: 2,
            value: Some("True".into())
        }
    );
}

#[test]
fn unsupported_and_bounds() {
    for (src, why) in [
        ("def f(a):\n    b = g(a)\n", "calls"),
        ("def f(a):\n    for x in a:\n        pass\n", "loops"),
        ("def f(a):\n    b = a ** 2\n", "not modelled"),
        ("def f(a):\n    b = s\n", "not a local"),
        ("def f(a):\n    b = 1.5\n", "floating"),
        ("def f(a):\n    a, b = 1, 2\n", "name"),
    ] {
        let r = run(src, 2, &[("a", i(1))]);
        let PredictEnd::Unknown { reason, .. } = &r.end else {
            panic!("{src}: {:?}", r.end)
        };
        assert!(reason.contains(why), "{src}: {reason}");
    }
    // Arbitrary precision is bounded.
    let mut inp = input("def f(a):\n    b = a * a\n", 2, &[("a", i(1 << 40))]);
    inp.limits.max_int_bits = 64;
    assert!(
        matches!(&predict(&inp, &CancelToken::new()).end, PredictEnd::Unknown { reason, .. } if reason.contains("too large"))
    );
    // Module level ends with the code.
    let r = run("x = 1\ny = x + 1\n", 1, &[]);
    assert_eq!(
        assigned(&r),
        [("x".into(), "1".into()), ("y".into(), "2".into())]
    );
    assert_eq!(r.end, PredictEnd::EndOfCode { line: 3 });
    // A loop body may run again.
    let r = run(
        "def f(n):\n    while n:\n        n -= 1\n",
        3,
        &[("n", i(2))],
    );
    assert!(matches!(&r.end, PredictEnd::Unknown { reason, .. } if reason.contains("loop")));
}

#[test]
fn debugpy_values_are_validated() {
    let p = PythonPrediction::new();
    assert_eq!(p.prediction_value("debugpy", Some("int"), "-3"), Ok(i(-3)));
    assert_eq!(
        p.prediction_value("debugpy", Some("bool"), "True"),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        p.prediction_value("debugpy", Some("NoneType"), "None"),
        Ok(Value::Null)
    );
    for (ty, value) in [
        ("int", "1208925819614629174706176000000000000000000"),
        ("int", "True"),
        ("MyInt", "3"),
        ("float", "1.5"),
        ("str", "'hi'"),
        ("bool", "true"),
    ] {
        assert!(
            p.prediction_value("debugpy", Some(ty), value).is_err(),
            "{ty} {value}"
        );
    }
}
