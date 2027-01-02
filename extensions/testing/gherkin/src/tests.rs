use super::api::{Dialect, Extent, Parameter, Pattern};
use super::*;
use ide_language_api::LanguageId;
use ide_language_api::analysis::{
    Analyser, AnalysisBudget, AnalysisLimits, AnalysisRequest, FormatOptions, FormatOutcome,
};
use ide_language_api::provider::CancelToken;
use std::time::{Duration, Instant};

const SHOP: &str = "# The shop\n@shop @slow # not a tag\nFeature: Basket\n  As a buyer\n  I want * to buy\n\n  Background:\n    Given a basket\n\n  Rule: Money\n    Background:\n      Given I have 5 coins\n\n    @buy\n    Scenario Outline: Buy <what>\n      When I buy a <what> for <price>\n        | a \\| b | c |\n        | d     | \\n |\n      And I say\n        \"\"\"json\n        {\n          \"x\": \\\"\\\"\\\"\n        \"\"\"\n      Then it is mine\n\n      @cheap\n      Examples: Cheap\n        | what | price |\n        | tea  | 1     |\n        | cup  | 2     |\n\n  Example: Nothing\n";

fn read_it(text: &str) -> Feature {
    read(text, "en").unwrap()
}

fn faults(text: &str) -> Vec<String> {
    let read = read_it(text);
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    let all = read.faults.iter();
    all.map(|f| format!("{} {}", line(f.at.start), f.message))
        .collect()
}

#[test]
fn a_feature_is_read() {
    let f = read_it(SHOP);
    assert!(f.faults.is_empty(), "{:?}", f.faults);
    let blocks: Vec<(BlockKind, &str, Option<usize>)> = (f.blocks.iter())
        .map(|b| (b.kind, b.name.as_str(), b.parent))
        .collect();
    assert_eq!(
        blocks,
        [
            (BlockKind::Feature, "Basket", None),
            (BlockKind::Background, "", Some(0)),
            (BlockKind::Rule, "Money", Some(0)),
            (BlockKind::Background, "", Some(2)),
            (BlockKind::Scenario, "Buy <what>", Some(2)),
            (BlockKind::Examples, "Cheap", Some(4)),
            (BlockKind::Scenario, "Nothing", Some(2)),
        ]
    );
    let tags: Vec<&str> = f.blocks[0].tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tags, ["@shop", "@slow"]);
    let steps = &f.blocks[4].steps;
    assert_eq!(steps[1].kind, StepKind::When);
    assert_eq!(steps[1].keyword, "And");
    let rows = steps[0].table.as_ref().unwrap();
    assert_eq!(rows[0].cells[0].text, "a | b");
    assert_eq!(&SHOP[rows[0].cells[0].at.clone()], "a \\| b");
    assert_eq!(rows[1].cells[1].text, "\n");
    let text = "{\n  \"x\": \"\"\"".to_owned();
    let media = "json".to_owned();
    assert_eq!(steps[1].text_below, Some(DocText { media, text }));
    assert_eq!(&SHOP[steps[2].text_at.clone()], "it is mine");
}

#[test]
fn a_scenario_runs_once_for_each_row() {
    let f = read_it(SHOP);
    let (all, more) = cases(&f, 10);
    assert!(!more);
    let said: Vec<String> = (all.iter())
        .map(|c| {
            let steps: Vec<&str> = c.steps.iter().map(|s| s.text.as_str()).collect();
            format!("{} {} {}", c.name, c.tags.join(""), steps.join("; "))
        })
        .collect();
    assert_eq!(
        said,
        [
            "Buy tea @shop@slow@buy@cheap a basket; I have 5 coins; I buy a tea for 1; I say; it is mine",
            "Buy cup @shop@slow@buy@cheap a basket; I have 5 coins; I buy a cup for 2; I say; it is mine",
            "Nothing @shop@slow ",
        ]
    );
    assert_eq!(cases(&f, 1).0.len(), 1);
    assert!(cases(&f, 1).1);
}

#[test]
fn every_language_of_cucumber_is_read() {
    assert!(languages().len() >= 80);
    let german = "# language: de\nFunktionalität: Korb\n  Szenario: Kaufen\n    Angenommen ich habe Geld\n    Und Zeit\n    Dann *\n";
    let f = read_it(german);
    assert!(f.faults.is_empty(), "{:?}", f.faults);
    assert_eq!(f.language, "de");
    let kinds: Vec<StepKind> = f.blocks[1].steps.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [StepKind::Given, StepKind::Given, StepKind::Then]);
    // Words without a space after them, and a file whose language the
    // project says.
    let japanese = "機能: 店\n  シナリオ: 買う\n    前提お金がある\n    もし買う\n";
    let f = read(japanese, "ja").unwrap();
    assert!(f.faults.is_empty(), "{:?}", f.faults);
    assert_eq!(f.blocks[1].steps[0].text, "お金がある");
    for (code, words) in languages() {
        let (blocks, steps) = words.all();
        let text = format!("# language: {code}\n");
        let feature = blocks.take(1).count();
        assert!(feature == 1 && steps.count() > 4, "{text}");
    }
}

#[test]
fn faults_are_said_and_the_rest_is_read() {
    assert_eq!(
        faults("Scenario: A\n"),
        ["1 This belongs into a feature, and there is none."]
    );
    assert_eq!(faults("Hello\nYou\n"), ["1 A file begins with “Feature:”."]);
    assert_eq!(
        faults("# language: xx\nFeature: A\n"),
        ["1 Cucumber knows no language “xx”."]
    );
    let text = "Feature: A\n  Scenario: B\n    Given c\n    nothing\n    | a | b |\n    | c |\n    | d | e\n    Then f\n      \"\"\"\n      never closed\n";
    assert_eq!(
        faults(text),
        [
            "4 This is no step: it begins with none of the words for one.",
            "6 This row has 1 cells and the first has 2.",
            "7 A row ends with |.",
            "7 This row has 1 cells and the first has 2.",
            "9 This text is not closed by \"\"\"."
        ]
    );
    let text = "Feature: A\n  @x y\n  Background:\n  Examples:\n    | a |\n  Scenario: B\n  Background:\nFeature: C\n@end\n";
    assert_eq!(
        faults(text),
        [
            "2 A background has no tags.",
            "2 A tag begins with @ and has no space in it.",
            "4 Examples belong to a scenario.",
            "7 There is a background already.",
            "8 A file has one feature.",
            "9 This tag stands at nothing.",
        ]
    );
}

#[test]
fn nothing_written_breaks_it() {
    let parts = [
        "Feature:",
        "@",
        "|",
        "\\",
        "\n",
        " ",
        "\"\"\"",
        "```",
        "Given ",
        "é",
        "Examples:",
        "#",
        "<a>",
        "Scenario: ",
        "* ",
        "\r\n",
        "\u{feff}",
        "Rule:",
        "ü|",
    ];
    let mut n = 7_u64;
    for _ in 0..4_000 {
        let mut text = String::new();
        for _ in 0..12 {
            n = n
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            text += parts[(n >> 33) as usize % parts.len()];
        }
        let f = read_it(&text);
        for fault in &f.faults {
            assert!(text.get(fault.at.clone()).is_some(), "{text:?}");
        }
        for step in f.blocks.iter().flat_map(|b| &b.steps) {
            assert!(text.get(step.text_at.clone()).is_some(), "{text:?}");
        }
        cases(&f, 100);
        let _ = compile(&Pattern::Expression(text), &[]);
    }
}

fn of(pattern: &Pattern, step: &str) -> Option<Vec<String>> {
    let found = compile(pattern, &[]).unwrap().matches(step)?;
    assert!(step.starts_with(&beginning(pattern)), "{pattern:?}");
    Some(found.into_iter().map(|r| step[r].to_owned()).collect())
}

#[test]
fn a_step_finds_its_expression() {
    let of = |source: &str, step: &str| of(&Pattern::Expression(source.into()), step);
    let said = |all: &[&str]| Some(all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        of("I have {int} cucumber(s)", "I have 42 cucumbers"),
        said(&["42"])
    );
    assert_eq!(
        of("I have {int} cucumber(s)", "I have 1 cucumber"),
        said(&["1"])
    );
    assert_eq!(of("I have {int} cucumber(s)", "I have 1.5 cucumbers"), None);
    assert_eq!(of("say {string}", "say \"b c\""), said(&["\"b c\""]));
    assert_eq!(of("say {string}", "say 'b c'"), said(&["'b c'"]));
    assert_eq!(of("the cat/dog(s) ran", "the dogs ran"), said(&[]));
    assert_eq!(of("the cat/dog(s) ran", "the cats ran"), None);
    assert_eq!(
        of("{float} is \\{x} or a\\/b", "-1.5 is {x} or a/b"),
        said(&["-1.5"])
    );
    assert_eq!(
        of("{} (or two words) end", "all of it or two words end"),
        said(&["all of it"])
    );
    let wrong = |source: &str| compile(&Pattern::Expression(source.into()), &[]).unwrap_err();
    for source in [
        "a ()",
        "a (b",
        "a {b",
        "a/ b",
        "a ({int})",
        "a {string}/{word}",
    ] {
        assert!(matches!(wrong(source), Why::Wrong(_)), "{source}");
    }
    let unknown = compile(&Pattern::Expression("a {colour}".into()), &[]).unwrap();
    assert_eq!(unknown.unknown, ["colour"]);
    let colour = Parameter {
        name: "colour".into(),
        expressions: Some(vec!["red".into(), "blue|green".into()]),
        dialect: Dialect::Java,
        at: 0..0,
    };
    let known = compile(&Pattern::Expression("a {colour} b".into()), &[&colour]).unwrap();
    assert!(known.unknown.is_empty());
    assert!(known.matches("a green b").is_some() && known.matches("a pink b").is_none());
}

#[test]
fn a_step_finds_other_patterns() {
    let regex = |source: &str, dialect, extent| Pattern::Regex {
        source: source.into(),
        dialect,
        extent,
        ignore_case: false,
    };
    let js = regex(r"buy (\d+) [\w[]+$", Dialect::JavaScript, Extent::Anywhere);
    assert_eq!(of(&js, "I buy 3 te[as"), Some(vec!["3".to_owned()]));
    assert_eq!(of(&js, "I buy ٣ teas"), None);
    let whole = regex("a|b", Dialect::DotNet, Extent::Whole);
    assert!(of(&whole, "a").is_some() && of(&whole, "ab").is_none());
    let ahead = regex("(?=x)x", Dialect::Java, Extent::Anywhere);
    assert!(matches!(compile(&ahead, &[]), Err(Why::NotRead(_))));
    let parse = |source: &str| Pattern::Parse {
        source: source.into(),
        ignore_case: false,
    };
    assert_eq!(
        of(
            &parse("{n:d} eggs for {who} {{now}}"),
            "12 eggs for my aunt {now}"
        ),
        Some(vec!["12".to_owned(), "my aunt".to_owned()])
    );
    assert!(compile(&parse("{a:d?}"), &[]).is_err());
    assert!(compile(&parse("{a"), &[]).is_err());
    let words = Pattern::Words("a (b)".into());
    assert!(of(&words, "a (b)").is_some() && of(&words, "a b").is_none());
}

#[test]
fn an_example_fits_its_own_pattern() {
    let expression = |s: &str| Pattern::Expression(s.into());
    let parse = |s: &str| Pattern::Parse {
        source: s.into(),
        ignore_case: false,
    };
    for (pattern, step) in [
        (expression("I have {int} cucumber(s)"), "I have 1 cucumber"),
        (
            expression("it costs/is {float} in\\/out"),
            "it costs 1.5 in/out",
        ),
        (expression("{} says {string}"), "text says \"text\""),
        (parse("{who} has {n:d} {{eggs}}"), "who has 1 {eggs}"),
        (Pattern::Words("a {b}".into()), "a {b}"),
    ] {
        assert_eq!(example(&pattern).as_deref(), Some(step));
        assert!(of(&pattern, step).is_some(), "{pattern:?}");
    }
    assert_eq!(example(&Pattern::Unread("x".into())), None);
}

#[test]
fn a_pattern_says_what_its_steps_begin_with() {
    let expression = |s: &str| beginning(&Pattern::Expression(s.into()));
    assert_eq!(expression("I have {int} cups"), "I have ");
    assert_eq!(expression("cup(s) of tea"), "cup");
    assert_eq!(expression("the cup/mug is full"), "the ");
    assert_eq!(expression("the cup(s)/mug is full"), "the ");
    assert_eq!(expression("a \\(big"), "a ");
    assert_eq!(expression("all of it"), "all of it");
    let regex = |source: &str, extent, ignore_case| {
        beginning(&Pattern::Regex {
            source: source.into(),
            dialect: Dialect::Java,
            extent,
            ignore_case,
        })
    };
    assert_eq!(regex("^I have (\\d+)$", Extent::Anywhere, false), "I have ");
    assert_eq!(regex("I have", Extent::Anywhere, false), "");
    assert_eq!(regex("I have", Extent::Start, true), "");
    assert_eq!(regex("cups? of", Extent::Whole, false), "cup");
    assert_eq!(regex("^a|b$", Extent::Whole, false), "");
    assert_eq!(regex("a [|] (b|c)", Extent::Whole, false), "a ");
}

#[test]
fn a_new_step_gets_an_expression() {
    let (said, kinds) = expression_for("I pay 2.50 for 3 \"green teas\" (or a/b) in T2");
    assert_eq!(said, "I pay {float} for {int} {string} \\(or a\\/b) in T2");
    assert_eq!(kinds, ["float", "int", "string"]);
    let step = "I pay 2.50 for 3 \"green teas\" (or a/b) in T2";
    assert!(of(&Pattern::Expression(said), step).is_some());
}

/// Compare with the compatibility kit of Cucumber, when its folder is
/// named. It is not a part of Sorite.
#[test]
fn the_compatibility_kit() {
    let Ok(folder) = std::env::var("CUCUMBER_KIT") else {
        return;
    };
    let mut all = Vec::new();
    for sample in std::fs::read_dir(folder).unwrap().flatten() {
        for file in std::fs::read_dir(sample.path()).unwrap().flatten() {
            if file.path().extension().is_some_and(|e| e == "ndjson") {
                all.push(file.path());
            }
        }
    }
    all.sort();
    let (mut features, mut runs, mut steps, mut definitions) = (0, 0, 0, 0);
    for path in &all {
        let text = std::fs::read_to_string(path).unwrap();
        let said: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let of = |key: &str| said.iter().filter_map(|v| v.get(key)).collect::<Vec<_>>();
        let parameters: Vec<Parameter> = (of("parameterType").iter())
            .map(|p| Parameter {
                name: p["name"].as_str().unwrap().into(),
                expressions: serde_json::from_value(p["regularExpressions"].clone()).ok(),
                dialect: Dialect::JavaScript,
                at: 0..0,
            })
            .collect();
        let parameters: Vec<&Parameter> = parameters.iter().collect();
        let matchers: Vec<(String, Matcher)> = (of("stepDefinition").iter())
            .map(|d| {
                let source: String = d["pattern"]["source"].as_str().unwrap().into();
                let pattern = if d["pattern"]["type"] == "REGULAR_EXPRESSION" {
                    Pattern::Regex {
                        source,
                        dialect: Dialect::JavaScript,
                        extent: Extent::Anywhere,
                        ignore_case: false,
                    }
                } else {
                    Pattern::Expression(source)
                };
                definitions += 1;
                let id = d["id"].as_str().unwrap().to_owned();
                (id, compile(&pattern, &parameters).expect("it can be tried"))
            })
            .collect();
        let tests = of("testCase");
        for source in of("source") {
            if source["mediaType"] != "text/x.cucumber.gherkin+plain" {
                continue;
            }
            features += 1;
            let uri = &source["uri"];
            let read = read_it(source["data"].as_str().unwrap());
            assert!(read.faults.is_empty(), "{uri}: {:?}", read.faults);
            let (mine, _) = cases(&read, 1_000);
            let pickles = of("pickle");
            let theirs: Vec<_> = pickles.iter().filter(|p| &p["uri"] == uri).collect();
            assert_eq!(mine.len(), theirs.len(), "{uri}");
            for (mine, pickle) in mine.iter().zip(theirs) {
                runs += 1;
                assert_eq!(mine.name, pickle["name"].as_str().unwrap(), "{uri}");
                let list = |of: &serde_json::Value, key: &str| -> Vec<String> {
                    let all = of.as_array().unwrap().iter();
                    all.map(|t| t[key].as_str().unwrap().into()).collect()
                };
                assert_eq!(mine.tags, list(&pickle["tags"], "name"), "{uri}");
                let texts: Vec<String> = mine.steps.iter().map(|s| s.text.clone()).collect();
                assert_eq!(texts, list(&pickle["steps"], "text"), "{uri}");
                for (step, their) in mine.steps.iter().zip(pickle["steps"].as_array().unwrap()) {
                    let (b, s) = step.step;
                    let kind = match read.blocks[b].steps[s].kind {
                        StepKind::Given => "Context",
                        StepKind::When => "Action",
                        StepKind::Then => "Outcome",
                        StepKind::Any => "Unknown",
                    };
                    assert_eq!(kind, their["type"], "{uri}: {}", step.text);
                    let run = (tests.iter())
                        .flat_map(|t| t["testSteps"].as_array().unwrap())
                        .find(|t| t["pickleStepId"] == their["id"]);
                    let Some(run) = run else { continue };
                    steps += 1;
                    let fits = matchers
                        .iter()
                        .filter(|(_, m)| m.matches(&step.text).is_some());
                    let fits: Vec<&str> = fits.map(|(id, _)| id.as_str()).collect();
                    let want: Vec<String> =
                        serde_json::from_value(run["stepDefinitionIds"].clone()).unwrap();
                    assert_eq!(fits, want, "{uri}: {}", step.text);
                    for (id, m) in matchers
                        .iter()
                        .filter(|(id, _)| fits.contains(&id.as_str()))
                    {
                        let n = want.iter().position(|w| w == id).unwrap();
                        let args = &run["stepMatchArgumentsLists"][n]["stepMatchArguments"];
                        let theirs: Vec<&str> = (args.as_array().unwrap().iter())
                            .filter_map(|a| a["group"]["value"].as_str())
                            .filter(|a| !a.is_empty())
                            .collect();
                        let places = m.matches(&step.text).unwrap();
                        let mine: Vec<&str> =
                            places.iter().map(|r| &step.text[r.clone()]).collect();
                        assert_eq!(mine, theirs, "{uri}: {}", step.text);
                    }
                }
            }
        }
    }
    println!("KIT {features} features, {runs} cases, {steps} steps, {definitions} definitions");
    assert!(features > 20);
}

fn with<T>(text: &str, run: impl FnOnce(&AnalysisRequest<'_>) -> T) -> T {
    let language = LanguageId::new(LANGUAGE);
    let budget = AnalysisBudget::new(CancelToken::new(), Instant::now() + Duration::from_secs(5));
    let limits = AnalysisLimits::DEFAULT;
    run(&AnalysisRequest {
        language: &language,
        revision: 1,
        text,
        settings: &[],
        state: None,
        budget: &budget,
        limits: &limits,
    })
}

#[test]
fn the_editor_gets_an_outline_and_columns() {
    let found = with(SHOP, |r| GherkinAnalyser.analyse(r).unwrap());
    assert!(found.diagnostics.is_empty(), "{:?}", found.diagnostics);
    let outline: Vec<String> = (found.outline.iter())
        .map(|i| {
            format!(
                "{} {} {}",
                i.depth,
                i.name,
                i.detail.as_deref().unwrap_or("-")
            )
        })
        .collect();
    assert_eq!(
        outline,
        [
            "0 Basket Feature",
            "1 Background -",
            "1 Money Rule",
            "2 Background -",
            "2 Buy <what> Scenario Outline",
            "3 Cheap Examples",
            "2 Nothing Example",
        ]
    );
    assert!(SHOP[found.outline[2].range.clone()].ends_with("Example: Nothing"));
    assert!(SHOP[found.outline[4].range.clone()].ends_with("| cup  | 2     |"));
    let what = &found.names[0];
    assert_eq!(&SHOP[what.definition.clone()], "what");
    assert_eq!(what.uses.len(), 2);
    // Every fold has several lines.
    assert!(found.folds.len() > 4);

    let text = "Feature: A\n  Scenario: B <x>\n    Given <y> and <b>\n    Examples:\n      | y | z |\n    Examples:\n      | z | x |\n";
    let found = with(text, |r| GherkinAnalyser.analyse(r).unwrap());
    let said: Vec<&str> = found
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        said,
        [
            "Not all examples have a column x.",
            "Not all examples have a column y.",
            "No column of the examples is called b.",
            "No step uses <z>.",
        ]
    );
}

#[test]
fn words_are_offered() {
    let offer = |text: &str| -> Vec<String> {
        let at = text.find('¦').unwrap();
        let text = text.replacen('¦', "", 1);
        let all = with(&text, |r| GherkinAnalyser.complete(r, at).unwrap());
        all.into_iter().map(|c| c.insert).collect()
    };
    assert_eq!(offer("F¦"), ["Feature: "]);
    assert_eq!(offer("Feature: A\n  Scenario: B\n    W¦"), ["When "]);
    assert_eq!(
        offer("Feature: A\n  Sc¦"),
        [
            "Scenario: ",
            "Scenario Outline: ",
            "Scenario Template: ",
            "Scenarios: "
        ]
    );
    assert_eq!(
        offer("# language: de\nFunktion: A\n  Szenario: B\n    Ange¦"),
        ["Angenommen "]
    );
    assert_eq!(offer("@slow\nFeature: A\n  @¦\n"), ["slow"]);
    assert_eq!(
        offer("Feature: A\n  Scenario: B\n    Given <¦\n    Examples:\n      | size | x |\n"),
        ["size>", "x>"]
    );
    assert!(offer("Feature: A\n  Scenario: B\n    Given a ¦").is_empty());
}

#[test]
fn tables_are_put_straight() {
    let text = "Feature: A\n  Scenario: B\n    Given c\n      | name | n |\n     |tea \\| é|10|\n    Then d\n      | open |\n      | x\n";
    let edits = with(text, |r| {
        let options = FormatOptions {
            tab_size: 2,
            insert_spaces: true,
        };
        GherkinAnalyser.format(r, None, options).unwrap()
    });
    let FormatOutcome::Complete { edits } = edits else {
        panic!("{edits:?}");
    };
    let mut out = text.to_owned();
    for edit in edits.into_iter().rev() {
        out.replace_range(edit.range, &edit.text);
    }
    assert_eq!(
        out,
        "Feature: A\n  Scenario: B\n    Given c\n      | name     | n  |\n      | tea \\| é | 10 |\n    Then d\n      | open |\n      | x\n"
    );
    assert_eq!(cases(&read_it(&out), 9), { cases(&read_it(text), 9) });
}
