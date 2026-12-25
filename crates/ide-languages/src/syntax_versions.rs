//! Which versions of a language Sorite's own parsers were checked with
//! (P4-035).
//!
//! A Tree-sitter grammar is written by hand and trails its language, so
//! colours, folds, the symbol index and structural search may be wrong in
//! syntax that is newer. This table says what was checked and what is
//! known to be missing. Each entry is a snippet the tests parse, so an
//! updated grammar that closes a gap fails the test until the entry goes.
//!
//! "Checked" means that the listed version's new constructs were tried,
//! not that every program of that version parses.

use ide_language_api::LanguageVersion;

use crate::syntax::GrammarId;

/// A construct a parser does not understand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// The language version that introduced it ([`LanguageVersion::number`]).
    pub since: u32,
    /// What it is, for a sentence: "`unsafe extern` blocks".
    pub what: &'static str,
    /// Code that shows it.
    pub example: &'static str,
    /// The parser reports no error, but takes it for something else.
    pub misread: bool,
}

/// What was checked for one grammar.
#[derive(Debug, Clone, Copy)]
pub struct SyntaxVersions {
    pub grammar: GrammarId,
    /// The newest version whose new constructs were tried.
    pub checked: u32,
    /// Name of a version number ("C# 14").
    name: fn(u32) -> String,
    pub gaps: &'static [Gap],
}

const fn gap(since: u32, what: &'static str, example: &'static str) -> Gap {
    Gap {
        since,
        what,
        example,
        misread: false,
    }
}

const TABLE: &[SyntaxVersions] = &[
    SyntaxVersions {
        grammar: GrammarId::Rust,
        checked: 2024,
        name: |n| format!("the {n} edition"),
        // Not tied to an edition: any of them.
        gaps: &[gap(
            2015,
            "`safe` functions in `unsafe extern` blocks",
            "unsafe extern \"C\" { pub safe fn f(); }",
        )],
    },
    SyntaxVersions {
        grammar: GrammarId::CSharp,
        checked: 15,
        name: |n| format!("C# {n}"),
        gaps: &[
            gap(
                13,
                "`allows ref struct`",
                "class A<T> where T : allows ref struct { }",
            ),
            Gap {
                since: 15,
                what: "`union` types",
                example: "union Pet(Cat, Dog);",
                misread: true,
            },
        ],
    },
    SyntaxVersions {
        grammar: GrammarId::Java,
        checked: 25,
        name: |n| format!("Java {n}"),
        gaps: &[
            gap(25, "`import module`", "import module java.base; class A{}"),
            gap(
                25,
                "statements before `super(...)`",
                "class A extends B{ A(int x){ if (x<0) throw new E(); super(x); } }",
            ),
        ],
    },
    SyntaxVersions {
        grammar: GrammarId::Python,
        checked: 314,
        name: |n| format!("Python {}.{}", n / 100, n % 100),
        gaps: &[gap(
            313,
            "defaults of type parameters",
            "class A[T = int]: ...\n",
        )],
    },
    SyntaxVersions {
        grammar: GrammarId::TypeScript,
        checked: 509,
        name: |n| format!("TypeScript {}.{}", n / 100, n % 100),
        gaps: &[
            Gap {
                since: 502,
                what: "`using` declarations",
                example: "function f(){ using x = y(); }",
                misread: true,
            },
            gap(509, "`import defer`", "import defer * as a from './a';"),
        ],
    },
    SyntaxVersions {
        grammar: GrammarId::Cpp,
        checked: 26,
        name: |n| format!("C++{n:02}"),
        gaps: &[
            gap(20, "modules", "export module a; import std;"),
            gap(
                23,
                "explicit object parameters",
                "struct A{ void f(this A& self); };",
            ),
            gap(
                23,
                "`if consteval`",
                "void f(){ if consteval { } else { } }",
            ),
            gap(26, "contracts", "int f(int x) pre(x > 0);"),
            gap(26, "reflection", "constexpr auto r = ^^int;"),
        ],
    },
    SyntaxVersions {
        grammar: GrammarId::C,
        checked: 23,
        name: |n| format!("C{n:02}"),
        gaps: &[gap(
            23,
            "enumerations with a type",
            "enum E : unsigned char { A };",
        )],
    },
];

/// What was checked for `grammar`; `None` where versions do not matter or
/// nothing was recorded.
pub fn of(grammar: GrammarId) -> Option<&'static SyntaxVersions> {
    // TSX is the TypeScript grammar with tags.
    let grammar = match grammar {
        GrammarId::Tsx => GrammarId::TypeScript,
        g => g,
    };
    TABLE.iter().find(|t| t.grammar == grammar)
}

/// Every grammar with a record.
pub fn all() -> impl Iterator<Item = &'static SyntaxVersions> {
    TABLE.iter()
}

/// How far a parser covers the version a file is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Coverage {
    /// The version was checked and nothing is known to be missing.
    Checked,
    /// Constructs of this version the parser does not understand.
    Partial(Vec<&'static Gap>),
    /// Newer than anything checked: its new syntax may be misread. With
    /// the gaps already known.
    Newer(Vec<&'static Gap>),
    /// The file's version is not known; what is missing in any version.
    Unknown(Vec<&'static Gap>),
}

impl SyntaxVersions {
    pub fn coverage(&self, version: Option<&LanguageVersion>) -> Coverage {
        let Some(number) = version.and_then(|v| v.number) else {
            return Coverage::Unknown(self.gaps.iter().collect());
        };
        let gaps: Vec<&Gap> = self.gaps.iter().filter(|g| g.since <= number).collect();
        if number > self.checked {
            Coverage::Newer(gaps)
        } else if gaps.is_empty() {
            Coverage::Checked
        } else {
            Coverage::Partial(gaps)
        }
    }

    /// The coverage in a sentence or two, for a tooltip. `None` when there
    /// is nothing to say.
    pub fn describe(&self, version: Option<&LanguageVersion>) -> Option<String> {
        let coverage = self.coverage(version);
        let (newer, gaps) = match &coverage {
            Coverage::Checked => return None,
            Coverage::Newer(g) => (true, g),
            Coverage::Partial(g) | Coverage::Unknown(g) => (false, g),
        };
        let mut out = String::new();
        if newer {
            out = format!(
                "Newer than Sorite's parser was checked with ({}): colours and folds may be wrong in its new syntax.",
                (self.name)(self.checked)
            );
        }
        if !gaps.is_empty() {
            if newer {
                out.push(' ');
            }
            let list: Vec<&str> = gaps.iter().map(|g| g.what).collect();
            out.push_str(&format!(
                "Sorite's parser does not understand yet: {}.",
                list.join(", ")
            ));
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errs(grammar: GrammarId, text: &str) -> bool {
        let mut p = tree_sitter::Parser::new();
        p.set_language(&grammar.language()).unwrap();
        p.parse(text, None).unwrap().root_node().has_error()
    }

    fn version(number: Option<u32>) -> LanguageVersion {
        LanguageVersion {
            number,
            text: "x".into(),
            from: "y".into(),
        }
    }

    /// An updated grammar that closes a gap must lose its entry here.
    #[test]
    fn every_recorded_gap_is_still_there() {
        for t in all() {
            for g in t.gaps {
                assert!(g.since <= t.checked, "{}", g.what);
                assert_eq!(
                    errs(t.grammar, g.example),
                    !g.misread,
                    "{:?}: {}",
                    t.grammar,
                    g.what
                );
            }
        }
    }

    #[test]
    fn what_is_misread_is_read_as_something_else() {
        let tree = |grammar: GrammarId, text: &str| {
            let mut p = tree_sitter::Parser::new();
            p.set_language(&grammar.language()).unwrap();
            p.parse(text, None).unwrap().root_node().to_sexp()
        };
        let union = tree(GrammarId::CSharp, "union Pet(Cat, Dog);");
        assert!(union.contains("local_function_statement"), "{union}");
        let using = tree(GrammarId::TypeScript, "function f(){ using x = y(); }");
        assert!(
            !using.contains("declaration name: (identifier) value"),
            "{using}"
        );
        assert!(using.contains("assignment_expression"), "{using}");
    }

    /// New constructs of the versions called checked that do parse.
    #[test]
    fn the_constructs_of_the_checked_versions_parse() {
        use GrammarId::*;
        let cases: &[(GrammarId, &str)] = &[
            (Rust, "fn f(){ let Some(x)=y else { return; }; }"),
            (Rust, "fn f(){ if let Some(x)=y && x>1 { } }"),
            (Rust, "#[unsafe(no_mangle)] pub fn f(){}"),
            (Rust, "fn f(){ let c = async |x: i32| x; }"),
            (Rust, "fn f<'a>() -> impl Sized + use<'a> { }"),
            (CSharp, "class A{ string s = \"\"\"x\"\"\"; }"),
            (CSharp, "class A{ public required int X {get;set;} }"),
            (CSharp, "class A{ bool F(int[] a)=> a is [1, .., 2]; }"),
            (CSharp, "class A(int x) { int Y => x; }"),
            (CSharp, "class A{ int[] a = [1, ..b]; }"),
            (CSharp, "using P = (int X, int Y);"),
            (CSharp, "class A{ void F(params ReadOnlySpan<int> a){} }"),
            (CSharp, "partial class A{ public partial int X {get;set;} }"),
            (
                CSharp,
                "static class E{ extension(string s) { public int N => s.Length; } }",
            ),
            (
                CSharp,
                "class A{ public int X { get; set => field = value; } }",
            ),
            (CSharp, "class A{ void F(){ a?.B = 1; } }"),
            (CSharp, "class A{ public void operator +=(int x){} }"),
            (CSharp, "class A{ List<int> a = [with(capacity: 3), 1]; }"),
            (Java, "sealed interface A permits B {}"),
            (
                Java,
                "class A{ int f(Object o){ return switch(o){ case P(int x) when x>1 -> x; default -> 0; }; } }",
            ),
            (
                Java,
                "class A{ void f(Object o){ if (o instanceof P(_, var y)) {} } }",
            ),
            (Java, "void main() { }"),
            (Python, "match x:\n    case [1, *r]:\n        pass\n"),
            (Python, "try:\n    pass\nexcept* ValueError:\n    pass\n"),
            (Python, "def f[T](x: T) -> T: ...\ntype A[T] = list[T]\n"),
            (Python, "x = f\"{d[\"a\"]}\"\n"),
            (Python, "try:\n    pass\nexcept A, B:\n    pass\n"),
            (Python, "x = t\"{a}\"\n"),
            (TypeScript, "const a = {} satisfies B;"),
            (TypeScript, "function f<const T>(x: T) {}"),
            (TypeScript, "@d class A { @e accessor x = 1; }"),
            (
                TypeScript,
                "import a from './a.json' with { type: 'json' };",
            ),
            (
                Cpp,
                "template<typename T> concept C = requires(T t) { t.f(); };",
            ),
            (Cpp, "task f(){ co_await g(); co_return 1; }"),
            (Cpp, "int f(){ return a[1, 2]; }"),
            (C, "constexpr int a = 1;"),
            (C, "[[nodiscard]] int f(void); int *p = nullptr;"),
            (C, "int a = 1'000; int b = 0b101;"),
        ];
        for (grammar, text) in cases {
            assert!(!errs(*grammar, text), "{grammar:?}: {text}");
        }
    }

    #[test]
    fn coverage_follows_the_version_and_never_guesses() {
        let cs = of(GrammarId::CSharp).unwrap();
        assert_eq!(cs.coverage(Some(&version(Some(12)))), Coverage::Checked);
        assert_eq!(cs.describe(Some(&version(Some(12)))), None);
        let Coverage::Partial(gaps) = cs.coverage(Some(&version(Some(14)))) else {
            panic!()
        };
        assert_eq!(gaps.len(), 1);
        let newer = cs.describe(Some(&version(Some(16)))).unwrap();
        assert!(newer.contains("checked with (C# 15)"), "{newer}");
        assert!(newer.contains("`union` types"), "{newer}");
        // `preview` has no number: nothing is claimed about its version.
        assert!(matches!(
            cs.coverage(Some(&version(None))),
            Coverage::Unknown(_)
        ));
        assert!(matches!(cs.coverage(None), Coverage::Unknown(_)));
        assert!(of(GrammarId::Json).is_none());
        assert_eq!(of(GrammarId::Tsx).unwrap().grammar, GrammarId::TypeScript);
    }
}
