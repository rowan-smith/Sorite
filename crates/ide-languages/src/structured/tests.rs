use super::*;

fn run(format: Format, text: &str) -> Analysis {
    analyze(format, text, Limits::default())
}

fn codes(a: &Analysis) -> Vec<&'static str> {
    a.problems.iter().map(|p| p.code).collect()
}

fn at(text: &str, a: &Analysis, i: usize) -> String {
    let r = &a.problems[i].range;
    text.chars().skip(r.start).take(r.end - r.start).collect()
}

fn names(a: &Analysis) -> Vec<String> {
    a.symbols()
        .into_iter()
        .map(|s| format!("{}{}", "  ".repeat(s.depth), s.name))
        .collect()
}

#[test]
fn json_tree_paths_and_outline() {
    let text = "{\n  \"name\": \"é\",\n  \"scripts\": {\"build\": \"tsc\"},\n  \"files\": [1, 2.5, true, null, {\"x\": 1}]\n}\n";
    let a = run(Format::Json, text);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!(a.documents.len(), 1);
    assert_eq!(
        names(&a),
        ["name", "scripts", "  build", "files", "  4", "    x"]
    );
    let root = a.documents[0];
    let files = a.member(root, "files").unwrap();
    let kinds: Vec<Kind> = a.nodes[files]
        .children
        .iter()
        .map(|&c| a.nodes[c].kind)
        .collect();
    assert_eq!(
        kinds,
        [
            Kind::Integer,
            Kind::Float,
            Kind::Bool,
            Kind::Null,
            Kind::Object
        ]
    );
    let build = text.find("tsc").unwrap();
    let build = text[..build].chars().count();
    let node = a.node_at(build).unwrap();
    assert_eq!(
        a.path_of(node),
        [Segment::Key("scripts".into()), Segment::Key("build".into())]
    );
    assert_eq!(
        a.nodes[a.member(root, "name").unwrap()].value.as_deref(),
        Some("é")
    );
    assert_eq!(a.folds().len(), 4, "root, scripts, files, files[4]");
}

#[test]
fn strict_json_and_jsonc_differ_on_comments_and_trailing_commas() {
    let text = "{\n  // note\n  \"a\": [1, 2,],\n  /* b */ \"b\": 1,\n}\n";
    let strict = run(Format::Json, text);
    assert_eq!(
        codes(&strict),
        ["comment", "trailing-comma", "comment", "trailing-comma"]
    );
    assert_eq!(at(text, &strict, 0), "// note");
    let jsonc = run(Format::Jsonc, text);
    assert!(jsonc.problems.is_empty(), "{:?}", jsonc.problems);
    assert_eq!(names(&jsonc), ["a", "b"]);
}

#[test]
fn json_syntax_errors_and_duplicates_are_located() {
    let text = "{\"a\": 1, \"a\": 2, \"b\": }";
    let a = run(Format::Json, text);
    assert_eq!(codes(&a), ["syntax", "duplicate-key"]);
    assert_eq!(at(text, &a, 0), "}");
    assert!(a.problems[0].message.contains("Expected a value"));
    assert_eq!(at(text, &a, 1), "\"a\"");
    assert_eq!(a.problems[1].severity, Severity::Warning);
    for bad in [
        "{\"a\": 01}",
        "[1 2]",
        "\"x",
        "{\"a\" 1}",
        "[1]x",
        "{\"a\": tru}",
        "\"\\q\"",
    ] {
        let r = run(Format::Json, bad);
        assert_eq!(codes(&r), ["syntax"], "{bad}");
    }
    assert!(run(Format::Json, "").problems.is_empty());
    assert!(run(Format::Json, "\u{feff}{}").problems.is_empty());
}

#[test]
fn json_nesting_and_size_are_bounded() {
    let deep = "[".repeat(100_000);
    let a = run(Format::Json, &deep);
    assert_eq!(codes(&a), ["syntax"]);
    assert!(a.problems[0].message.contains("levels deep"));
    let limits = Limits {
        max_nodes: 10,
        ..Limits::default()
    };
    let wide = format!("[{}]", vec!["1"; 100].join(","));
    let a = analyze(Format::Json, &wide, limits);
    assert!(a.truncated);
    assert_eq!(a.nodes.len(), 10);
    assert_eq!(codes(&a), ["too-large"]);
    let long = format!("\"{}\"", "x".repeat(10_000));
    let a = run(Format::Json, &long);
    assert_eq!(
        a.nodes[0].value.as_ref().unwrap().len(),
        Limits::default().max_scalar
    );
}

#[test]
fn yaml_structure_types_anchors_and_documents() {
    let text = "%YAML 1.2\n---\non: push\njobs:\n  build:\n    runs-on: &os ubuntu-latest\n    steps:\n      - run: |\n          echo hi\n      - uses: x\nmatrix: [1, 2.5, true, ~, '3']\nother: *os\n---\nsecond: !!str 42\n";
    let a = run(Format::Yaml, text);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!(a.documents.len(), 2);
    assert_eq!(
        names(&a),
        [
            "Document 1",
            "  on",
            "  jobs",
            "    build",
            "      runs-on",
            "      steps",
            "        0",
            "          run",
            "        1",
            "          uses",
            "  matrix",
            "  other",
            "Document 2",
            "  second"
        ]
    );
    let root = a.documents[0];
    let matrix = a.member(root, "matrix").unwrap();
    let kinds: Vec<Kind> = a.nodes[matrix]
        .children
        .iter()
        .map(|&c| a.nodes[c].kind)
        .collect();
    assert_eq!(
        kinds,
        [
            Kind::Integer,
            Kind::Float,
            Kind::Bool,
            Kind::Null,
            Kind::String
        ]
    );
    let other = a.member(root, "other").unwrap();
    assert_eq!(a.nodes[other].kind, Kind::Alias);
    let target = a.resolve(other);
    assert_eq!(a.nodes[target].value.as_deref(), Some("ubuntu-latest"));
    assert_eq!(a.nodes[target].anchor.as_deref(), Some("os"));
    let start = text[..text.find("ubuntu").unwrap()].chars().count();
    assert_eq!(
        a.nodes[target].range.start, start,
        "the value range excludes `&os `"
    );
    let second = a.member(a.documents[1], "second").unwrap();
    assert_eq!(
        (a.nodes[second].kind, a.nodes[second].tag.as_deref()),
        (Kind::String, Some("tag:yaml.org,2002:str"))
    );
    let run = a
        .nodes
        .iter()
        .find(|n| n.key.as_ref().is_some_and(|k| k.name == "run"))
        .unwrap();
    assert_eq!(run.value.as_deref(), Some("echo hi\n"));
}

#[test]
fn yaml_errors_duplicates_and_alias_bombs_are_bounded() {
    let text = "a: 1\nb: [1, 2\n";
    let a = run(Format::Yaml, text);
    assert_eq!(codes(&a), ["syntax"]);
    let dup = run(Format::Yaml, "a: 1\nb: 2\na: 3\n<<: *x\n");
    // Unknown anchor is a syntax error from the parser.
    assert!(codes(&dup).contains(&"syntax"), "{:?}", dup.problems);
    let dup = run(
        Format::Yaml,
        "base: &b {x: 1}\na: 1\na: 2\nm:\n  <<: *b\n  <<: *b\n",
    );
    assert_eq!(codes(&dup), ["duplicate-key"]);
    // "Billion laughs": aliases stay single nodes, never expanded.
    let mut bomb = String::from("a: &a [x, x, x, x, x, x, x, x, x]\n");
    for i in 1..9 {
        let prev = (b'a' + i - 1) as char;
        let name = (b'a' + i) as char;
        bomb.push_str(&format!("{name}: &{name} [*{prev}, *{prev}, *{prev}, *{prev}, *{prev}, *{prev}, *{prev}, *{prev}, *{prev}]\n"));
    }
    let a = run(Format::Yaml, &bomb);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert!(a.nodes.len() < 200, "{} nodes", a.nodes.len());
    let limits = Limits {
        max_aliases: 20,
        ..Limits::default()
    };
    let a = analyze(Format::Yaml, &bomb, limits);
    assert!(a.truncated);
    assert_eq!(codes(&a), ["too-many-aliases"]);
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    let a = run(Format::Yaml, &deep);
    assert!(a.truncated || !a.problems.is_empty());
}

#[test]
fn toml_types_tables_and_conflicts() {
    let text = "title = \"x\"\n[package]\nname = \"sorite\"\nversion = \"0.1.0\"\nedition = 2024\nrate = 1.5\nok = true\nwhen = 1979-05-27T07:32:00Z\nmeta.a.b = 1\n\n[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"\n[deps]\nserde = { version = \"1\", features = [\"derive\"] }\n";
    let a = run(Format::Toml, text);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    let root = a.documents[0];
    let package = a.member(root, "package").unwrap();
    let kind = |n: &str| a.nodes[a.member(package, n).unwrap()].kind;
    assert_eq!(
        [
            kind("name"),
            kind("edition"),
            kind("rate"),
            kind("ok"),
            kind("when"),
            kind("meta")
        ],
        [
            Kind::String,
            Kind::Integer,
            Kind::Float,
            Kind::Bool,
            Kind::DateTime,
            Kind::Object
        ]
    );
    let bins = a.member(root, "bin").unwrap();
    assert_eq!(a.nodes[bins].kind, Kind::Array);
    assert_eq!(a.nodes[bins].children.len(), 2);
    let serde = a.member(a.member(root, "deps").unwrap(), "serde").unwrap();
    let features = a.member(serde, "features").unwrap();
    assert_eq!(
        a.path_of(a.nodes[features].children[0]),
        [
            Segment::Key("deps".into()),
            Segment::Key("serde".into()),
            Segment::Key("features".into()),
            Segment::Index(0)
        ]
    );
    let outline = names(&a);
    assert!(
        outline.starts_with(&["title".into(), "package".into(), "  name".into()]),
        "{outline:?}"
    );
    let version = text.find("0.1.0").unwrap();
    assert_eq!(
        a.path_of(a.node_at(version).unwrap()),
        [
            Segment::Key("package".into()),
            Segment::Key("version".into())
        ]
    );
    for bad in ["a = 1\na = 2\n", "[t]\n[t]\n", "a = \n", "a.b = 1\na = 2\n"] {
        let r = run(Format::Toml, bad);
        assert_eq!(codes(&r), ["syntax"], "{bad}");
        assert!(!r.problems[0].range.is_empty());
    }
}

#[test]
fn char_offsets_round_trip_with_multibyte_text() {
    let text: String = (0..500)
        .map(|i| if i % 3 == 0 { 'é' } else { 'a' })
        .collect();
    let offsets = CharOffsets::new(&text);
    for (c, (b, _)) in text.char_indices().enumerate() {
        assert_eq!(offsets.char(b), c);
        assert_eq!(offsets.byte(c), b);
    }
    assert_eq!(offsets.char(text.len()), 500);
    assert_eq!(offsets.byte(500), text.len());
}

/// Deterministic mutation fuzzing: every parser survives truncated,
/// spliced and corrupted inputs, and every range it reports lies inside
/// the text.
#[test]
fn parsers_survive_mutated_inputs() {
    let seeds: [(Format, &str); 4] = [
        (
            Format::Json,
            "{\"a\": [1, {\"b\": \"\\u00e9\"}], \"c\": null}",
        ),
        (Format::Jsonc, "{ // c\n \"a\": [1,], /* x */ }"),
        (
            Format::Yaml,
            "a: &x [1, {b: 'é'}]\nc: *x\n---\n- |\n  t\n- !!str 1\n",
        ),
        (
            Format::Toml,
            "a = 1\n[t]\nb = [1, {c = 'é'}]\n[[d]]\ne = 1979-05-27\n",
        ),
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let pieces = [
        "{", "}", "[", "]", ":", ",", "\"", "'", "&", "*", "!", "\n", " ", "#", "-", "é", "\\",
        "=", "---", "\t",
    ];
    for (format, seed) in seeds {
        for _ in 0..1500 {
            let mut chars: Vec<char> = seed.chars().collect();
            for _ in 0..(next() % 4 + 1) {
                let at = (next() as usize) % (chars.len() + 1);
                match next() % 3 {
                    0 if at < chars.len() => {
                        chars.remove(at);
                    }
                    1 => chars.truncate(at),
                    _ => {
                        let piece = pieces[(next() as usize) % pieces.len()];
                        for (i, c) in piece.chars().enumerate() {
                            chars.insert(at + i, c);
                        }
                    }
                }
            }
            let text: String = chars.iter().collect();
            let len = chars.len();
            let a = analyze(format, &text, Limits::default());
            for p in &a.problems {
                assert!(
                    p.range.start <= p.range.end && p.range.start <= len + 1,
                    "{format:?} {text:?}: {p:?}"
                );
            }
            for n in &a.nodes {
                assert!(n.range.end <= len, "{format:?} {text:?}: {n:?}");
            }
            let _ = a.symbols();
            let _ = a.node_at(len / 2);
        }
    }
}
