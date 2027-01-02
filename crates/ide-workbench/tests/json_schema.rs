//! What JSON Schema Studio says, without a window (P4E-059).

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::json_schema::tools::compare::{Comparison, compare};
use ide_core::json_schema::{Checked, EXTENSION, Found, Sample};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::json_schema::{
    JsonSchemaModel, Page, about, judged, made, spoken, summary,
};

const TEXT: &str = r##"{
"$schema": "https://json-schema.org/draft/2020-12/schema",
"required": ["a"],
"properties": {
  "a": {"type": "object", "properties": {"deep": {"type": "string", "title": "Far down"}}},
  "b": {"$ref": "#/$defs/x"}
},
"$defs": {"x": {"type": "integer", "minimum": 2}}
}"##;

fn shown(text: &str) -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("s.json"), text).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(Path::new(&root)).unwrap();
    let id = ide.open_file(&root.join("s.json")).unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while ide.shown_json_schema().is_none_or(|s| s.reading) {
        assert!(Instant::now() < end, "the schema was not read");
        ide.poll(Instant::now());
        // Known as a schema once it is parsed.
        ide.show_json_schema(id);
        std::thread::sleep(Duration::from_millis(5));
    }
    (dir, ide)
}

fn rows(model: &mut JsonSchemaModel, ide: &Ide) -> Vec<String> {
    let shown = ide.shown_json_schema().unwrap();
    model.view(shown);
    let parts = &shown.schema.as_ref().unwrap().parts;
    (model.rows().iter())
        .map(|r| {
            let sign = match r.expanded {
                None => ' ',
                Some(true) => '-',
                Some(false) => '+',
            };
            let part = &parts[r.part];
            format!("{}{sign}{}", "  ".repeat(part.depth), spoken(part))
        })
        .collect()
}

#[test]
fn the_tree_folds_filters_and_leads_to_a_part() {
    let (_dir, ide) = shown(TEXT);
    let mut model = JsonSchemaModel::default();
    let first = rows(&mut model, &ide);
    assert!(first[0].starts_with("-Whole schema"), "{first:?}");
    let rest = [
        "  +a, required, object",
        "   b, refers to #/$defs/x",
        "   $defs x, integer, ≥ 2",
    ];
    assert_eq!(first[1..], rest);

    let schema = ide.shown_json_schema().unwrap().schema.clone().unwrap();
    assert_eq!(about(&schema), "Draft 2020-12, 5 schemas");
    model.step(&schema, 1);
    assert_eq!(model.chosen(&schema), Some(0));
    model.step(&schema, 1);
    model.step(&schema, -5);
    assert_eq!(model.chosen(&schema), Some(0));
    model.toggle(&schema, 1);
    assert_eq!(rows(&mut model, &ide)[2], "     deep, string");
    model.toggle(&schema, 1);

    // What fits is shown with what it is in, whatever is folded.
    model.filter = "FAR down".into();
    let found = rows(&mut model, &ide);
    assert_eq!(found.len(), 3);
    assert_eq!(found[1..], ["  -a, required, object", "     deep, string"]);
    model.filter = "nothing like it".into();
    assert!(rows(&mut model, &ide).is_empty());

    model.page = Page::Check;
    model.reveal(&schema, "/properties/a/properties/deep");
    assert_eq!((model.page, &*model.filter), (Page::Structure, ""));
    assert_eq!(rows(&mut model, &ide).len(), 5);
    let deep = model.chosen(&schema).unwrap();
    assert_eq!(schema.parts[deep].name.as_deref(), Some("deep"));
}

#[test]
fn the_words_claim_no_more_than_was_done() {
    let (_dir, ide) = shown(TEXT);
    let mut schema = (*ide.shown_json_schema().unwrap().schema.clone().unwrap()).clone();
    let mut checked = Checked::default();
    assert_eq!(judged(&checked, &schema), "Follows the schema.");
    schema.unchecked = vec!["a pattern".into()];
    let said = judged(&checked, &schema);
    assert_eq!(
        said,
        "Nothing was found, but not everything could be checked."
    );
    checked.stopped = Some("It took too long.".into());
    let said = judged(&checked, &schema);
    assert_eq!(said, "The check did not get to its end. It took too long.");
    checked.found.push(Found {
        message: "no".into(),
        instance: String::new(),
        at: None,
        schema: "/type".into(),
        rule: None,
    });
    assert!(judged(&checked, &schema).starts_with("Does not follow the schema in 1 place."));

    let mut sample = Sample {
        text: String::new(),
        made: 3,
        wrong: 0,
        checked: Checked::default(),
        notes: Vec::new(),
    };
    assert_eq!(made(&sample), "Made 3 values. No mistake was found.");
    sample.wrong = 1;
    assert!(made(&sample).ends_with("1 of them do not follow the schema."));
    sample.wrong = 3;
    assert!(made(&sample).ends_with("None of them follows the schema."));

    assert_eq!(
        summary(&Comparison::default()),
        "Nothing that is checked has changed."
    );
    let old = serde_json::json!({"maxLength": 4, "title": "a"});
    let new = serde_json::json!({"maxLength": 3, "title": "b"});
    assert_eq!(
        summary(&compare(&old, &new)),
        "2 changes: 1 accept less, 1 only in notes"
    );
}
