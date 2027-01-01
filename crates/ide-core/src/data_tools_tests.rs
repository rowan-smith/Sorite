use super::*;

fn input(text: &str, format: Option<Format>) -> Input {
    Input {
        text: text.into(),
        format,
        offset: 0,
    }
}

fn run(text: &str, format: Option<Format>, tool: Tool) -> Answer {
    Request {
        input: input(text, format),
        tool,
    }
    .run()
}

fn converted(text: &str, format: Option<Format>, target: Target) -> (String, Vec<String>) {
    match run(text, format, Tool::Convert(target)) {
        Answer::Text { text, notes, .. } => (text, notes),
        Answer::Refused(why) => panic!("{why}"),
        other => panic!("{other:?}"),
    }
}

fn refused(text: &str, format: Option<Format>, tool: Tool) -> String {
    match run(text, format, tool) {
        Answer::Refused(why) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_format_comes_back_through_the_others() {
    let json = "{\n  \"name\": \"a: b\",\n  \"on\": [\n    1,\n    2.50,\n    \"no\"\n  ],\n  \"in\": {\n    \"x\": true,\n    \"y\": \"é\\n\"\n  }\n}\n";
    for via in [Target::Json, Target::Yaml, Target::Toml] {
        let (text, notes) = converted(json, Some(Format::Json), via);
        assert!(notes.is_empty(), "{notes:?}");
        let format = match via {
            Target::Json => Format::Json,
            Target::Yaml => Format::Yaml,
            Target::Toml => Format::Toml,
        };
        assert_eq!(
            converted(&text, Some(format), Target::Json).0,
            json,
            "{text}"
        );
        // And when nobody says which format it is.
        assert_eq!(converted(&text, None, Target::Json).0, json, "{text}");
    }
}

#[test]
fn hard_texts_survive_yaml_and_toml() {
    for text in [
        "",
        " ",
        "~",
        "null",
        "1",
        "0x1",
        "1e3",
        "1_0",
        ".5",
        "-",
        "- a",
        "a: b",
        "a #b",
        "#a",
        "a\tb",
        "\u{85}",
        "\u{2028}",
        "\u{feff}",
        "it's",
        "\"q\"",
        "%a",
        "@a",
        "`a`",
        "yes",
        "2026-01-01",
        "12:30",
        "{a}",
        "[a]",
        "a,b",
        "!t",
        "&a",
        "*a",
        "|",
        ">",
        "=",
        "a:",
        "é𝄞",
        "\u{7f}",
        "\0",
        "\r\n",
        "...",
        "---",
        "--- a",
        "<<",
        "?",
        "? a",
        "+1",
        "+.inf",
    ] {
        let json = format!(
            "{{\n  {}: {}\n}}\n",
            serde_json::json!(text),
            serde_json::json!([text])
        );
        for via in [Target::Yaml, Target::Toml] {
            let (made, _) = converted(&json, Some(Format::Json), via);
            let format = if via == Target::Yaml {
                Format::Yaml
            } else {
                Format::Toml
            };
            let (back, _) = converted(&made, Some(format), Target::Json);
            let (is, was): (serde_json::Value, serde_json::Value) = (
                serde_json::from_str(&back).unwrap(),
                serde_json::from_str(&json).unwrap(),
            );
            assert_eq!(is, was, "{made}");
        }
    }
}

#[test]
fn what_a_conversion_loses_is_said() {
    let yaml = "# top\nbase: &b\n  a: 1\nnext:\n  <<: *b\n  c: '#no'\nlast: *b\n";
    let (text, notes) = converted(yaml, Some(Format::Yaml), Target::Json);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({"base":{"a":1},"next":{"c":"#no","a":1},"last":{"a":1}})
    );
    let notes = notes.join(" ");
    for said in ["Comments are not", "Aliases of YAML", "Merged members"] {
        assert!(notes.contains(said), "{notes}");
    }
    let (_, notes) = converted("a = '#x' \nb = \"//\"\n", Some(Format::Toml), Target::Yaml);
    assert!(notes.is_empty(), "{notes:?}");
    let (text, notes) = converted("a: 1\n---\na: 2\n", Some(Format::Yaml), Target::Json);
    assert!(text.starts_with("[\n") && notes[0].contains("2 documents"));
}

#[test]
fn a_small_text_that_stands_for_a_lot_is_refused() {
    let mut yaml = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12 {
        let names = vec![format!("*a{}", i - 1); 10].join(", ");
        yaml += &format!("a{i}: &a{i} [{names}]\n");
    }
    let why = refused(&yaml, Some(Format::Yaml), Tool::Convert(Target::Json));
    assert!(why.contains("too much data"), "{why}");
    let deep = "[".repeat(5000) + &"]".repeat(5000);
    refused(&deep, Some(Format::Json), Tool::Convert(Target::Yaml));
    let large = "a".repeat(MAX_INPUT + 1);
    assert!(refused(&large, None, Tool::Hashes).contains("larger"));
}

#[test]
fn a_mistake_is_named_with_its_line() {
    let why = refused(
        "{\n \"a\": 1,\n \"b\" 2\n}",
        Some(Format::Json),
        Tool::Convert(Target::Yaml),
    );
    assert!(why.contains("JSON has a mistake in line 3"), "{why}");
    let why = refused("{}", None, Tool::Query("$.[".into()));
    assert!(why.contains("Character 3 of the query"), "{why}");
}

#[test]
fn places_are_those_of_the_document() {
    let text = "{\"é\": [1, {\"x\": \"yes\"}]}";
    let request = Request {
        input: Input {
            text: text.into(),
            format: Some(Format::Json),
            offset: 100,
        },
        tool: Tool::Query("$..x".into()),
    };
    let Answer::Matches { rows, more } = request.run() else {
        panic!()
    };
    assert!(!more);
    let at = text.chars().position(|c| c == 'y').unwrap() - 1;
    assert_eq!(rows[0].range, Some(100 + at..100 + at + 5));
    assert_eq!(rows[0].place, "$['é'][1].x");
    assert_eq!(rows[0].look.as_deref(), Some("\"yes\""));
}

#[test]
fn two_formats_are_compared_by_what_they_say() {
    let other = input("b = [1, 2]\na = 1.0\nc = 'x'\n", Some(Format::Toml));
    let tool = Tool::Compare(other, Lists::InOrder);
    let Answer::Changes { rows, .. } = run("a: 1\nb: [1, 3]\n", Some(Format::Yaml), tool) else {
        panic!()
    };
    let said: Vec<_> = rows
        .iter()
        .map(|r| (&*r.place, r.look.as_deref(), r.other.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            ("$.b[1]", Some("3"), Some("2")),
            ("$.c", None, Some("\"x\""))
        ]
    );
}

#[test]
fn nothing_that_was_asked_is_in_the_debug_text() {
    let secret = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJzZWNyZXQifQ.AAAA";
    let request = Request {
        input: input(secret, None),
        tool: Tool::Token(Key("hunter2".into())),
    };
    let answer = request.run();
    assert!(matches!(&answer, Answer::Token(t) if t.signature == Some(Signature::Differs)));
    let said = format!("{request:?} {answer:?}");
    for not in ["eyJ", "hunter2", "secret"] {
        assert!(!said.contains(not), "{said}");
    }
}

/// Time of a tool on the background thread, by size.
#[test]
#[ignore = "measures; run it alone in an optimised build"]
fn what_data_tools_cost() {
    for mib in [0.1, 1.0, 7.9] {
        let item = |i: usize| {
            format!(
                "{{\"id\": {i}, \"name\": \"Item number {i}\", \"tags\": [\"a\", \"b\"], \"price\": {i}.50}}"
            )
        };
        let mut items = Vec::new();
        let mut size = 0;
        while (size as f64) < mib * 1024.0 * 1024.0 {
            items.push(item(items.len()));
            size += items.last().unwrap().len() + 2;
        }
        let text = format!("[{}]", items.join(",\n"));
        for (name, tool) in [
            ("query", Tool::Query("$[?@.price > 100].name".into())),
            ("convert", Tool::Convert(Target::Yaml)),
            ("compare", {
                let other = text.replacen("number 7\"", "number seven\"", 1);
                Tool::Compare(input(&other, Some(Format::Json)), Lists::InOrder)
            }),
            ("hashes", Tool::Hashes),
        ] {
            let t = std::time::Instant::now();
            let answer = run(&text, Some(Format::Json), tool);
            let took = t.elapsed();
            let said = match &answer {
                Answer::Refused(why) => why.clone(),
                other => format!("{other:?}"),
            };
            println!(
                "{mib} MiB, {} items, {name}: {took:.1?} {said}",
                items.len()
            );
        }
    }
}
