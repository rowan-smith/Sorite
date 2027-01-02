//! A schema of the shared form as JSON Schema, for the checks that the
//! editor has already.

use std::collections::BTreeSet;

use ide_contracts::api::{Api, Others, Schema};
use ide_contracts::tree::{Node, Value as Data};
use serde_json::{Map, Value, json};

use crate::example::Way;

/// The schema with everything that it names. In an answer, what is write
/// only may be missing although it is required, and the other way round.
pub fn json_schema(api: &Api, schema: &Schema, way: Way) -> Value {
    let mut named = BTreeSet::new();
    let mut root = one(api, schema, way, &mut named);
    let mut done: Map<String, Value> = Map::new();
    while let Some(name) = named.iter().find(|n| !done.contains_key(*n)).cloned() {
        let value = match api.schemas.get(&name) {
            Some(schema) => one(api, schema, way, &mut named),
            None => Value::Bool(true),
        };
        done.insert(name, value);
    }
    if let (Value::Object(root), false) = (&mut root, done.is_empty()) {
        root.insert("$defs".into(), Value::Object(done));
    }
    root
}

fn value(node: &Node) -> Value {
    match &node.value {
        Data::Null => Value::Null,
        Data::Bool(b) => Value::Bool(*b),
        Data::Number(n) => serde_json::from_str(n).unwrap_or_else(|_| Value::from(n.as_str())),
        Data::Text(t) | Data::DateTime(t) => Value::from(t.as_str()),
        Data::List(items) => Value::Array(items.iter().map(value).collect()),
        Data::Map(members) => {
            Value::Object(members.iter().map(|(k, v)| (k.clone(), value(v))).collect())
        }
    }
}

fn one(api: &Api, schema: &Schema, way: Way, named: &mut BTreeSet<String>) -> Value {
    if schema.never {
        return Value::Bool(false);
    }
    if let Some(name) = &schema.named {
        named.insert(name.clone());
        let pointer = name
            .replace('~', "~0")
            .replace('/', "~1")
            .replace('%', "%25");
        return json!({ "$ref": format!("#/$defs/{pointer}") });
    }
    let mut out = Map::new();
    if !schema.types.is_empty() {
        out.insert("type".into(), schema.types.clone().into());
    }
    if !schema.values.is_empty() {
        let mut values: Vec<Value> = schema.values.iter().map(value).collect();
        // `nullable` of 3.0 stands beside `enum`.
        if schema.types.iter().any(|t| t == "null") && !values.contains(&Value::Null) {
            values.push(Value::Null);
        }
        out.insert("enum".into(), values.into());
    }
    let mut required = schema.required.clone();
    let mut properties = Map::new();
    for p in &schema.properties {
        let hidden = api.resolve(&p.schema).is_some_and(|s| match way {
            Way::Sent => s.read_only || p.schema.read_only,
            Way::Got => s.write_only || p.schema.write_only,
        });
        if p.required && !hidden {
            required.push(p.name.clone());
        }
        properties.insert(p.name.clone(), one(api, &p.schema, way, named));
    }
    if !properties.is_empty() {
        out.insert("properties".into(), properties.into());
    }
    if !required.is_empty() {
        out.insert("required".into(), required.into());
    }
    match &schema.others {
        Others::Unsaid => {}
        Others::Refused => {
            out.insert("additionalProperties".into(), false.into());
        }
        Others::Are(of) => {
            out.insert("additionalProperties".into(), one(api, of, way, named));
        }
    }
    if let Some(items) = &schema.items {
        out.insert("items".into(), one(api, items, way, named));
    }
    for (key, list) in [
        ("allOf", &schema.all_of),
        ("anyOf", &schema.any_of),
        ("oneOf", &schema.one_of),
    ] {
        if !list.is_empty() {
            let list: Vec<Value> = list.iter().map(|s| one(api, s, way, named)).collect();
            out.insert(key.into(), list.into());
        }
    }
    for (key, limit) in &schema.limits {
        let limit = match key.as_str() {
            "pattern" | "contentEncoding" => Value::from(limit.as_str()),
            _ => serde_json::from_str(limit).unwrap_or(Value::Null),
        };
        if !limit.is_null() {
            out.insert(key.clone(), limit);
        }
    }
    Value::Object(out)
}
