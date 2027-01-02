//! Where the parts of a set of schemas are: the addresses (`$id`) and the
//! anchors in them, and the draft each part is written in. Read once for
//! each use, from the places where a schema can stand and nowhere else, so
//! an `$id` in an `enum` is a value and not an address.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::{At, SchemaSet, join_url};
use crate::structured::Segment;

/// A release of JSON Schema. They are not alike: a keyword can be missing
/// from one, or mean something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dialect {
    Draft4,
    Draft6,
    Draft7,
    Draft2019,
    Draft2020,
}

impl Dialect {
    pub const ALL: [Self; 5] = [
        Self::Draft4,
        Self::Draft6,
        Self::Draft7,
        Self::Draft2019,
        Self::Draft2020,
    ];

    pub fn called(self) -> &'static str {
        match self {
            Self::Draft4 => "Draft 4",
            Self::Draft6 => "Draft 6",
            Self::Draft7 => "Draft 7",
            Self::Draft2019 => "Draft 2019-09",
            Self::Draft2020 => "Draft 2020-12",
        }
    }

    /// What `$schema` says for it.
    pub fn uri(self) -> &'static str {
        match self {
            Self::Draft4 => "http://json-schema.org/draft-04/schema#",
            Self::Draft6 => "http://json-schema.org/draft-06/schema#",
            Self::Draft7 => "http://json-schema.org/draft-07/schema#",
            Self::Draft2019 => "https://json-schema.org/draft/2019-09/schema",
            Self::Draft2020 => "https://json-schema.org/draft/2020-12/schema",
        }
    }

    /// The draft that an address names. `https` is taken for `http`, which
    /// many files have.
    pub fn named(uri: &str) -> Option<Self> {
        let plain = |u: &str| {
            let u = u.trim().trim_end_matches('#');
            u.split_once("://").map_or(u, |(_, rest)| rest).to_owned()
        };
        let asked = plain(uri);
        Self::ALL.into_iter().find(|d| plain(d.uri()) == asked)
    }

    /// The draft that a schema says it is written in.
    pub fn of(schema: &Value) -> Option<Self> {
        Self::named(schema.get("$schema")?.as_str()?)
    }

    /// Whether `keyword` has a meaning in this draft. A word that no draft
    /// has is not for this to judge.
    pub fn knows(self, keyword: &str) -> bool {
        life(keyword).is_none_or(|(first, last)| (first..=last).contains(&self))
    }

    /// `$ref` stands alone: what is beside it is not looked at.
    pub(super) fn lone_references(self) -> bool {
        self <= Self::Draft7
    }
}

/// The first and last draft that have a keyword, where not all have it.
pub fn life(keyword: &str) -> Option<(Dialect, Dialect)> {
    use Dialect::{Draft4, Draft6, Draft7, Draft2019, Draft2020};
    Some(match keyword {
        "id" => (Draft4, Draft4),
        "$id" | "const" | "contains" | "propertyNames" | "examples" => (Draft6, Draft2020),
        "if" | "then" | "else" | "$comment" | "readOnly" | "writeOnly" | "contentEncoding"
        | "contentMediaType" => (Draft7, Draft2020),
        "definitions" | "dependencies" => (Draft4, Draft7),
        "additionalItems" => (Draft4, Draft2019),
        "$recursiveRef" | "$recursiveAnchor" => (Draft2019, Draft2019),
        "$defs"
        | "$anchor"
        | "$vocabulary"
        | "dependentRequired"
        | "dependentSchemas"
        | "unevaluatedProperties"
        | "unevaluatedItems"
        | "minContains"
        | "maxContains"
        | "contentSchema"
        | "deprecated" => (Draft2019, Draft2020),
        "prefixItems" | "$dynamicRef" | "$dynamicAnchor" => (Draft2020, Draft2020),
        _ => return None,
    })
}

/// How the schemas inside a keyword's value lie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holds {
    One,
    List,
    /// By name; what is no schema among them is not one.
    Named,
}

/// The keywords that hold schemas.
pub(super) fn holds(keyword: &str, value: &Value) -> Option<Holds> {
    Some(match keyword {
        "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas"
        | "dependencies" => Holds::Named,
        "allOf" | "anyOf" | "oneOf" | "prefixItems" => Holds::List,
        "items" if value.is_array() => Holds::List,
        "items"
        | "additionalProperties"
        | "additionalItems"
        | "contains"
        | "propertyNames"
        | "not"
        | "if"
        | "then"
        | "else"
        | "unevaluatedProperties"
        | "unevaluatedItems"
        | "contentSchema" => Holds::One,
        _ => return None,
    })
}

/// Whether the value at `path` of a schema document is a schema, by the
/// keywords on the way.
pub fn is_schema_at(path: &[Segment]) -> bool {
    let mut rest = path;
    loop {
        let [Segment::Key(word), more @ ..] = rest else {
            return rest.is_empty();
        };
        // Only `items` can be both.
        let list = Value::Array(Vec::new());
        let value = match more.first() {
            Some(Segment::Index(_)) => &list,
            _ => &Value::Null,
        };
        rest = match (holds(word, value), more) {
            (Some(Holds::One), _) => more,
            (Some(Holds::List), [Segment::Index(_), more @ ..])
            | (Some(Holds::Named), [Segment::Key(_), more @ ..]) => more,
            _ => return false,
        };
    }
}

/// The schemas directly inside `schema`: keyword, name or number in it, and
/// the schema.
pub(super) fn inside(schema: &Map<String, Value>) -> Vec<(&str, Option<String>, &Value)> {
    let mut out = Vec::new();
    for (keyword, value) in schema {
        let is_schema = |v: &Value| v.is_object() || v.is_boolean();
        match (holds(keyword, value), value) {
            (Some(Holds::One), v) if is_schema(v) => out.push((&**keyword, None, v)),
            (Some(Holds::List), Value::Array(list)) => {
                for (i, v) in list.iter().enumerate().filter(|(_, v)| is_schema(v)) {
                    out.push((&**keyword, Some(i.to_string()), v));
                }
            }
            (Some(Holds::Named), Value::Object(map)) => {
                for (name, v) in map.iter().filter(|(_, v)| is_schema(v)) {
                    out.push((&**keyword, Some(name.clone()), v));
                }
            }
            _ => {}
        }
    }
    out
}

/// A schema with an address of its own, and all in it up to the next one.
#[derive(Debug)]
pub(super) struct Resource<'a> {
    pub uri: String,
    pub root: &'a Value,
    /// None where it names none, or one that Sorite does not have: every
    /// keyword counts then.
    pub dialect: Option<Dialect>,
}

/// Most schemas looked at.
const MAX_SCHEMAS: usize = 200_000;

#[derive(Debug, Default)]
pub(super) struct Index<'a> {
    pub resources: Vec<Resource<'a>>,
    by_uri: HashMap<String, usize>,
    /// Those that stand inside another one, by where they are.
    embedded: HashMap<*const Value, usize>,
    /// Resource and name; whether it is a dynamic one.
    anchors: HashMap<(usize, String), (At<'a>, bool)>,
    /// Some schema has an `unevaluated…` keyword, so every branch that
    /// matches counts, not only the first.
    pub collects: bool,
}

fn trimmed(uri: &str) -> &str {
    uri.trim_end_matches('#')
}

impl<'a> Index<'a> {
    pub fn new(set: &'a SchemaSet) -> Self {
        let mut index = Self::default();
        let mut left = MAX_SCHEMAS;
        for doc in std::iter::once(&set.main).chain(&set.others) {
            let at = index.resources.len();
            let dialect = Dialect::of(&doc.root);
            let own = address(&doc.root, dialect).map(|own| join_url(&doc.id, own));
            index
                .by_uri
                .entry(trimmed(&doc.id).to_owned())
                .or_insert(at);
            let uri = own.unwrap_or_else(|| doc.id.clone());
            let uri = uri.split('#').next().unwrap_or("").to_owned();
            index.by_uri.entry(uri.clone()).or_insert(at);
            index.resources.push(Resource {
                uri,
                root: &doc.root,
                dialect,
            });
            index.walk(&doc.root, at, &mut left);
        }
        index
    }

    fn walk(&mut self, root: &'a Value, resource: usize, left: &mut usize) {
        let mut stack = vec![(root, resource)];
        while let Some((schema, mut resource)) = stack.pop() {
            let Some(map) = schema.as_object() else {
                continue;
            };
            let Some(rest) = left.checked_sub(1) else {
                return;
            };
            *left = rest;
            let outer = self.resources[resource].dialect;
            let dialect = match schema.get("$schema") {
                Some(_) => Dialect::of(schema),
                None => outer,
            };
            let alone = map.contains_key("$ref") && dialect.is_some_and(Dialect::lone_references);
            if let Some(id) = address(schema, dialect).filter(|_| !alone) {
                let (base, fragment) = id.split_once('#').unwrap_or((id, ""));
                if !base.is_empty() && !std::ptr::eq(schema, self.resources[resource].root) {
                    let uri = join_url(&self.resources[resource].uri, base);
                    resource = self.resources.len();
                    self.by_uri.entry(uri.clone()).or_insert(resource);
                    self.embedded.insert(std::ptr::from_ref(schema), resource);
                    self.resources.push(Resource {
                        uri,
                        root: schema,
                        dialect,
                    });
                }
                // Before there was `$anchor`.
                if !fragment.is_empty()
                    && !fragment.starts_with('/')
                    && dialect.is_none_or(Dialect::lone_references)
                {
                    self.anchor(resource, fragment, schema, false);
                }
            }
            for (key, dynamic) in [("$anchor", false), ("$dynamicAnchor", true)] {
                if dialect.is_none_or(|d| d.knows(key))
                    && let Some(name) = map.get(key).and_then(Value::as_str)
                {
                    self.anchor(resource, name, schema, dynamic);
                }
            }
            self.collects |=
                map.contains_key("unevaluatedProperties") || map.contains_key("unevaluatedItems");
            stack.extend(inside(map).into_iter().rev().map(|(_, _, s)| (s, resource)));
        }
    }

    fn anchor(&mut self, resource: usize, name: &str, schema: &'a Value, dynamic: bool) {
        let at = At { resource, schema };
        self.anchors
            .entry((resource, name.to_owned()))
            .or_insert((at, dynamic));
    }

    /// The resource that a document is, by its root.
    pub fn document(&self, root: &Value) -> Option<usize> {
        self.resources
            .iter()
            .position(|r| std::ptr::eq(r.root, root))
    }

    /// An address as it is read from a schema.
    pub fn address(&self, from: At<'_>, relative: &str) -> String {
        join_url(&self.resources[from.resource].uri, relative)
    }

    pub fn has(&self, address: &str) -> bool {
        self.by_uri.contains_key(address)
    }

    pub fn dialect(&self, at: At<'_>) -> Option<Dialect> {
        self.resources[at.resource].dialect
    }

    /// A keyword of a schema, where its draft has it.
    pub fn get(&self, at: At<'a>, keyword: &str) -> Option<&'a Value> {
        let value = at.schema.get(keyword)?;
        self.dialect(at)
            .is_none_or(|d| d.knows(keyword))
            .then_some(value)
    }

    /// A schema inside another one.
    pub fn sub(&self, at: At<'a>, schema: &'a Value) -> At<'a> {
        let resource = match self.embedded.is_empty() {
            true => at.resource,
            false => *(self.embedded.get(&std::ptr::from_ref(schema))).unwrap_or(&at.resource),
        };
        At { resource, schema }
    }

    /// What a `$ref` of a schema names, of what is loaded.
    pub fn reference(&self, from: At<'a>, r: &str) -> Option<At<'a>> {
        let (base, fragment) = r.split_once('#').unwrap_or((r, ""));
        let resource = if base.is_empty() {
            from.resource
        } else {
            let absolute = join_url(&self.resources[from.resource].uri, base);
            *self
                .by_uri
                .get(&absolute)
                .or_else(|| self.by_uri.get(base))?
        };
        let root = At {
            resource,
            schema: self.resources[resource].root,
        };
        let fragment = decoded(fragment);
        if fragment.is_empty() {
            return Some(root);
        }
        let Some(pointer) = fragment.strip_prefix('/') else {
            let found = self.anchors.get(&(resource, fragment))?;
            return Some(found.0);
        };
        let mut at = root;
        for part in pointer.split('/') {
            let part = part.replace("~1", "/").replace("~0", "~");
            let next = match at.schema {
                Value::Object(map) => map.get(&part)?,
                Value::Array(list) => list.get(part.parse::<usize>().ok()?)?,
                _ => return None,
            };
            at = self.sub(at, next);
        }
        Some(at)
    }

    /// What a `$dynamicRef` names, reached through the resources of
    /// `scope`, outermost first. Where its anchor is an ordinary one, it is
    /// an ordinary reference.
    pub fn dynamic(&self, from: At<'a>, r: &str, scope: &[usize]) -> Option<At<'a>> {
        let first = self.reference(from, r)?;
        let name = r.split_once('#').map_or("", |(_, f)| f);
        if first.schema.get("$dynamicAnchor").and_then(Value::as_str) != Some(name) {
            return Some(first);
        }
        let outermost = scope.iter().find_map(|&resource| {
            let (at, dynamic) = self.anchors.get(&(resource, name.to_owned()))?;
            dynamic.then_some(*at)
        });
        Some(outermost.unwrap_or(first))
    }

    /// What a `$recursiveRef` names (2019-09): the outermost schema on the
    /// way here that lets itself be taken.
    pub fn recursive(&self, from: At<'a>, scope: &[usize]) -> At<'a> {
        let whole = |resource: usize| At {
            resource,
            schema: self.resources[resource].root,
        };
        let open = |at: &At<'_>| at.schema.get("$recursiveAnchor") == Some(&Value::Bool(true));
        let first = whole(from.resource);
        if !open(&first) {
            return first;
        }
        (scope.iter().map(|&r| whole(r)).find(open)).unwrap_or(first)
    }

    /// The reference of a schema and what it names.
    pub fn target(
        &self,
        at: At<'a>,
        key: &str,
        scope: &[usize],
    ) -> Option<(&'a str, Option<At<'a>>)> {
        let r = self.get(at, key)?.as_str()?;
        Some((
            r,
            match key {
                "$ref" => self.reference(at, r),
                "$dynamicRef" => self.dynamic(at, r, scope),
                _ => Some(self.recursive(at, scope)),
            },
        ))
    }
}

/// The keywords that name another schema.
pub(super) const REFERENCES: [&str; 3] = ["$ref", "$dynamicRef", "$recursiveRef"];

/// What a schema says its address is.
pub(super) fn address(schema: &Value, dialect: Option<Dialect>) -> Option<&str> {
    let key = match dialect {
        Some(Dialect::Draft4) => "id",
        Some(_) => "$id",
        // Of a schema that does not say its draft.
        None if schema.get("$id").is_some() => "$id",
        None if schema.get("$schema").is_some() => "id",
        None => return None,
    };
    schema.get(key)?.as_str()
}

/// `%41` as it was meant.
fn decoded(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let pair = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match pair {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
