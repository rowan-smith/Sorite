//! What the API Explorer lists and says about an operation (P4E-017),
//! through the core with the bundled extension on.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::api_contracts::{EXTENSION, SHOW};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::api_explorer::{ApiModel, Chosen, Line, Row};

const API: &str = r#"openapi: 3.1.0
info: {title: Shop, version: '1', description: Tea by post.}
tags: [{name: Teas}, {name: Orders}]
paths:
  /orders:
    post:
      tags: [Orders]
      operationId: placeOrder
      summary: Place an order
      requestBody:
        required: true
        content: {application/json: {schema: {$ref: '#/components/schemas/Order'}}}
      responses: {'201': {description: Placed.}}
  /teas:
    get: {tags: [Teas], responses: {'200': {description: The teas.}}}
  /health:
    get: {responses: {'200': {description: Well.}}}
webhooks:
  sent:
    post: {responses: {'200': {description: Noted.}}}
components:
  schemas:
    Order:
      type: object
      required: [tea]
      properties:
        tea: {type: string}
        with: {$ref: '#/components/schemas/Order'}
"#;

fn shown() -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (root, config) = (base.join("work"), base.join("config"));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(root.join("api.yaml"), API).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    let doc = ide.open_file(&root.join("api.yaml")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while ide.shown_api().is_none_or(|s| s.api.is_none()) {
        assert!(Instant::now() < deadline, "{SHOW} gave no description");
        ide.poll(Instant::now());
        ide.show_api(doc);
        std::thread::sleep(Duration::from_millis(2));
    }
    (dir, ide)
}

fn groups(model: &ApiModel) -> Vec<(&str, usize, bool)> {
    (model.rows().iter())
        .filter_map(|r| match r {
            Row::Group {
                name,
                count,
                expanded,
            } => Some((name.as_str(), *count, *expanded)),
            _ => None,
        })
        .collect()
}

#[test]
fn rows_follow_the_tags_and_the_filter() {
    let (_dir, ide) = shown();
    let shown = ide.shown_api().unwrap();
    let mut model = ApiModel::default();
    model.view(shown);
    // In the order of the document's tags, not of its paths.
    let all = [
        ("Teas", 1, true),
        ("Orders", 1, true),
        ("Operations", 1, true),
        ("Webhooks", 1, true),
        ("Schemas", 1, true),
    ];
    assert_eq!(groups(&model), all);
    let rows = model.rows().len();
    model.toggle("Orders");
    model.view(shown);
    assert_eq!(model.rows().len(), rows - 1);
    // What is looked for is shown in a closed group too, and the group
    // is closed again afterwards.
    model.filter = "post placeorder".into();
    model.view(shown);
    assert_eq!(groups(&model), [("Orders", 1, true)]);
    assert_eq!(model.rows().len(), 2);
    model.filter = "no such thing".into();
    model.view(shown);
    assert!(model.rows().is_empty());
    model.filter.clear();
    model.view(shown);
    assert_eq!(groups(&model)[1], ("Orders", 1, false));
}

#[test]
fn details_say_what_is_sent_and_end_at_a_schema_within_itself() {
    let (_dir, ide) = shown();
    let shown = ide.shown_api().unwrap();
    let api = shown.api.clone().unwrap();
    let mut model = ApiModel::default();
    model.view(shown);
    // By keyboard: the first step takes the first item, not a group.
    model.step(1, &api);
    assert!(matches!(model.chosen(), Some(Chosen::Operation(_))));
    model.step(1, &api);
    model.view(shown);
    let at = model.operation(&api).unwrap();
    assert_eq!(api.operations[at].id.as_deref(), Some("placeOrder"));
    assert!(model.place(&api).is_some());
    let fields: Vec<(&str, usize, bool)> = (model.lines().iter())
        .filter_map(|l| match l {
            Line::Field {
                name,
                depth,
                required,
                ..
            } => Some((name.as_str(), *depth, *required)),
            _ => None,
        })
        .collect();
    assert!(fields.contains(&("tea", 0, true)), "{fields:?}");
    assert!(fields.contains(&("with", 0, false)), "{fields:?}");
    assert!(fields.len() < 20, "it ends: {}", fields.len());
    // The last item stays when there is nothing after it.
    for _ in 0..20 {
        model.step(1, &api);
    }
    assert_eq!(model.chosen(), Some(&Chosen::Schema("Order".into())));
    model.choose_none();
    model.view(shown);
    assert!(model.operation(&api).is_none());
    let about = Line::Text("Tea by post.".into());
    assert!(model.lines().contains(&about), "{:?}", model.lines());
}
