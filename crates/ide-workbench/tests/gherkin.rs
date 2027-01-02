//! The rows of the Steps window (P4E-060).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::gherkin::{Book, EXTENSION};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::gherkin::{List, StepsModel, gaps, summary};

/// A book of real files: it has no other way to be made.
fn book(files: &[(&str, &str)]) -> Arc<Book> {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&root).unwrap();
    ide.read_gherkin().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while ide.reading_gherkin() {
        assert!(Instant::now() < end, "timed out");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
    assert_eq!(ide.gherkin_failure(), None);
    Arc::clone(ide.gherkin_book().unwrap())
}

const TEA: &str = "@shop\nFeature: Tea\n  Scenario: Buy\n    Given a shop\n    When I buy 2 teas\n    Then I pay\n\n  @slow\n  Scenario: Look\n    Given a shop\n";
const STEPS: &str = "const { Given, When } = require('@cucumber/cucumber');\nGiven('a shop', () => {});\nGiven(/^a (shop|bar)$/, () => {});\nWhen('I buy {int} tea(s)', () => {});\nWhen('I {go', () => {});\n";

fn said(model: &StepsModel) -> Vec<String> {
    let all = model.rows().iter();
    all.map(|r| format!("{}{}", "  ".repeat(r.level - 1), r.said()))
        .collect()
}

#[test]
fn steps_definitions_and_tags_are_listed() {
    let book = book(&[
        ("package.json", "{}"),
        ("tea.feature", TEA),
        ("steps.js", STEPS),
    ]);
    assert_eq!(
        summary(&book),
        "1 feature file, 4 steps, 4 step definitions, 1 without a definition, 2 with more than one."
    );
    assert_eq!(
        gaps(&book),
        ["1 step definition cannot be tried. They are under Definitions."]
    );
    let mut model = StepsModel::default();
    model.view(&book);
    assert_eq!(
        said(&model),
        [
            "Tea, tea.feature, 3",
            "  Given a shop, 2 definitions fit, line 4",
            "  Then I pay, no definition, line 6",
            "  Given a shop, 2 definitions fit, line 10",
        ]
    );
    model.step(1);
    model.step(1);
    let detail = model.detail().unwrap();
    assert_eq!(detail.title, "Given a shop");
    let buttons: Vec<&str> = detail.places.iter().map(|(b, _)| b.as_str()).collect();
    assert_eq!(
        buttons,
        [
            "Go to tea.feature:4",
            "Definition in steps.js:2",
            "Definition in steps.js:3"
        ]
    );
    assert!(detail.write.is_none());
    model.step(1);
    let write = model.detail().unwrap().write.unwrap();
    assert_eq!((write.line, write.files[0].1.as_str()), (5, "steps.js"));

    model.list = List::Definitions;
    model.view(&book);
    assert_eq!(said(&model), ["steps.js, 4"]);
    let file = model.rows()[0].clone();
    model.toggle(&file);
    model.view(&book);
    assert_eq!(
        said(&model),
        [
            "steps.js, 4",
            "  Given a shop, 2 steps, line 2",
            "  Given ^a (shop|bar)$, 2 steps, line 3",
            "  When I buy {int} tea(s), 1 step, line 4",
            "  When I {go, wrong, line 5",
        ]
    );
    let broken = model.rows()[4].clone();
    model.choose(&broken);
    assert!(model.detail().unwrap().said[0].starts_with("It is wrong"));

    model.list = List::Unused;
    model.view(&book);
    assert!(model.rows().is_empty());
    model.list = List::Tags;
    model.filter = "slow".into();
    model.view(&book);
    assert_eq!(said(&model), ["@slow, 1", "  Tea, tea.feature:8"]);
    model.list = List::Features;
    model.filter.clear();
    model.view(&book);
    assert_eq!(said(&model), ["Tea, tea.feature, 2 scenarios, 2 runs"]);
}
