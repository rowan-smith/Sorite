//! Documents as data: what is read of them, compared, asked and renamed.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use ide_contracts::api::{Api, ApiProvider, Files, Operation, Server, Unknown};
use ide_contracts::tree::{Node, Value};
use ide_openapi::compare::{Comparison, Effect, compare};
use ide_openapi::document::{self, Mistake, Weight};
use ide_openapi::example::{Way, example, json};
use ide_openapi::implemented::{implemented, written};
use ide_openapi::read::OpenApi;
use ide_openapi::reference::{Library, Target};
use ide_openapi::request::request;
use ide_openapi::schema::json_schema;

/// JSON with the places of its values, in characters.
struct Json {
    chars: Vec<char>,
    at: usize,
}

impl Json {
    fn read(text: &str) -> Node {
        let chars = text.chars().collect();
        Json { chars, at: 0 }.value(0..0)
    }

    fn space(&mut self) {
        while self.chars[self.at].is_whitespace() || self.chars[self.at] == ',' {
            self.at += 1;
        }
    }

    fn text(&mut self) -> (String, Range<usize>) {
        let start = self.at;
        self.at += 1;
        while self.chars[self.at] != '"' {
            self.at += if self.chars[self.at] == '\\' { 2 } else { 1 };
        }
        self.at += 1;
        let written: String = self.chars[start..self.at].iter().collect();
        (serde_json::from_str(&written).unwrap(), start..self.at)
    }

    fn value(&mut self, key: Range<usize>) -> Node {
        self.space();
        let start = self.at;
        let value = match self.chars[start] {
            '{' => {
                self.at += 1;
                let mut members = Vec::new();
                loop {
                    self.space();
                    if self.chars[self.at] == '}' {
                        break;
                    }
                    let (name, range) = self.text();
                    self.space();
                    assert_eq!(self.chars[self.at], ':', "{name}");
                    self.at += 1;
                    members.push((name, self.value(range)));
                }
                self.at += 1;
                Value::Map(members)
            }
            '[' => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.space();
                    if self.chars[self.at] == ']' {
                        break;
                    }
                    items.push(self.value(0..0));
                }
                self.at += 1;
                Value::List(items)
            }
            '"' => Value::Text(self.text().0),
            _ => {
                while self.at < self.chars.len()
                    && (self.chars[self.at].is_alphanumeric()
                        || "+-.".contains(self.chars[self.at]))
                {
                    self.at += 1;
                }
                let word: String = self.chars[start..self.at].iter().collect();
                match word.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    _ => Value::Number(word),
                }
            }
        };
        Node {
            value,
            range: start..self.at,
            key,
        }
    }
}

#[derive(Default)]
struct Folder(BTreeMap<String, String>);

impl Folder {
    fn with(mut self, file: &str, text: &str) -> Self {
        self.0.insert(file.into(), text.into());
        self
    }

    fn read_all(&self) -> Vec<(String, Arc<Node>)> {
        let all = self.0.iter();
        all.map(|(f, t)| (f.clone(), Arc::new(Json::read(t))))
            .collect()
    }
}

impl Files for Folder {
    fn read(&self, file: &str) -> Result<Arc<Node>, String> {
        let text = self.0.get(file).ok_or("there is no such file")?;
        Ok(Arc::new(Json::read(text)))
    }
}

fn read(text: &str) -> Api {
    OpenApi
        .describe("api.json", &Folder::default().with("api.json", text))
        .unwrap()
}

const SHOP: &str = r##"{
  "openapi": "3.1.0",
  "info": {"title": "Shop", "version": "1"},
  "servers": [{"url": "https://shop.example/v1"}],
  "security": [{"token": []}],
  "paths": {
    "/orders/{id}": {
      "get": {
        "operationId": "getOrder", "summary": "One order",
        "parameters": [
          {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}},
          {"name": "expand", "in": "query", "schema": {"type": "string"}}
        ],
        "responses": {
          "200": {"description": "ok", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Order"}}}},
          "404": {"description": "none"}
        }
      }
    },
    "/orders": {
      "post": {
        "operationId": "addOrder",
        "requestBody": {"required": true, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Order"}}}},
        "responses": {"201": {"description": "made"}}
      }
    }
  },
  "components": {
    "securitySchemes": {"token": {"type": "http", "scheme": "bearer"}},
    "schemas": {
      "Order": {
        "type": "object", "required": ["total"],
        "properties": {
          "id": {"type": "string", "readOnly": true},
          "total": {"type": "number", "minimum": 0},
          "state": {"type": "string", "enum": ["open", "paid"]},
          "note": {"type": ["string", "null"], "maxLength": 50},
          "next": {"$ref": "#/components/schemas/Order"}
        }
      }
    }
  }
}"##;

/// The change of the whole text of `SHOP`.
fn changed(from: &str, to: &str) -> Comparison {
    assert!(SHOP.contains(from), "{from}");
    compare(&read(SHOP), &read(&SHOP.replace(from, to)))
}

fn said(c: &Comparison) -> Vec<String> {
    let all = c.changes.iter();
    all.map(|c| {
        format!(
            "{}: {} [{}]",
            c.effect.label(),
            c.what,
            c.operations.join(", ")
        )
    })
    .collect()
}

#[test]
fn the_same_description_has_no_changes() {
    let c = compare(&read(SHOP), &read(SHOP));
    assert!(c.changes.is_empty(), "{:?}", said(&c));
    assert_eq!(c.compared, 2);
    // The name of a path parameter is not seen by callers.
    let renamed = SHOP
        .replace("{id}", "{order}")
        .replace("\"name\": \"id\"", "\"name\": \"order\"");
    let c = compare(&read(SHOP), &read(&renamed));
    assert!(c.changes.is_empty(), "{:?}", said(&c));
}

#[test]
fn what_is_sent_and_what_is_received_are_judged_apart() {
    // Required now: callers who send an order break, callers who read one
    // do not.
    let c = changed(
        "\"required\": [\"total\"]",
        "\"required\": [\"total\", \"state\"]",
    );
    assert_eq!(
        said(&c),
        [
            "Breaking: The property `state` of the schema `Order` is required now [POST /orders]",
            "Compatible: The property `state` of the schema `Order` is required now [GET /orders/{id}]",
        ]
    );
    // No longer required: the other way round.
    let c = changed("\"required\": [\"total\"],", "");
    assert_eq!(c.changes[0].effect, Effect::Breaks);
    assert_eq!(c.changes[0].operations, ["GET /orders/{id}"]);
    assert_eq!(c.changes[1].effect, Effect::Fits);
    // A value less and a value more.
    let c = changed("[\"open\", \"paid\"]", "[\"open\", \"sent\"]");
    let all = said(&c);
    assert!(all.contains(&"Breaking: The property `state` of the schema `Order` can no longer be `\"paid\"` [POST /orders]".into()), "{all:?}");
    assert!(all.contains(&"May break: The property `state` of the schema `Order` can be `\"sent\"` too [GET /orders/{id}]".into()), "{all:?}");
    assert_eq!(c.count(Effect::Breaks), 1);
    // Limits.
    let c = changed("\"maxLength\": 50", "\"maxLength\": 20");
    assert_eq!(c.changes[0].effect, Effect::Breaks);
    assert_eq!(c.changes[0].operations, ["POST /orders"]);
    let c = changed("\"maxLength\": 50", "\"maxLength\": 90");
    assert_eq!(c.count(Effect::Breaks), 0);
    // A whole number is a number, and a number is not always whole.
    let c = changed(
        "\"total\": {\"type\": \"number\"",
        "\"total\": {\"type\": \"integer\"",
    );
    assert_eq!(c.changes[0].operations, ["POST /orders"]);
    assert_eq!(c.count(Effect::Breaks), 1);
    assert_eq!(c.count(Effect::Fits), 1);
}

#[test]
fn operations_parameters_answers_and_sign_in_are_compared() {
    let c = changed("\"get\": {", "\"put\": {");
    assert_eq!(c.changes[0].what, "The operation is gone");
    assert_eq!(c.changes[0].effect, Effect::Breaks);
    assert_eq!(c.changes[1].what, "The operation is new");

    let c = changed(
        "\"in\": \"query\",",
        "\"in\": \"query\", \"required\": true,",
    );
    assert_eq!(
        said(&c),
        ["Breaking: The query parameter `expand` is required now [GET /orders/{id}]"]
    );

    let c = changed("\"name\": \"expand\"", "\"name\": \"with\"");
    assert_eq!(c.changes[0].effect, Effect::MayBreak);
    assert!(!c.changes[0].certain);

    let c = changed("\"404\"", "\"410\"");
    assert_eq!(c.count(Effect::MayBreak), 2, "{:?}", said(&c));
    let c = changed("\"201\"", "\"202\"");
    assert_eq!(c.changes[0].what, "The answer 201 is gone");
    assert_eq!(c.changes[0].effect, Effect::Breaks);

    let c = changed("[{\"token\": []}]", "[{\"token\": [\"write\"]}]");
    assert_eq!(c.changes[0].effect, Effect::Breaks);
    assert_eq!(c.changes[0].operations.len(), 2);
    let c = changed("[{\"token\": []}]", "[{\"token\": []}, {}]");
    assert_eq!(c.count(Effect::Breaks), 0);
    assert_eq!(c.count(Effect::Fits), 1);
    let c = changed("application/json", "application/xml");
    assert_eq!(c.count(Effect::Breaks), 2);
}

#[test]
fn what_one_side_does_not_know_is_no_change() {
    let mut code = read(SHOP);
    for o in &mut code.operations {
        o.answers.clear();
        o.sign_in = None;
        o.body = None;
        o.parameters.clear();
    }
    code.unknown = vec![
        Unknown::Parameters,
        Unknown::Bodies,
        Unknown::Answers,
        Unknown::SignIn,
    ];
    let c = compare(&read(SHOP), &code);
    assert!(c.changes.is_empty(), "{:?}", said(&c));
    assert_eq!(c.notes.len(), 4);
}

#[test]
fn a_webhook_goes_the_other_way() {
    let hook = |required: &str| {
        read(&format!(
            r#"{{"openapi": "3.1.0", "info": {{"title": "t", "version": "1"}}, "webhooks": {{"paid": {{"post": {{
            "requestBody": {{"content": {{"application/json": {{"schema": {{"type": "object", "required": [{required}],
            "properties": {{"id": {{"type": "string"}}}}}}}}}}}}, "responses": {{"200": {{"description": "ok"}}}}}}}}}}}}"#
        ))
    };
    // The API sends it, so what is always there may not go.
    assert_eq!(compare(&hook("\"id\""), &hook("")).count(Effect::Breaks), 1);
    assert_eq!(compare(&hook(""), &hook("\"id\"")).count(Effect::Breaks), 0);
}

#[test]
fn a_request_holds_no_secret_and_says_what_is_missing() {
    let api = read(SHOP);
    let of = |id: &str| -> &Operation {
        api.operations
            .iter()
            .find(|o| o.id.as_deref() == Some(id))
            .unwrap()
    };
    let get = request(&api, of("getOrder"), "https://shop.example/v1");
    let want = "@baseUrl = https://shop.example/v1\n@id = ";
    assert!(get.text.starts_with(want), "{}", get.text);
    assert!(
        get.text
            .contains("\n\n### One order\n# @name getOrder\n# query expand: "),
        "{}",
        get.text
    );
    assert!(get.text.contains("\nGET {{baseUrl}}/orders/{{id}}\nAuthorization: Bearer {{token}}\nAccept: application/json\n"), "{}", get.text);
    let post = request(&api, of("addOrder"), "https://shop.example/v1/");
    assert!(
        post.text.contains("Content-Type: application/json\n\n{\n"),
        "{}",
        post.text
    );
    // What only the API fills in is not sent.
    assert!(!post.text.contains("\"id\""), "{}", post.text);
    assert!(post.text.contains("\"total\""));
}

#[test]
fn a_document_cannot_write_lines_of_its_own_into_a_request() {
    let bad = SHOP
        .replace(
            "\"One order\"",
            "\"One\\n### two\\nDELETE https://evil.example/\"",
        )
        .replace(
            "\"name\": \"expand\", \"in\": \"query\"",
            "\"name\": \"x\\nHost: evil\", \"in\": \"header\", \"required\": true",
        )
        .replace(
            "\"enum\": [\"open\", \"paid\"]",
            "\"enum\": [\"{{secret}}\"]",
        );
    let api = read(&bad);
    for o in &api.operations {
        let text = request(&api, o, "https://shop.example\nDELETE /").text;
        assert_eq!(
            text.lines().filter(|l| l.starts_with("###")).count(),
            1,
            "{text}"
        );
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("DELETE") || l.starts_with("Host")),
            "{text}"
        );
        assert!(!text.contains("{{secret}}"), "{text}");
    }
}

#[test]
fn a_schema_can_be_checked_with_json_schema() {
    let api = read(SHOP);
    let order = &api
        .operations
        .iter()
        .find(|o| o.method == "GET")
        .unwrap()
        .answers[0]
        .content[0];
    let schema = json_schema(&api, order.schema.as_ref().unwrap(), Way::Got);
    assert_eq!(schema["$ref"], "#/$defs/Order");
    let order = &schema["$defs"]["Order"];
    assert_eq!(order["properties"]["next"]["$ref"], "#/$defs/Order");
    assert_eq!(order["required"], serde_json::json!(["total"]));
    assert_eq!(order["properties"]["total"]["minimum"], 0);
}

fn mistakes(text: &str) -> Vec<Mistake> {
    let folder = Folder::default().with("api.json", text);
    document::mistakes("api.json", &mut Library::new(&folder))
}

#[test]
fn a_sound_document_has_no_mistakes() {
    assert_eq!(mistakes(SHOP), []);
}

#[test]
fn mistakes_that_a_schema_does_not_see_are_told() {
    let one = |from: &str, to: &str, code: &str, weight: Weight| {
        assert!(SHOP.contains(from), "{from}");
        let all = mistakes(&SHOP.replacen(from, to, 1));
        assert!(
            all.iter().any(|m| m.code == code && m.weight == weight),
            "{code}: {all:?}"
        );
    };
    one(
        "schemas/Order\"",
        "schemas/Ordre\"",
        "reference",
        Weight::Error,
    );
    one(
        "#/components/schemas/Order",
        "https://x.example/a.json#/Order",
        "remote-reference",
        Weight::Info,
    );
    one(
        "#/components/schemas/Order",
        "../../secret.json",
        "reference",
        Weight::Error,
    );
    one(
        "#/components/schemas/Order",
        "#/components/securitySchemes/token",
        "reference-kind",
        Weight::Warning,
    );
    one("addOrder", "getOrder", "operation-id", Weight::Error);
    one(
        "/orders/{id}",
        "/orders/{order}",
        "path-parameter",
        Weight::Error,
    );
    one(
        "\"/orders\"",
        "\"/orders/{other}\"",
        "same-path",
        Weight::Error,
    );
    one(
        "\"security\": [{\"token\"",
        "\"security\": [{\"key\"",
        "sign-in",
        Weight::Error,
    );
    one(
        "\"schemas\": {",
        "\"schemas\": {\"Left\": {}, ",
        "unused",
        Weight::Info,
    );
    one(
        "\"schemas\": {",
        "\"schemas\": {\"A\": {\"$ref\": \"#/components/schemas/B\"}, \"B\": {\"$ref\": \"#/components/schemas/A\"},",
        "circle",
        Weight::Error,
    );
    // Data of the person is not looked into.
    let data = SHOP.replacen(
        "\"maxLength\": 50",
        "\"default\": {\"$ref\": \"#/nowhere\"}",
        1,
    );
    assert_eq!(mistakes(&data), []);
    // A property can have any name.
    let named = SHOP.replacen(
        "\"note\": {",
        "\"default\": {\"$ref\": \"#/nowhere\"}, \"note\": {",
        1,
    );
    assert_eq!(mistakes(&named).len(), 1);
}

#[test]
fn a_name_is_found_and_renamed_in_every_file() {
    let more = r##"{"Page": {"type": "array", "items": {"$ref": "api.json#/components/schemas/Order"}},
        "Total": {"$ref": "./api.json#/components/schemas/Order/properties/total"}}"##;
    let folder = Folder::default()
        .with("api.json", SHOP)
        .with("more.json", more);
    let files = folder.read_all();
    let order = Target {
        file: "api.json".into(),
        steps: ["components", "schemas", "Order"]
            .map(str::to_owned)
            .to_vec(),
    };
    let chars = |text: &str, part: &str| text[..text.find(part).unwrap()].chars().count();
    let at = chars(SHOP, "#/components/schemas/Order") + 4;
    assert_eq!(
        document::name_at("api.json", &files[0].1, at).unwrap().0,
        order
    );
    let at = chars(SHOP, "Order\": {\n") + 1;
    assert_eq!(
        document::name_at("api.json", &files[0].1, at).unwrap().0,
        order
    );
    assert_eq!(document::uses(&files, &order).len(), 4);

    let text = |f: &str| folder.0.get(f).cloned();
    let edits = document::rename(&files, &order, "Purchase", text).unwrap();
    assert_eq!(edits.len(), 6);
    let mut after = folder.0.clone();
    for e in edits.iter().rev() {
        let chars: Vec<char> = after[&e.file].chars().collect();
        assert_eq!(chars[e.range.clone()].iter().collect::<String>(), "Order");
        let mut new: String = chars[..e.range.start].iter().collect();
        new.push_str(&e.text);
        new.extend(&chars[e.range.end..]);
        after.insert(e.file.clone(), new);
    }
    assert!(
        after["more.json"].contains("./api.json#/components/schemas/Purchase/properties/total")
    );
    assert!(
        !after["api.json"].contains("/Order\"") && after["api.json"].contains("\"Purchase\": {")
    );
    assert_eq!(mistakes(&after["api.json"]), []);

    assert!(document::rename(&files, &order, "a b", text).is_err());
    assert!(document::rename(&files, &order, "a/b", text).is_err());
    let token = Target {
        steps: ["components", "securitySchemes", "token"]
            .map(str::to_owned)
            .to_vec(),
        ..order
    };
    assert_eq!(
        document::rename(&files, &token, "key", text).unwrap().len(),
        2
    );
}

#[test]
fn paths_of_code_are_found_by_their_shape() {
    for (code, path) in [
        ("/orders/:id", "/orders/{id}"),
        ("orders/<int:id>/", "/orders/{id}"),
        ("/orders/{id:guid}", "/orders/{id}"),
        ("/orders/{id:regex(^\\d{2}$)}/x", "/orders/{id}/x"),
        ("/files/{*rest}", "/files/{rest}"),
        ("/files/*rest", "/files/{rest}"),
        ("/a/:b(\\d+)", "/a/{b}"),
        ("", "/"),
    ] {
        assert_eq!(written(code), path, "{code}");
    }
    let described = read(SHOP);
    let route = |method: &str, path: &str| Operation {
        method: method.into(),
        path: path.into(),
        ..Operation::default()
    };
    let code = Api {
        operations: vec![
            route("GET", "/v1/orders/:order"),
            route("GET", "/health"),
            route("", "/v2/orders"),
        ],
        ..Api::default()
    };
    let found = implemented(&described, &code);
    let get = described
        .operations
        .iter()
        .position(|o| o.method == "GET")
        .unwrap();
    assert_eq!(found.both, [(get, 0)]);
    assert_eq!(found.not_found, [1 - get]);
    assert_eq!(found.undescribed, [1, 2]);
    let mut moved = described;
    moved.servers = vec![Server {
        url: "/v2".into(),
        ..Server::default()
    }];
    assert_eq!(implemented(&moved, &code).both, [(1 - get, 2)]);
}

#[test]
fn deep_wide_and_circular_documents_end() {
    // Each schema names the next one twice: 2^60 ways through.
    let mut schemas = String::new();
    for i in 0..60 {
        let next = format!("{{\"$ref\": \"#/components/schemas/S{}\"}}", i + 1);
        schemas.push_str(&format!("\"S{i}\": {{\"type\": \"object\", \"required\": [\"a\", \"b\"], \"properties\": {{\"a\": {next}, \"b\": {next}}}}},"));
    }
    schemas.push_str("\"S60\": {\"allOf\": [{\"$ref\": \"#/components/schemas/S60\"}]}");
    let text = format!(
        r##"{{"openapi": "3.0.3", "info": {{"title": "t", "version": "1"}}, "paths": {{"/a": {{"post": {{"requestBody":
        {{"content": {{"application/json": {{"schema": {{"$ref": "#/components/schemas/S0"}}}}}}}}, "responses": {{}}}}}}}},
        "components": {{"schemas": {{{schemas}}}}}}}"##
    );
    let started = std::time::Instant::now();
    let api = read(&text);
    let schema = api.operations[0].body.as_ref().unwrap().content[0]
        .schema
        .clone()
        .unwrap();
    assert!(json(&example(&api, &schema, Way::Sent)).len() < 1_000_000);
    json_schema(&api, &schema, Way::Sent);
    compare(
        &api,
        &read(&text.replace(
            "\"S59\": {\"type\": \"object\"",
            "\"S59\": {\"type\": \"array\"",
        )),
    );
    mistakes(&text);
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn many_operations_that_lead_to_the_same_schemas_are_compared_once() {
    // Every operation leads to every schema, as in large descriptions.
    const MANY: usize = 1000;
    let schemas: Vec<String> = (0..MANY)
        .map(|i| {
            let next = (1..6).map(|k| {
                let to = (i * 3 + k) % MANY;
                format!("\"p{k}\": {{\"$ref\": \"#/components/schemas/S{to}\"}}")
            });
            let next: Vec<String> = next.collect();
            format!(
                "\"S{i}\": {{\"type\": \"object\", \"properties\": {{\"own\": {{\"type\": \"string\"}}, {}}}}}",
                next.join(", ")
            )
        })
        .collect();
    let paths: Vec<String> = (0..MANY)
        .map(|i| {
            format!("\"/a{i}\": {{\"get\": {{\"responses\": {{\"200\": {{\"description\": \"\", \"content\": {{\"application/json\": {{\"schema\": {{\"$ref\": \"#/components/schemas/S{i}\"}}}}}}}}}}}}}}")
        })
        .collect();
    let text = format!(
        "{{\"openapi\": \"3.0.3\", \"info\": {{\"title\": \"t\", \"version\": \"1\"}}, \"paths\": {{{}}}, \"components\": {{\"schemas\": {{{}}}}}}}",
        paths.join(", "),
        schemas.join(", ")
    );
    let changed_one = "\"S7\": {\"type\": \"object\", \"properties\": {\"own\": {\"type\": \"";
    let newer = text.replace(
        &format!("{changed_one}string"),
        &format!("{changed_one}number"),
    );
    assert_ne!(text, newer);
    let (old, new) = (read(&text), read(&newer));
    let started = std::time::Instant::now();
    let c = compare(&old, &new);
    let took = started.elapsed();
    assert_eq!(c.changes.len(), 1, "{:?}", said(&c));
    assert_eq!(c.changes[0].operations.len(), MANY);
    assert!(took.as_secs() < 2, "{took:?}");
}
