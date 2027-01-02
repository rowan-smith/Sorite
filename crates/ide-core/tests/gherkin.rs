//! Cucumber / Gherkin in the core (P4E-060): steps of open files, the way to
//! their definitions and back, and definitions that are written.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::gherkin::{Book, EXTENSION, Fit, SOURCE, VIEW};
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::text::{EditCommand, Selection};
use ide_core::transaction::EditProposal;
use ide_core::{Ide, IdeEvent, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn wait(&mut self, what: &str, done: impl Fn(&Ide) -> bool) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut said = Vec::new();
        while !done(&self.ide) {
            assert!(Instant::now() < end, "timed out: {what}");
            said.extend(self.step());
        }
        said
    }

    fn step(&mut self) -> Vec<String> {
        let mut events = self.ide.poll(Instant::now());
        events.extend(self.ide.wait_for_background(Duration::from_millis(5)));
        let said = events.into_iter().filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(n.text().to_owned()),
            _ => None,
        });
        said.collect()
    }

    fn open(&mut self, name: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(name)).unwrap()
    }

    /// Put the caret behind these words.
    fn caret(&mut self, id: DocumentId, after: &str) {
        let text = self.ide.document(id).unwrap().text.text();
        let at = text.find(after).unwrap() + after.len();
        let at = text[..at].chars().count();
        self.ide.set_selection(id, Selection::caret(at));
    }

    fn book(&mut self) -> Arc<Book> {
        self.ide.read_gherkin().unwrap();
        self.wait("the book", |ide| !ide.reading_gherkin());
        assert_eq!(self.ide.gherkin_failure(), None);
        Arc::clone(self.ide.gherkin_book().unwrap())
    }

    fn proposal(&mut self) -> Result<EditProposal, String> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < end, "timed out: the proposal");
            if let Some(said) = self.step().into_iter().next() {
                return Err(said);
            }
            if let Some(proposal) = self.ide.take_gherkin_proposal() {
                return Ok(proposal);
            }
        }
    }

    /// Where the caret of the open file `name` is.
    fn line_of(&self, name: &str) -> Option<usize> {
        let doc = self.ide.documents().find(|d| d.path.ends_with(name))?;
        Some(doc.text.char_to_line(doc.selection.head) + 1)
    }
}

/// `line code` of what is among the problems of an open file.
fn shown(ide: &Ide, id: DocumentId) -> Vec<String> {
    let doc = ide.document(id).unwrap();
    let ours = (doc.diagnostics.iter()).filter(|d| d.source.as_deref() == Some(SOURCE));
    ours.map(|d| {
        let line = doc.text.char_to_line(d.range.start) + 1;
        format!("{line} {}", d.code.as_deref().unwrap_or(""))
    })
    .collect()
}

/// Each step with the lines of its definitions.
fn fits(book: &Book, feature: &str) -> Vec<String> {
    let file = book.features.iter().find(|f| f.label == feature).unwrap();
    let places = |all: &[usize]| {
        let all = all.iter().map(|d| {
            let d = &book.definitions[*d];
            format!("{}:{}", d.label, d.line + 1)
        });
        all.collect::<Vec<_>>().join(" ")
    };
    let steps = file.steps.iter().map(|s| {
        let fit = match &s.fit {
            Fit::Found(all) => places(all),
            Fit::Elsewhere(all) => format!("elsewhere {}", places(all)),
            Fit::Several(all) => format!("several {}", places(all)),
            Fit::Missing => "missing".into(),
            Fit::NotKnown(why) => format!("? {why}"),
        };
        format!("{} {fit}", s.line + 1)
    });
    steps.collect()
}

const BASKET: &str = "@shop\nFeature: Basket é\n  Background:\n    Given an empty basket\n\n  @slow\n  Scenario Outline: Add <what>\n    When I add <count> <what>\n    Then the basket has <count> things\n    And it says \"thanks\"\n\n    Examples:\n      | what | count |\n      | tea  | 2     |\n      | milk | many  |\n";

const STEPS: &str = "import { Given, When, Then } from '@cucumber/cucumber';\n\nGiven('an empty basket', function () {});\nWhen('I add {int} {word}', function (count, what) {});\nThen(/^the basket has (.*) things$/, function (count) {});\nThen('nothing is left', function () {});\n";

fn shop() -> Fixture {
    fixture(&[
        ("package.json", "{}"),
        ("features/basket.feature", BASKET),
        ("features/steps.ts", STEPS),
        ("src/other.ts", "export const Given = 1;\n"),
    ])
}

#[test]
fn a_step_leads_to_its_definition_and_back() {
    let mut f = shop();
    let page = f.open("features/basket.feature");
    f.wait("the problems", |ide| !shown(ide, page).is_empty());
    // One row of the examples has no number, and nobody wrote the last one.
    assert_eq!(shown(&f.ide, page), ["8 missing-step", "10 missing-step"]);
    let doc = f.ide.document(page).unwrap();
    let said: Vec<&str> = (doc.diagnostics.iter())
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        said,
        [
            "No step definition fits this step, as “I add many milk”",
            "No step definition fits this step"
        ]
    );
    let book = Arc::clone(f.ide.gherkin_book().unwrap());
    assert_eq!(book.counts(), (2, 0, 0));
    assert_eq!(
        fits(&book, "features/basket.feature"),
        [
            "4 features/steps.ts:3",
            "8 missing",
            "9 features/steps.ts:5",
            "10 missing"
        ]
    );
    let file = &book.features[0];
    assert_eq!(
        (file.name.as_str(), file.scenarios, file.cases),
        ("Basket é", 1, 2)
    );
    let unused: Vec<&str> = (book.definitions.iter())
        .filter(|d| book.unused(d))
        .map(|d| d.text())
        .collect();
    assert_eq!(unused, ["I add {int} {word}", "nothing is left"]);
    let tags: Vec<&str> = book.tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tags, ["@shop", "@slow"]);

    f.caret(page, "the basket");
    f.ide.goto_definition(page).unwrap();
    f.wait("the definition", |ide| {
        ide.documents().any(|d| d.path.ends_with("steps.ts"))
    });
    f.wait("the caret", |ide| {
        let doc = ide.documents().find(|d| d.path.ends_with("steps.ts"));
        doc.is_some_and(|d| d.text.char_to_line(d.selection.head) == 4)
    });

    // A column of the examples is for the file itself.
    f.caret(page, "the basket has <cou");
    f.ide.goto_definition(page).unwrap();
    f.wait("the column", |ide| {
        let doc = ide.document(page).unwrap();
        doc.text.char_to_line(doc.selection.head) == 12
    });

    // And back: from the definition to the steps.
    let steps = f.open("features/steps.ts");
    f.caret(steps, "'an empty");
    f.ide.find_references(steps).unwrap();
    f.wait("the steps", |ide| ide.locations().is_some());
    let list = f.ide.locations().unwrap();
    assert_eq!(list.title, "an empty basket: 1 steps");
    assert_eq!(list.items[0].position.line, 3);
    f.caret(steps, "'nothing is");
    f.ide.find_references(steps).unwrap();
    let said = f.wait("an answer", |ide| !ide.reading_gherkin());
    let said = [said, f.step()].concat();
    assert!(
        said.contains(&"No step means this definition".to_owned()),
        "{said:?}"
    );
}

#[test]
fn what_changes_is_read_again() {
    let mut f = shop();
    let page = f.open("features/basket.feature");
    f.wait("the problems", |ide| !shown(ide, page).is_empty());

    // What is typed in the feature is looked at by itself.
    f.caret(page, "it says \"thanks\"");
    f.ide.edit(page, EditCommand::Insert("x".into()));
    f.caret(page, "| milk | ");
    f.ide.edit(page, EditCommand::Insert("3 | ".into()));
    f.wait("the row", |ide| shown(ide, page) == ["10 missing-step"]);

    // A definition that is not saved yet counts when somebody asks.
    let steps = f.open("features/steps.ts");
    let end = f.ide.document(steps).unwrap().text.len_chars();
    f.ide.set_selection(steps, Selection::caret(end));
    let more = "Then('it says {string}x', function (text) {});\n";
    f.ide.edit(steps, EditCommand::Insert(more.into()));
    f.caret(page, "it says");
    f.ide.goto_definition(page).unwrap();
    f.wait("the new definition", |ide| {
        let doc = ide.document(steps).unwrap();
        doc.text.char_to_line(doc.selection.head) == 6
    });
    f.wait("no problem", |ide| shown(ide, page).is_empty());

    // It goes with the extension.
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    f.step();
    assert!(f.ide.gherkin_book().is_none());
    assert!(!f.ide.presentation().views().iter().any(|v| v.id == VIEW));
}

#[test]
fn a_missing_step_is_written_beside_the_others() {
    let mut f = shop();
    let page = f.open("features/basket.feature");
    f.wait("the problems", |ide| !shown(ide, page).is_empty());
    f.caret(page, "it says");
    f.ide.request_code_actions(page).unwrap();
    f.wait("the actions", |ide| ide.code_actions().is_some());
    let titles: Vec<String> = (f.ide.code_actions().unwrap().into_iter())
        .map(|a| {
            assert_eq!(a.disabled, None);
            a.title
        })
        .collect();
    assert_eq!(
        titles,
        [
            "Write Step Definition",
            "Write All Missing Step Definitions"
        ]
    );
    f.ide.choose_code_action(0).unwrap();
    let proposal = f.proposal().unwrap();
    assert_eq!(proposal.title, "Write 1 Step Definition");
    assert_eq!(proposal.evidence, ["it says {string}"]);
    assert_eq!(proposal.changes.len(), 1);

    let path = f.root.join("features/basket.feature");
    f.ide.write_steps(&path, None, None).unwrap();
    let proposal = f.proposal().unwrap();
    assert_eq!(proposal.evidence, ["I add many milk", "it says {string}"]);
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    f.wait("no problem", |ide| shown(ide, page).is_empty());

    f.ide.write_steps(&path, None, None).unwrap();
    let why = f.proposal().unwrap_err();
    assert!(why.starts_with("Every step here"), "{why}");
}

#[test]
fn what_cannot_be_told_is_not_called_missing() {
    let feature = |step: &str| format!("Feature: A\n  Scenario: B\n    Given {step}\n");
    let mut f = fixture(&[
        ("a/package.json", "{}"),
        ("a/one.feature", &feature("a made up step")),
        (
            "a/steps.js",
            "const { Given } = require('@cucumber/cucumber');\nGiven('this', () => {});\nGiven(name, () => {});\n",
        ),
        ("b/package.json", "{}"),
        ("b/two.feature", &feature("shared")),
        ("c/pom.xml", "<project/>"),
        ("c/four.feature", &feature("twice")),
        (
            "c/Steps.java",
            "import io.cucumber.java.en.Given;\npublic class Steps {\n  @Given(\"twice\") public void a() {}\n  @Given(\"^twice$\") public void b() {}\n  @Given(\"shared\") public void c() {}\n}\n",
        ),
        ("d/pyproject.toml", "[project]\n"),
        ("b/generic.feature", &feature("anything")),
        ("d/five.feature", &feature("twice")),
        (
            "d/steps/s.py",
            "from behave import given\n\n@given('twice')\ndef a(context):\n    pass\n\n@given('{what}')\ndef b(context, what):\n    pass\n",
        ),
        (
            "node_modules/x/steps.js",
            "const { Given } = require('@cucumber/cucumber');\nGiven('a made up step', () => {});\n",
        ),
    ]);
    let book = f.book();
    let of = |name| fits(&book, name).join("");
    assert_eq!(
        of("a/one.feature"),
        "3 ? No definition fits, and one could not be read."
    );
    // Another project has one, and nobody knows if it is used here.
    assert_eq!(
        of("b/two.feature"),
        "3 elsewhere c/Steps.java:5 d/steps/s.py:7"
    );
    // One that fits anything does so here too.
    assert_eq!(of("b/generic.feature"), "3 elsewhere d/steps/s.py:7");
    assert_eq!(
        of("c/four.feature"),
        "3 several c/Steps.java:3 c/Steps.java:4"
    );
    assert_eq!(of("d/five.feature"), "3 d/steps/s.py:3 d/steps/s.py:7");
    let projects: Vec<&str> = book.projects.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(projects, ["a", "c", "d", "b"]);
}

#[test]
fn steps_are_offered_while_one_is_written() {
    let mut f = shop();
    let page = f.open("features/basket.feature");
    f.wait("the problems", |ide| !shown(ide, page).is_empty());
    f.caret(page, "Given an");
    f.ide
        .request_completion(page, CompletionTrigger::Invoked)
        .unwrap();
    f.wait("the offers", |ide| ide.completion().is_some());
    let offers = f.ide.completion().unwrap();
    let labels: Vec<String> = offers.entries.iter().map(|i| i.label.clone()).collect();
    assert!(labels.contains(&"an empty basket".to_owned()), "{labels:?}");
}

/// Nothing is read before a feature file is open or somebody asks.
#[test]
fn nothing_is_read_before_it_is_needed() {
    let mut f = shop();
    f.open("features/steps.ts");
    for _ in 0..20 {
        f.step();
    }
    assert!(f.ide.gherkin_book().is_none() && !f.ide.reading_gherkin());
    f.ide.watch_gherkin(true);
    f.wait("the book", |ide| ide.gherkin_book().is_some());
    assert_eq!(f.line_of("steps.ts"), Some(1));
}

#[test]
fn a_matcher_that_environment_py_chose_counts_for_the_files_below() {
    let steps =
        "from behave import given\n\n@given('I have {int} cup(s)')\ndef a(context, n):\n    pass\n";
    let feature = "Feature: Cups\n  Scenario: One\n    Given I have 1 cup\n    '''\n    Given no step at all\n    '''\n";
    let chosen = "from behave.cucumber_expression import use_step_matcher_for_cucumber_expressions\n\nuse_step_matcher_for_cucumber_expressions()\n";
    let mut f = fixture(&[
        ("a/pyproject.toml", ""),
        ("b/pyproject.toml", ""),
        ("a/features/environment.py", chosen),
        ("a/features/steps/cups.py", steps),
        ("a/features/cups.feature", feature),
        ("b/features/steps/cups.py", steps),
        ("b/features/cups.feature", feature),
    ]);
    let book = f.book();
    let of = |name: &str| {
        let feature = book.features.iter().find(|x| x.label.starts_with(name));
        let steps = &feature.unwrap().steps;
        assert_eq!(steps.len(), 1);
        matches!(steps[0].fit, Fit::Found(_))
    };
    assert!(of("a/"));
    assert!(!of("b/"));
}
