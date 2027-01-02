//! Values that fit a schema, for requests and documentation.

use ide_contracts::api::{Api, Others, Schema};
use ide_contracts::tree::{Node, Value};

/// How deep an example goes into schemas that hold each other.
const MAX_DEPTH: usize = 8;
/// Most values of one example.
const MAX_VALUES: usize = 2_000;

/// Who writes the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Way {
    /// The caller, who leaves out what is read only.
    Sent,
    /// The API, which leaves out what is write only.
    Got,
}

/// A value that fits: the example that the schema gives, else its default,
/// its first allowed value, or something plain of its type. The limits of
/// a `pattern` are not kept to.
pub fn example(api: &Api, schema: &Schema, way: Way) -> Node {
    let mut left = MAX_VALUES;
    make(api, schema, way, 0, &mut left).unwrap_or_else(|| Node::new(Value::Null))
}

fn make(api: &Api, schema: &Schema, way: Way, depth: usize, left: &mut usize) -> Option<Node> {
    *left = left.checked_sub(1)?;
    if depth > MAX_DEPTH {
        return None;
    }
    let schema = api.resolve(schema)?;
    if let Some(given) = (schema.example.as_ref())
        .or(schema.default.as_ref())
        .or(schema.values.first())
    {
        return Some(given.clone());
    }
    if let Some(one) = schema.one_of.first().or(schema.any_of.first()) {
        let own = Schema {
            one_of: Vec::new(),
            any_of: Vec::new(),
            ..schema.clone()
        };
        let chosen = make(api, one, way, depth + 1, left)?;
        return Some(
            match (
                &chosen.value,
                own.properties.is_empty() && own.all_of.is_empty(),
            ) {
                (Value::Map(_), false) => merged(make(api, &own, way, depth + 1, left)?, chosen),
                _ => chosen,
            },
        );
    }
    let mut out: Option<Node> = None;
    for part in &schema.all_of {
        if let Some(value) = make(api, part, way, depth + 1, left) {
            out = Some(match out {
                Some(before) => merged(before, value),
                None => value,
            });
        }
    }
    let kind = schema
        .types
        .iter()
        .find(|t| *t != "null")
        .map(String::as_str);
    let object = !schema.properties.is_empty() || matches!(schema.others, Others::Are(_));
    let own = match kind {
        None if object => Some("object"),
        None if schema.items.is_some() => Some("array"),
        kind => kind,
    };
    if let (Some(before), None) = (&out, own) {
        return Some(before.clone());
    }
    let limit = |key: &str| schema.limits.get(key).map(String::as_str);
    let value = match own {
        Some("object") => {
            let mut members = Vec::new();
            for p in &schema.properties {
                let hidden = api.resolve(&p.schema).is_some_and(|s| match way {
                    Way::Sent => s.read_only || p.schema.read_only,
                    Way::Got => s.write_only || p.schema.write_only,
                });
                if hidden {
                    continue;
                }
                match make(api, &p.schema, way, depth + 1, left) {
                    Some(value) => members.push((p.name.clone(), value)),
                    None if p.required => members.push((p.name.clone(), Node::new(Value::Null))),
                    None => {}
                }
            }
            if let (true, Others::Are(of)) = (members.is_empty(), &schema.others)
                && let Some(value) = make(api, of, way, depth + 1, left)
            {
                members.push(("name".into(), value));
            }
            Value::Map(members)
        }
        Some("array") => {
            let item = schema.items.as_ref();
            let item = item.and_then(|i| make(api, i, way, depth + 1, left));
            Value::List(item.into_iter().collect())
        }
        Some("integer") => {
            let least = limit("minimum").and_then(|m| m.parse::<i64>().ok());
            Value::Number(least.unwrap_or(1).to_string())
        }
        Some("number") => Value::Number(limit("minimum").unwrap_or("1.5").to_owned()),
        Some("boolean") => Value::Bool(true),
        Some("string") => Value::Text(word(schema)),
        _ => Value::Null,
    };
    let value = Node::new(value);
    Some(match out {
        Some(before) => merged(before, value),
        None => value,
    })
}

/// A text of a format.
fn word(schema: &Schema) -> String {
    let known = match schema.format.as_deref() {
        Some("date-time") => "2026-01-31T12:00:00Z",
        Some("date") => "2026-01-31",
        Some("time") => "12:00:00Z",
        Some("duration") => "PT1H",
        Some("uuid") => "3fa85f64-5717-4562-b3fc-2c963f66afa6",
        Some("email") => "name@example.com",
        Some("hostname") => "example.com",
        Some("uri" | "url") => "https://example.com",
        Some("ipv4") => "192.0.2.1",
        Some("ipv6") => "2001:db8::1",
        Some("byte") => "dGV4dA==",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let limit = |key: &str| schema.limits.get(key).and_then(|m| m.parse::<usize>().ok());
    let least = limit("minLength").unwrap_or(0).min(200);
    let most = limit("maxLength").unwrap_or(usize::MAX);
    let mut out: String = "text".chars().take(most).collect();
    while out.chars().count() < least {
        out.push('t');
    }
    out
}

/// The members of both, the later one's first choice.
fn merged(a: Node, b: Node) -> Node {
    match (a.value, b.value) {
        (Value::Map(mut a), Value::Map(b)) => {
            for (key, value) in b {
                a.retain(|(k, _)| *k != key);
                a.push((key, value));
            }
            Node::new(Value::Map(a))
        }
        (Value::Null, b) => Node::new(b),
        (a, _) => Node::new(a),
    }
}

/// A value as JSON, with two spaces for each level.
pub fn json(node: &Node) -> String {
    let mut out = String::new();
    write(node, 0, &mut out);
    out
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn write(node: &Node, level: usize, out: &mut String) {
    let line = |out: &mut String, level: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(level));
    };
    match &node.value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        // What only YAML writes so (`0x1F`, `.inf`) is no number of JSON.
        Value::Number(n) if serde_json::from_str::<serde_json::Number>(n).is_ok() => {
            out.push_str(n);
        }
        Value::Number(t) | Value::DateTime(t) | Value::Text(t) => out.push_str(&quoted(t)),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(members) if members.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i > 0 { "," } else { "" });
                line(out, level + 1);
                write(item, level + 1, out);
            }
            line(out, level);
            out.push(']');
        }
        Value::Map(members) => {
            out.push('{');
            for (i, (key, value)) in members.iter().enumerate() {
                out.push_str(if i > 0 { "," } else { "" });
                line(out, level + 1);
                out.push_str(&quoted(key));
                out.push_str(": ");
                write(value, level + 1, out);
            }
            line(out, level);
            out.push('}');
        }
    }
}
