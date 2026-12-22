//! P4-019 golden tests: the documented structural patterns
//! (`guides/search-and-problems.md#structural-search`) on a fixture per
//! supported grammar. Each case lists exactly what must match.

use ide_languages::structural::{StructuralLimits, compile, expand, grammars, outermost};
use ide_languages::syntax::GrammarId;

struct Case {
    grammar: GrammarId,
    source: &'static str,
    pattern: &'static str,
    matches: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        grammar: GrammarId::Rust,
        source: "fn main() {\n    let a = foo(1);\n    let b = foo(x + x, 2);\n    if ok { return v; }\n    a.unwrap();\n    foo(bar(3));\n}\n",
        pattern: "foo($a)",
        matches: &["foo(1)", "foo(bar(3))"],
    },
    Case {
        grammar: GrammarId::Rust,
        source: "fn main() { let s = x + x; let t = x + y; }",
        pattern: "$a + $a",
        matches: &["x + x"],
    },
    Case {
        grammar: GrammarId::Rust,
        source: "fn f() -> i32 { if ok { return v; } if ok { log(); return v; } 0 }",
        pattern: "if $c { return $v; }",
        matches: &["if ok { return v; }"],
    },
    Case {
        grammar: GrammarId::Rust,
        source: "fn f() { a.unwrap(); b.c().unwrap(); a.expect(\"x\"); }",
        pattern: "$s.unwrap()",
        matches: &["a.unwrap()", "b.c().unwrap()"],
    },
    Case {
        grammar: GrammarId::TypeScript,
        source: "const a: number = 1;\nconsole.log(a);\nconsole.log(a, b);\nif (x == null) { y(); }\n",
        pattern: "console.log($a)",
        matches: &["console.log(a)"],
    },
    Case {
        grammar: GrammarId::TypeScript,
        source: "if (x == null) { y(); }\nif (x === null) { y(); }\n",
        pattern: "$a == null",
        matches: &["x == null"],
    },
    Case {
        grammar: GrammarId::Tsx,
        source: "const e = <Button onClick={go}>Go</Button>;\nconsole.log(e);\n",
        pattern: "console.log($a)",
        matches: &["console.log(e)"],
    },
    Case {
        grammar: GrammarId::JavaScript,
        source: "var a = require('x');\nconst b = require(name);\nimport('y');\n",
        pattern: "require($m)",
        matches: &["require('x')", "require(name)"],
    },
    Case {
        grammar: GrammarId::Python,
        source: "import os\nprint(x)\nprint(x, y)\nif x == None:\n    pass\nlen(items) == 0\n",
        pattern: "$a == None",
        matches: &["x == None"],
    },
    Case {
        grammar: GrammarId::Python,
        source: "print(x)\nprint(x, y)\nlog.print(z)\n",
        pattern: "print($a)",
        matches: &["print(x)"],
    },
    Case {
        grammar: GrammarId::Java,
        source: "class A { void f() { System.out.println(x); System.out.println(); list.size() == 0; } }",
        pattern: "System.out.println($a)",
        matches: &["System.out.println(x)"],
    },
    Case {
        grammar: GrammarId::Java,
        source: "class A { boolean f() { return list.size() == 0 || other.size() == 1; } }",
        pattern: "$l.size() == 0",
        matches: &["list.size() == 0"],
    },
    Case {
        grammar: GrammarId::CSharp,
        source: "class A { void F() { Console.WriteLine(x); Console.WriteLine(x, y); var n = items.Count() > 0; } }",
        pattern: "Console.WriteLine($a)",
        matches: &["Console.WriteLine(x)"],
    },
    Case {
        grammar: GrammarId::CSharp,
        source: "class A { bool F() { return items.Count() > 0 && other.Any(); } }",
        pattern: "$e.Count() > 0",
        matches: &["items.Count() > 0"],
    },
    Case {
        grammar: GrammarId::C,
        source: "#include <stdlib.h>\nvoid f(void) { char *p = malloc(10); free(p); free(q); p = malloc(n * 2); }\n",
        pattern: "free($p)",
        matches: &["free(p)", "free(q)"],
    },
    Case {
        grammar: GrammarId::C,
        source: "void f(void) { char *p = malloc(10); p = malloc(n * 2); }\n",
        pattern: "malloc($n)",
        matches: &["malloc(10)", "malloc(n * 2)"],
    },
    Case {
        grammar: GrammarId::Cpp,
        source: "void f() { std::cout << x; auto p = std::make_unique<T>(a); delete raw; delete other; }\n",
        pattern: "delete $p",
        matches: &["delete raw", "delete other"],
    },
    Case {
        grammar: GrammarId::Cpp,
        source: "void f() { if (p == nullptr) { g(); } if (p != nullptr) { g(); } }\n",
        pattern: "$a == nullptr",
        matches: &["p == nullptr"],
    },
];

#[test]
fn documented_patterns_match_exactly_on_every_grammar() {
    for case in CASES {
        let pattern = compile(case.grammar, case.pattern)
            .unwrap_or_else(|e| panic!("{:?} `{}`: {e}", case.grammar, case.pattern));
        let found: Vec<&str> = pattern
            .find(case.source, &StructuralLimits::default())
            .expect("read in time")
            .into_iter()
            .map(|m| &case.source[m.range])
            .collect();
        assert_eq!(
            found, case.matches,
            "{:?} `{}` on {:?}",
            case.grammar, case.pattern, case.source
        );
    }
}

#[test]
fn every_supported_grammar_has_a_case() {
    for grammar in grammars() {
        assert!(
            CASES.iter().any(|c| c.grammar == grammar),
            "{grammar:?} has no documented pattern"
        );
    }
}

#[test]
fn replacements_keep_captures_on_every_grammar() {
    for (grammar, source, pattern, template, expected) in [
        (
            GrammarId::Rust,
            "fn f() { foo(a.b); }",
            "foo($x)",
            "bar(&$x)",
            "bar(&a.b)",
        ),
        (
            GrammarId::TypeScript,
            "console.log(msg);",
            "console.log($m)",
            "logger.info($m)",
            "logger.info(msg)",
        ),
        (
            GrammarId::Python,
            "print(x)\n",
            "print($a)",
            "log($a)",
            "log(x)",
        ),
        (
            GrammarId::Java,
            "class A { void f() { System.out.println(x); } }",
            "System.out.println($a)",
            "LOG.info($a)",
            "LOG.info(x)",
        ),
        (
            GrammarId::CSharp,
            "class A { void F() { Console.WriteLine(x); } }",
            "Console.WriteLine($a)",
            "Log.Info($a)",
            "Log.Info(x)",
        ),
        (
            GrammarId::Cpp,
            "void f() { delete raw; }",
            "delete $p",
            "release($p)",
            "release(raw)",
        ),
    ] {
        let p = compile(grammar, pattern).unwrap();
        p.check_template(template).unwrap();
        let all = p.find(source, &StructuralLimits::default()).unwrap();
        let outer = outermost(&all);
        assert_eq!(outer.len(), 1, "{grammar:?}");
        assert_eq!(expand(template, source, outer[0]), expected, "{grammar:?}");
    }
}
