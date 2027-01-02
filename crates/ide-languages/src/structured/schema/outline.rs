//! A schema as the schemas it is made of, and what its draft says of it.

use serde_json::Value;

use super::index::{Dialect, Index, REFERENCES, inside, life};
use super::report::escaped;
use super::{At, SchemaSet, compiled, short};

/// A schema inside a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub depth: usize,
    /// Where it is, as a JSON pointer.
    pub pointer: String,
    /// The keyword it stands in; empty for the whole.
    pub keyword: String,
    /// Its name or number there.
    pub name: Option<String>,
    /// What it accepts, in a few words.
    pub says: String,
    pub title: Option<String>,
    /// The object it is a property of asks for it.
    pub required: bool,
    /// What its `$ref` says, and where that is.
    pub reference: Option<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub written: String,
    /// The document by the name it was loaded as, and the pointer in it.
    pub target: Option<(String, String)>,
}

/// Most parts shown.
pub const MAX_PARTS: usize = 20_000;

/// The schemas of the main document, each before those inside it, and
/// whether there are more than are given.
pub fn parts(set: &SchemaSet) -> (Vec<Part>, bool) {
    let index = Index::new(set);
    let mut out = Vec::new();
    let root = At {
        resource: 0,
        schema: &set.main.root,
    };
    let mut links = Vec::new();
    let mut stack = vec![(root, 0, String::new(), "", None, false)];
    while let Some((at, depth, pointer, keyword, name, required)) = stack.pop() {
        if out.len() >= MAX_PARTS {
            return (out, true);
        }
        let map = at.schema.as_object();
        let link = REFERENCES
            .iter()
            .find_map(|key| index.target(at, key, &[at.resource]));
        if let Some((_, Some(target))) = link {
            links.push((out.len(), std::ptr::from_ref(target.schema) as usize));
        }
        if let Some(map) = map {
            let needed: Vec<&str> = (map.get("required").and_then(Value::as_array))
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            for (word, name, schema) in inside(map).into_iter().rev() {
                let inner = match &name {
                    Some(name) => format!("{pointer}/{word}/{}", escaped(name)),
                    None => format!("{pointer}/{word}"),
                };
                let required =
                    word == "properties" && name.as_deref().is_some_and(|n| needed.contains(&n));
                stack.push((
                    index.sub(at, schema),
                    depth + 1,
                    inner,
                    word,
                    name,
                    required,
                ));
            }
        }
        out.push(Part {
            depth,
            pointer,
            keyword: keyword.to_owned(),
            name,
            says: says(at.schema),
            title: map
                .and_then(|m| m.get("title").or_else(|| m.get("description")))
                .and_then(Value::as_str)
                .map(|t| t.lines().next().unwrap_or("").to_owned()),
            required,
            reference: link.map(|(written, _)| Link {
                written: written.to_owned(),
                target: None,
            }),
        });
    }
    // Where the references lead, found in one walk.
    let all = super::report::pointers(set, links.iter().map(|(_, a)| *a));
    for (part, address) in links {
        if let Some(link) = &mut out[part].reference {
            link.target = all.get(&address).cloned();
        }
    }
    (out, false)
}

/// What a schema accepts, as far as it says so itself.
fn says(schema: &Value) -> String {
    let Some(map) = schema.as_object() else {
        return match schema {
            Value::Bool(false) => "nothing",
            _ => "anything",
        }
        .to_owned();
    };
    let mut out: Vec<String> = Vec::new();
    match map.get("type") {
        Some(Value::String(t)) => out.push(t.clone()),
        Some(Value::Array(all)) => {
            let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
            out.push(all.join(" or "));
        }
        _ => {}
    }
    if let Some(c) = map.get("const") {
        out.push(format!("= {}", short(c)));
    }
    if let Some(Value::Array(all)) = map.get("enum") {
        let mut shown: Vec<String> = all.iter().take(5).map(short).collect();
        if all.len() > 5 {
            shown.push("…".to_owned());
        }
        out.push(shown.join(" | "));
    }
    for (word, sign) in [
        ("minimum", "≥"),
        ("exclusiveMinimum", ">"),
        ("maximum", "≤"),
        ("exclusiveMaximum", "<"),
        ("multipleOf", "multiple of"),
    ] {
        if let Some(Value::Number(n)) = map.get(word) {
            out.push(format!("{sign} {n}"));
        }
    }
    for (low, high, what) in [
        ("minLength", "maxLength", "characters"),
        ("minItems", "maxItems", "items"),
        ("minProperties", "maxProperties", "members"),
    ] {
        let number = |w: &str| map.get(w).and_then(Value::as_u64);
        match (number(low), number(high)) {
            (Some(a), Some(b)) if a == b => out.push(format!("{a} {what}")),
            (Some(a), Some(b)) => out.push(format!("{a} to {b} {what}")),
            (Some(a), None) => out.push(format!("{a} or more {what}")),
            (None, Some(b)) => out.push(format!("at most {b} {what}")),
            (None, None) => {}
        }
    }
    if let Some(p) = map.get("pattern").and_then(Value::as_str) {
        let p: String = p.chars().take(40).collect();
        out.push(format!("like {p}"));
    }
    if let Some(f) = map.get("format").and_then(Value::as_str) {
        out.push(format!("format {f}"));
    }
    if map.get("uniqueItems") == Some(&Value::Bool(true)) {
        out.push("all different".to_owned());
    }
    if map.get("additionalProperties") == Some(&Value::Bool(false)) {
        out.push("no others".to_owned());
    }
    if map.get("deprecated") == Some(&Value::Bool(true)) {
        out.push("deprecated".to_owned());
    }
    out.join(", ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemarkKind {
    /// The draft does not have the keyword, so it does nothing.
    OtherDraft,
    /// The draft does not look at what is beside a `$ref`.
    BesideReference,
    /// Nothing that is loaded has this address.
    NoTarget,
    /// A pattern that cannot be read, or only by JavaScript.
    Pattern,
}

impl RemarkKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::OtherDraft => "schema-draft",
            Self::BesideReference => "schema-beside-ref",
            Self::NoTarget => "schema-ref",
            Self::Pattern => "schema-pattern",
        }
    }
}

/// Something in a schema that does not do what it seems to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remark {
    pub kind: RemarkKind,
    /// The member it is about, as a JSON pointer.
    pub pointer: String,
    pub message: String,
}

/// Most remarks about one schema.
pub const MAX_REMARKS: usize = 200;

/// What is odd in the main document. The draft's own schema finds what is
/// not a schema at all; this finds what is one and has no effect.
pub fn remarks(set: &SchemaSet) -> Vec<Remark> {
    let index = Index::new(set);
    let mut out = Vec::new();
    let root = At {
        resource: 0,
        schema: &set.main.root,
    };
    let mut stack = vec![(root, String::new())];
    while let Some((at, pointer)) = stack.pop() {
        if out.len() >= MAX_REMARKS {
            break;
        }
        let Some(map) = at.schema.as_object() else {
            continue;
        };
        let mut add = |kind, word: &str, message: String| {
            out.push(Remark {
                kind,
                pointer: format!("{pointer}/{}", escaped(word)),
                message,
            });
        };
        if let Some(dialect) = index.dialect(at) {
            let alone = dialect.lone_references() && map.contains_key("$ref");
            for word in map.keys() {
                if let Some((first, last)) = life(word).filter(|_| !dialect.knows(word)) {
                    // `definitions` only holds schemas: that works anywhere.
                    if matches!(&**word, "definitions" | "$defs" | "id" | "$comment") {
                        continue;
                    }
                    let when = match (dialect < first, instead(word)) {
                        (true, _) => format!("it came with {}", first.called()),
                        (false, Some(new)) => format!("{new} took its place"),
                        (false, None) => format!("it ended with {}", last.called()),
                    };
                    add(
                        RemarkKind::OtherDraft,
                        word,
                        format!(
                            "{} has no `{word}`, so it does nothing: {when}",
                            dialect.called()
                        ),
                    );
                } else if alone && decides(word) {
                    add(
                        RemarkKind::BesideReference,
                        word,
                        format!(
                            "{} does not look at `{word}` beside `$ref`. Put both in `allOf`",
                            dialect.called()
                        ),
                    );
                }
            }
            if dialect == Dialect::Draft2020 && map.get("items").is_some_and(Value::is_array) {
                add(
                    RemarkKind::OtherDraft,
                    "items",
                    "In Draft 2020-12 a list of schemas is `prefixItems`; `items` is one schema"
                        .to_owned(),
                );
            }
        }
        for key in REFERENCES {
            if let Some((r, None)) = index.target(at, key, &[at.resource]) {
                add(
                    RemarkKind::NoTarget,
                    key,
                    format!("`{r}` is not here, so it accepts anything"),
                );
            }
        }
        if let Some(p) = map.get("pattern").and_then(Value::as_str)
            && compiled(p).is_none()
        {
            add(
                RemarkKind::Pattern,
                "pattern",
                "Sorite cannot read this pattern and does not check it".to_owned(),
            );
        }
        for (word, name, schema) in inside(map).into_iter().rev() {
            let inner = match name {
                Some(name) => format!("{pointer}/{word}/{}", escaped(&name)),
                None => format!("{pointer}/{word}"),
            };
            stack.push((index.sub(at, schema), inner));
        }
    }
    out
}

/// What later drafts say in place of a keyword.
fn instead(word: &str) -> Option<&'static str> {
    Some(match word {
        "dependencies" => "`dependentRequired` or `dependentSchemas`",
        "additionalItems" => "`items` beside `prefixItems`",
        "$recursiveRef" => "`$dynamicRef`",
        "$recursiveAnchor" => "`$dynamicAnchor`",
        _ => return None,
    })
}

/// A keyword that decides whether a value is accepted.
fn decides(word: &str) -> bool {
    matches!(
        word,
        "type"
            | "enum"
            | "const"
            | "properties"
            | "patternProperties"
            | "additionalProperties"
            | "required"
            | "propertyNames"
            | "minProperties"
            | "maxProperties"
            | "items"
            | "additionalItems"
            | "contains"
            | "minItems"
            | "maxItems"
            | "uniqueItems"
            | "minimum"
            | "maximum"
            | "exclusiveMinimum"
            | "exclusiveMaximum"
            | "multipleOf"
            | "minLength"
            | "maxLength"
            | "pattern"
            | "allOf"
            | "anyOf"
            | "oneOf"
            | "not"
            | "if"
            | "dependencies"
    )
}
