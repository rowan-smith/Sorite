//! The table of the Translations window (P4E-022).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::localization::{Book, Change, EXTENSION};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::localization::{Asking, List, Row, TranslationsModel, gaps, summary};

/// A book of real files: it has no other way to be made.
fn book(files: &[(&str, &str)]) -> Arc<Book> {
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
    ide.read_localization().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while ide.reading_localization() {
        assert!(Instant::now() < end, "timed out");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
    assert_eq!(ide.localization_failure(), None);
    Arc::clone(ide.localization_book().unwrap())
}

const EN: &str =
    "{\n  \"title\": \"Basket\",\n  \"things\": \"{{count}} things\",\n  \"pay\": \"Pay\"\n}\n";
const DE: &str = "{\n  \"title\": \"Korb\",\n  \"things\": \"{{zahl}} Dinge\"\n}\n";
const AT: &str = "{\n  \"title\": \"Sackerl\"\n}\n";
const APP: &str = "import { t } from 'i18next';\nt('title');\nt('title');\nt('gone');\nt(name);\n";

fn shop(de: &str) -> Arc<Book> {
    book(&[
        ("locales/en.json", EN),
        ("locales/de.json", de),
        ("locales/de-AT.json", AT),
        ("app.ts", APP),
    ])
}

fn said(model: &TranslationsModel) -> Vec<String> {
    model.rows().iter().map(Row::said).collect()
}

fn row(model: &TranslationsModel, name: &str) -> Row {
    let row = model.rows().iter().find(|r| r.name == name);
    row.unwrap().clone()
}

#[test]
fn one_language_stands_beside_the_one_that_all_are_compared_with() {
    let book = shop(DE);
    let mut model = TranslationsModel::default();
    model.view(&book);
    model.speak("de");
    model.view(&book);
    let group = &book.groups[0];
    let de = group.languages.iter().find(|l| l.name() == "de").unwrap();
    assert_eq!(
        summary(&book, group, de),
        "3 keys in 3 languages. de has no text for 1. 1 problem."
    );
    assert!(gaps(&book, List::All).is_empty());
    assert_eq!(
        said(&model),
        [
            "title, Basket, Korb",
            "things, {{count}} things, {{zahl}} Dinge",
            "pay, Pay, No text"
        ]
    );
    let mut list = |list: List| {
        model.list = list;
        model.view(&book);
        said(&model)
    };
    assert_eq!(list(List::Missing), ["pay, Pay, No text"]);
    assert_eq!(list(List::NoUse).len(), 2);
    assert_eq!(list(List::NotFound), ["gone, app.ts:4"]);
    assert!(gaps(&book, List::NoUse)[0].contains("1 place puts the key"));
    let problems = list(List::Problems);
    assert!(problems[0].starts_with("things, {{count}} things, de: "));

    // A problem chooses its language.
    model.speak("de-AT");
    model.view(&book);
    let wrong = row(&model, "things");
    model.choose(&wrong);
    model.view(&book);
    assert_eq!(model.language(), Some("de"));
    let detail = model.detail().unwrap();
    assert_eq!(detail.source, [(String::new(), "{{count}} things".into())]);
    assert_eq!(detail.said.len(), 1);
    assert_eq!(detail.others, [("de-AT".into(), None)]);

    // A wider language is used for what is not there.
    model.list = List::All;
    model.speak("de-AT");
    model.view(&book);
    assert_eq!(
        model.detail().unwrap().said,
        ["It has no text. That of de is used."]
    );
    model.filter = "BASK".into();
    model.view(&book);
    assert_eq!(said(&model), ["title, Basket, Sackerl"]);
    let title = row(&model, "title");
    model.choose(&title);
    model.view(&book);
    let detail = model.detail().unwrap();
    assert_eq!(detail.uses, "2 places in sources:");
    let places: Vec<&str> = detail
        .files
        .iter()
        .chain(&detail.places)
        .map(|(w, _)| w.as_str())
        .collect();
    assert_eq!(
        places,
        [
            "Go to locales/de-AT.json:2",
            "Go to locales/en.json:2",
            "app.ts:2",
            "app.ts:3"
        ]
    );
}

#[test]
fn what_is_written_stays_until_it_is_in_the_file() {
    let book = shop(DE);
    let mut model = TranslationsModel::default();
    model.view(&book);
    model.speak("de");
    model.view(&book);
    let pay = row(&model, "pay");
    model.choose(&pay);
    model.view(&book);
    assert!(!model.detail().unwrap().changed);
    model.fields[0].text = "Zahlen".into();
    assert!(model.detail().unwrap().changed);
    let save = Change::Text {
        language: "de".into(),
        key: "pay".into(),
        texts: vec![(None, "Zahlen".into())],
    };
    assert_eq!(model.save(), Some(save));
    let title = row(&model, "title");
    model.choose(&title);
    model.view(&book);
    assert_eq!(model.fields[0].text, "Korb");
    model.choose(&pay);
    model.view(&book);
    assert_eq!(model.fields[0].text, "Zahlen");

    let saved = shop(&DE.replace("Dinge\"", "Dinge\",\n  \"pay\": \"Zahlen\""));
    model.view(&saved);
    assert!(!model.detail().unwrap().changed);

    // A question is only answered with something new.
    model.rename();
    assert_eq!(model.answer(), None);
    if let Asking::Rename { name, .. } = &mut model.asking {
        *name = " pay.now ".into();
    }
    let rename = Change::Rename {
        key: "pay".into(),
        name: "pay.now".into(),
    };
    assert_eq!(model.answer(), Some(rename));
    model.choose(&title);
    assert_eq!(model.asking, Asking::Nothing);
}

#[test]
fn a_text_with_forms_gets_those_of_its_language() {
    let en = "<resources>\n  <plurals name=\"days\">\n    <item quantity=\"one\">%d day</item>\n    <item quantity=\"other\">%d days</item>\n  </plurals>\n</resources>\n";
    let book = book(&[
        ("app/src/main/res/values/strings.xml", en),
        (
            "app/src/main/res/values-pl/strings.xml",
            "<resources>\n  <string name=\"a\">b</string>\n</resources>\n",
        ),
    ]);
    let mut model = TranslationsModel::default();
    model.view(&book);
    let days = row(&model, "days");
    assert_eq!(days.source, "%d day / %d days");
    model.choose(&days);
    model.view(&book);
    let forms: Vec<&str> = (model.fields.iter())
        .filter_map(|f| f.form.as_deref())
        .collect();
    assert_eq!(forms, ["one", "few", "many", "other"]);
}
