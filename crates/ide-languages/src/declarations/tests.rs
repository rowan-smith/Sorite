use std::sync::Arc;

use ide_text::{Document, EditCommand, Selection};

use super::*;
use crate::syntax::SyntaxEdit;
use crate::syntax_service::{SyntaxLimits, SyntaxService};

#[test]
fn limits_bound_the_work() {
    let source = "fn a() {}\nfn b() {}\nfn c() {}\n";
    let limits = DeclarationLimits {
        max_declarations: 2,
        ..DeclarationLimits::default()
    };
    let found = declarations(GrammarId::Rust, source, &limits).unwrap();
    assert_eq!(found.items.len(), 2);
    assert!(found.truncated);

    let small = DeclarationLimits {
        max_bytes: 4,
        ..DeclarationLimits::default()
    };
    assert_eq!(
        declarations(GrammarId::Rust, source, &small),
        Err(DeclarationError::TooLarge)
    );
    assert_eq!(
        declarations(GrammarId::Json, "{}", &DeclarationLimits::default()),
        Err(DeclarationError::NoQuery)
    );
}

#[test]
fn long_names_are_cut_at_a_character_boundary() {
    let name = format!("f{}", "é".repeat(200));
    let source = format!("fn {name}() {{}}\n");
    let found = declarations(GrammarId::Rust, &source, &DeclarationLimits::default()).unwrap();
    let kept = &found.items[0].name;
    assert!(kept.len() <= 256 && name.starts_with(kept.as_str()));
}

#[test]
fn columns_count_utf16_units() {
    let source = "/* 😀 */ fn f() {}\n";
    let found = declarations(GrammarId::Rust, source, &DeclarationLimits::default()).unwrap();
    // `/* ` (3) + 😀 (2 units) + ` */ fn ` (7)
    assert_eq!(found.items[0].character, 12);
}

#[test]
fn broken_source_still_yields_what_parses() {
    let source = "struct Ok;\nfn broken( {\nstruct AlsoOk;\n";
    let found = declarations(GrammarId::Rust, source, &DeclarationLimits::default()).unwrap();
    assert!(found.items.iter().any(|d| d.name == "Ok"));
}

#[test]
fn codes_round_trip() {
    for k in DeclarationKind::ALL {
        assert_eq!(DeclarationKind::from_code(k.code()), Some(k));
        assert_eq!(DeclarationKind::from_label(k.label()), Some(k));
    }
    for v in [
        Visibility::Public,
        Visibility::Restricted,
        Visibility::Private,
    ] {
        assert_eq!(Visibility::from_code(v.code()), Some(v));
    }
}

/// The same small steps for every run: a xorshift, no dependency.
struct Steps(u64);

impl Steps {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

const SAMPLES: [(GrammarId, &str); 6] = [
    (GrammarId::Rust, include_str!("../declarations.rs")),
    (
        GrammarId::TypeScript,
        "export class Shape<T> implements A {\n  private size = 1;\n  constructor(readonly x: number) { super(); }\n  area(): number { return this.size * 2; }\n}\nexport interface A { size: number; run(a: string): void }\nenum Kind { One, Two }\ntype Pair = [number, string];\nexport const make = (a: number) => { function inner() { return a; } return inner; };\nnamespace N { export function f() {} }\n",
    ),
    (
        GrammarId::CSharp,
        "namespace Demo.App;\npublic record Point(int X, int Y);\npublic class Shape<T> : IShape where T : new() {\n  private int size = 1;\n  public Shape(int s) { size = s; }\n  public int Area => size * 2;\n  public async Task<int> Run(string a) { int Local() => 1; return Local(); }\n  enum Kind { One, Two }\n}\ninterface IShape { int Area { get; } }\n",
    ),
    (
        GrammarId::Python,
        "import os\n\nclass Shape(Base):\n    size = 1\n\n    def __init__(self, a):\n        self.a = a\n\n    @property\n    def area(self):\n        def inner():\n            return 1\n        return inner()\n\nasync def run(x: int) -> str:\n    return f\"{x}\"\n\nLIMIT = 3\n",
    ),
    (
        GrammarId::Java,
        "package demo;\npublic class Shape<T> extends Base implements A {\n  private int size = 1;\n  public Shape(int s) { size = s; }\n  @Override public int area() { return size * 2; }\n  enum Kind { ONE, TWO { int f() { return 1; } } }\n  record Point(int x, int y) {}\n}\ninterface A { int area(); }\n",
    ),
    (
        GrammarId::Cpp,
        "#include <x>\nnamespace demo {\ntemplate <typename T> class Shape : public Base {\npublic:\n  Shape(int s) : size(s) {}\n  int area() const { return size * 2; }\nprivate:\n  int size = 1;\n};\nstruct Point { int x; int y; };\nenum class Kind { One, Two };\nint run(int a) { auto f = [&](int b) { return a + b; }; return f(1); }\n}\n",
    ),
];

/// Reading the tree the editor has gives what a parse from the start gives,
/// also after many edits. It is not taken while the text is broken.
#[test]
fn the_tree_of_an_open_document_declares_the_same() {
    let service = SyntaxService::new(SyntaxLimits::default(), Arc::new(|| {}));
    let trees = service.trees();
    let limits = DeclarationLimits::default();
    let pieces = [
        "{",
        "}",
        "(",
        ")",
        "\n",
        ";",
        " x",
        "\"",
        "/*",
        "*/",
        "fn a() {}\n",
        "class B { }\n",
        "'",
        "<",
        ">",
        "=",
        "// é\n",
    ];
    let mut differing = Vec::new();
    let mut read = 0;
    for (n, (grammar, sample)) in (1..).zip(SAMPLES) {
        let mut steps = Steps(0x9e37_79b9_7f4a_7c15 ^ n);
        let mut doc = Document::from_text(sample);
        service.open(n, grammar, doc.revision().0, doc.rope().clone(), 0..100);
        for _ in 0..150 {
            let from = doc.revision().0;
            let len = doc.rope().len_chars();
            let at = steps.below(len + 1);
            let command = if steps.below(3) == 0 && at < len {
                let end = (at + 1 + steps.below(12)).min(len);
                (
                    Selection {
                        anchor: at,
                        head: end,
                    },
                    EditCommand::Insert(String::new()),
                )
            } else {
                let piece = pieces[steps.below(pieces.len())];
                (Selection::caret(at), EditCommand::Insert(piece.into()))
            };
            let (mut selection, command) = command;
            // Mostly undone again: the tree is taken only where the text has
            // no syntax error.
            let undone = if steps.below(5) < 3 { doc.undo() } else { None };
            let changes = undone.map_or_else(
                || doc.execute(&mut selection, command).unwrap(),
                |(changes, _)| changes,
            );
            let edits: Vec<SyntaxEdit> = changes.iter().map(SyntaxEdit::from).collect();
            service.update(n, from, doc.revision().0, edits, doc.rope().clone());
            assert!(service.wait_idle(Duration::from_secs(20)));
            let text = doc.text();
            read += usize::from(trees.of(grammar, &text).is_some());
            let here = declarations_with(&trees, grammar, &text, &limits).unwrap();
            let fresh = declarations(grammar, &text, &limits).unwrap();
            if here.items != fresh.items {
                differing.push(grammar);
            }
        }
    }
    assert!(read > 200, "{read} times with the tree of the document");
    assert!(differing.is_empty(), "{differing:?}");
}
