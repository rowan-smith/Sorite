//! What the Style Sheets window lists (P4E-045). No window.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::stylesheets::{EXTENSION, Known, Wanted};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::style_sheets::{List, StylesModel, summary};

const FILES: [(&str, &str); 3] = [
    (
        "site.css",
        "@import './gone.css';\n@layer base;\n:root { --brand: #3b82f6; --link: var(--brand); --gap: 8px; }\n.dark { --brand: #1d4ed8; }\n@media (width > 40em) { .card { color: var(--link); margin: var(--gapp, 0) var(--no); } }\n.lost { top: 0 }\n",
    ),
    ("index.html", "<link href=\"site.css\"><p class=\"card\">\n"),
    ("a.js", "el.className = 'ca' + x;\n"),
];

fn read(root: &Path, config: &Path) -> Arc<Known> {
    std::fs::create_dir_all(root).unwrap();
    for (name, text) in FILES {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(root).unwrap();
    ide.read_style_sheets().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while ide.reading_style_sheets() {
        assert!(Instant::now() < end, "timed out");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
    Arc::clone(ide.style_sheets().unwrap())
}

fn lines(model: &StylesModel) -> Vec<String> {
    let all = model.rows().iter();
    all.map(|r| {
        let sign = match r.expanded {
            Some(true) => "-",
            Some(false) => "+",
            None => " ",
        };
        let wrong = if r.wrong { "!" } else { "" };
        format!("{}{sign}{wrong}{}", "  ".repeat(r.level - 1), r.said())
    })
    .collect()
}

#[test]
fn a_folder_is_variables_classes_sheets_and_conditions() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let known = read(&base.join("site"), &base.join("config"));
    assert_eq!(
        summary(&known),
        "3 variables, 3 classes in 1 sheet. Names were looked for in 2 pages and code files."
    );
    let mut model = StylesModel::default();
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "-Colours, 2",
            "  +--brand, #3b82f6, 2 values",
            "  +--link, #3b82f6",
            "-Sizes, 1",
            "  +--gap, 8px, no use found",
            "-Others, 1",
            "  +!--no, read, but no value was found here",
        ]
    );
    assert!(model.rows()[1].colour.is_some());
    let row = model.rows()[1].clone();
    model.toggle(&row);
    model.view(&known);
    assert_eq!(
        lines(&model)[1..6],
        [
            "  ---brand, #3b82f6, 2 values",
            "     #3b82f6, in :root, site.css:3",
            "     #1d4ed8, in .dark, site.css:4",
            "    -Read By, 1",
            "       --link, in :root, site.css:3",
        ]
    );
    model.wrong = true;
    model.view(&known);
    assert_eq!(model.rows().len(), 2);
    model.list = List::Sheets;
    model.view(&known);
    assert_eq!(
        lines(&model),
        ["+!site.css, 4 rules, 4 variables, 3 classes"]
    );
    model.wrong = false;
    model.list = List::Classes;
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "+.card, 1 rule, named 1 time",
            "+.dark, 1 rule, no use found",
            "+.lost, 1 rule, no use found"
        ]
    );
    model.unused = true;
    model.view(&known);
    assert_eq!(model.rows().len(), 2);
    model.list = List::Conditions;
    model.view(&known);
    assert_eq!(
        lines(&model),
        ["+@layer base, 1 place", "+@media (width > 40em), 1 place"]
    );
    // Only what was asked about, open.
    let card = known
        .all
        .classes
        .iter()
        .position(|c| c.name == "card")
        .unwrap();
    model.show(Some(Wanted {
        name: "card".into(),
        variables: Vec::new(),
        classes: vec![card],
    }));
    model.view(&known);
    assert_eq!(
        lines(&model),
        [
            "-.card, 1 rule, named 1 time",
            "  -Rules, 1",
            "     .card, @media (width > 40em), site.css:5",
            "  -Named In, 1",
            "     index.html:1",
        ]
    );
    let row = model.rows()[4].clone();
    assert_eq!(row.go.unwrap().character, 33);
    model.step(1);
    model.step(2);
    model.up();
    assert!(model.is_chosen(&model.rows()[1].clone()));
}
