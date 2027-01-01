//! Made-up data for tests: from a JSON Schema, or like an example. The same
//! seed gives the same data, on every computer.

use crate::value::{Node, Value, same};

/// Most items made at the top.
pub const MAX_ITEMS: usize = 10_000;
/// Most values made at all.
const MAX_VALUES: usize = 200_000;
/// Deepest nesting made; a schema can name itself.
const MAX_DEPTH: usize = 12;

/// Made data, and what of the schema it does not follow.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub node: Node,
    pub notes: Vec<String>,
}

/// `count` values that `schema` describes.
pub fn from_schema(schema: &Node, count: usize, seed: u64) -> Result<Made, String> {
    if !matches!(schema.value, Value::Map(_) | Value::Bool(true)) {
        return Err("A JSON Schema is an object.".to_owned());
    }
    make(count, seed, schema, |m, root| m.schema(root, "", 0))
}

/// `count` values like `example`: the same names and kinds. Of a list, each
/// is like one of its items.
pub fn from_example(example: &Node, count: usize, seed: u64) -> Result<Made, String> {
    make(count, seed, example, |m, root| match &root.value {
        Value::List(items) if !items.is_empty() => {
            let item = m.pick(items);
            m.like(item, "", 0)
        }
        _ => m.like(root, "", 0),
    })
}

fn make<'a>(
    count: usize,
    seed: u64,
    root: &'a Node,
    mut one: impl FnMut(&mut Maker<'a>, &'a Node) -> Value,
) -> Result<Made, String> {
    if count == 0 || count > MAX_ITEMS {
        return Err(format!("Between 1 and {MAX_ITEMS} can be made at once."));
    }
    let mut maker = Maker {
        root,
        state: seed,
        made: 0,
        notes: Vec::new(),
    };
    let mut out = Vec::new();
    for _ in 0..count {
        out.push(Node::new(one(&mut maker, root)));
        if maker.made > MAX_VALUES {
            maker.note(&format!(
                "Stopped after {} items: too much data.",
                out.len()
            ));
            break;
        }
    }
    let node = if count == 1 {
        out.remove(0)
    } else {
        Node::new(Value::List(out))
    };
    Ok(Made {
        node,
        notes: maker.notes,
    })
}

struct Maker<'a> {
    root: &'a Node,
    state: u64,
    made: usize,
    notes: Vec<String>,
}

const FIRST: [&str; 16] = [
    "Ada",
    "Grace",
    "Alan",
    "Edsger",
    "Barbara",
    "Donald",
    "Radia",
    "Ken",
    "Hedy",
    "Linus",
    "Margaret",
    "Dennis",
    "Katherine",
    "Niklaus",
    "Annie",
    "Tim",
];
const LAST: [&str; 16] = [
    "Moss",
    "Rivera",
    "Okafor",
    "Lindqvist",
    "Tanaka",
    "Novak",
    "Costa",
    "Byrne",
    "Haddad",
    "Petrov",
    "Silva",
    "Keller",
    "Nguyen",
    "Dubois",
    "Kowalski",
    "Marsh",
];
const CITIES: [&str; 8] = [
    "Lisbon", "Nairobi", "Osaka", "Bergen", "Quito", "Perth", "Gdansk", "Lyon",
];
const WORDS: [&str; 16] = [
    "amber", "basin", "cedar", "delta", "ember", "fjord", "grove", "harbour", "iris", "juniper",
    "kelp", "lagoon", "meadow", "nectar", "orchid", "pebble",
];

impl<'a> Maker<'a> {
    fn note(&mut self, text: &str) {
        if self.notes.len() < 20 && !self.notes.iter().any(|n| n == text) {
            self.notes.push(text.to_owned());
        }
    }

    /// SplitMix64: small, and the same everywhere.
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    /// From `low` to `high`, both possible.
    fn between(&mut self, low: i64, high: i64) -> i64 {
        let span = (high as i128 - low as i128).max(0) + 1;
        (low as i128 + (i128::from(self.next()) % span)) as i64
    }

    fn pick<T>(&mut self, of: &'a [T]) -> &'a T {
        let i = self.next() as usize % of.len();
        &of[i]
    }

    fn word(&mut self, of: &[&'static str]) -> &'static str {
        of[self.next() as usize % of.len()]
    }

    /// The part of the schema that `#/a/b` names.
    fn named(&self, reference: &str) -> Option<&'a Node> {
        let mut at = self.root;
        for part in reference.strip_prefix('#')?.split('/').skip(1) {
            let part = part.replace("~1", "/").replace("~0", "~");
            at = match &at.value {
                Value::List(items) => items.get(part.parse::<usize>().ok()?)?,
                value => value.get(&part)?,
            };
        }
        Some(at)
    }

    fn schema(&mut self, schema: &'a Node, name: &str, depth: usize) -> Value {
        self.made += 1;
        if depth > MAX_DEPTH || self.made > MAX_VALUES {
            return Value::Null;
        }
        let s = &schema.value;
        if let Some(Value::Text(reference)) = s.get("$ref").map(|n| &n.value) {
            return match self.named(reference) {
                Some(named) => self.schema(named, name, depth + 1),
                None => {
                    self.note(&format!(
                        "{reference} is not in this file; null stands for it."
                    ));
                    Value::Null
                }
            };
        }
        if let Some(constant) = s.get("const") {
            return constant.value.clone();
        }
        if let Some(Value::List(choices)) = s.get("enum").map(|n| &n.value)
            && !choices.is_empty()
        {
            return self.pick(choices).value.clone();
        }
        for choice in ["oneOf", "anyOf"] {
            if let Some(Value::List(of)) = s.get(choice).map(|n| &n.value)
                && !of.is_empty()
            {
                let one = self.pick(of);
                let made = self.schema(one, name, depth + 1);
                return self.with_members(made, schema, name, depth);
            }
        }
        for unused in [
            "pattern",
            "not",
            "if",
            "patternProperties",
            "dependentSchemas",
        ] {
            if s.get(unused).is_some() {
                self.note(&format!("\"{unused}\" is not followed."));
            }
        }
        let kind = match s.get("type").map(|n| &n.value) {
            Some(Value::Text(t)) => t.clone(),
            Some(Value::List(of)) if !of.is_empty() => match &self.pick(of).value {
                Value::Text(t) => t.clone(),
                _ => String::new(),
            },
            _ if s.get("properties").is_some() || s.get("allOf").is_some() => "object".into(),
            _ if s.get("items").is_some() || s.get("prefixItems").is_some() => "array".into(),
            _ => "string".into(),
        };
        match &*kind {
            "null" => Value::Null,
            "boolean" => Value::Bool(self.next().is_multiple_of(2)),
            "integer" | "number" => self.number(schema, name, kind == "integer"),
            "array" => self.list(schema, name, depth),
            "object" => self.with_members(Value::Map(Vec::new()), schema, name, depth),
            _ => self.string(schema, name),
        }
    }

    /// `made` with the members of `schema` and of all it is combined with.
    fn with_members(&mut self, made: Value, schema: &'a Node, name: &str, depth: usize) -> Value {
        let Value::Map(mut members) = made else {
            return made;
        };
        if let Some(Value::List(all)) = schema.value.get("allOf").map(|n| &n.value) {
            for part in all {
                if let Value::Map(more) = self.schema(part, name, depth + 1) {
                    for (key, node) in more {
                        if !members.iter().any(|(k, _)| *k == key) {
                            members.push((key, node));
                        }
                    }
                }
            }
        }
        let required: Vec<&str> = match schema.value.get("required").map(|n| &n.value) {
            Some(Value::List(names)) => names
                .iter()
                .filter_map(|n| match &n.value {
                    Value::Text(t) => Some(&**t),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        if let Some(Value::Map(properties)) = schema.value.get("properties").map(|n| &n.value) {
            for (key, of) in properties {
                // What may be left out is left out deep down, so that a
                // schema that names itself comes to an end.
                let needed = required.contains(&&**key);
                let skip = !needed && (depth > MAX_DEPTH / 2 || self.next().is_multiple_of(5));
                if skip || members.iter().any(|(k, _)| k == key) {
                    continue;
                }
                let value = self.schema(of, key, depth + 1);
                members.push((key.clone(), Node::new(value)));
            }
        }
        for key in required {
            if !members.iter().any(|(k, _)| k == key) {
                members.push((key.to_owned(), Node::new(self.by_name(key))));
            }
        }
        Value::Map(members)
    }

    fn limit(schema: &Node, key: &str) -> Option<i64> {
        match &schema.value.get(key)?.value {
            Value::Number(n) => n.parse::<f64>().ok().map(|n| n as i64),
            _ => None,
        }
    }

    fn number(&mut self, schema: &Node, name: &str, whole: bool) -> Value {
        let limit = |key| Self::limit(schema, key);
        let low = limit("minimum").or(limit("exclusiveMinimum").map(|n| n.saturating_add(1)));
        let high = limit("maximum").or(limit("exclusiveMaximum").map(|n| n.saturating_sub(1)));
        let name = name.to_ascii_lowercase();
        let (usual_low, usual_high) = match &*name {
            "age" => (18, 90),
            "year" => (1970, 2030),
            "port" => (1024, 65_535),
            _ => (0, 1000),
        };
        let (low, high) = match (low, high) {
            (Some(l), Some(h)) => (l, h),
            (Some(l), None) => (l, l.saturating_add(1000)),
            (None, Some(h)) => (h.saturating_sub(1000), h),
            (None, None) => (usual_low, usual_high),
        };
        if let Some(step) = limit("multipleOf").filter(|s| *s > 0) {
            let (from, to) = (
                low.div_euclid(step) + i64::from(low.rem_euclid(step) != 0),
                high.div_euclid(step),
            );
            return Value::Number((self.between(from, to) * step).to_string());
        }
        let n = self.between(low, high);
        if whole || n == high {
            return Value::Number(n.to_string());
        }
        // Hundredths, written and not counted: no rounding can differ.
        let part = self.between(0, 99);
        Value::Number(if n < 0 && part > 0 {
            format!(
                "{}.{:02}",
                if n == -1 {
                    "-0".into()
                } else {
                    (n + 1).to_string()
                },
                100 - part
            )
        } else {
            format!("{n}.{part:02}")
        })
    }

    fn list(&mut self, schema: &'a Node, name: &str, depth: usize) -> Value {
        let mut out: Vec<Node> = Vec::new();
        if let Some(Value::List(first)) = schema.value.get("prefixItems").map(|n| &n.value) {
            for item in first {
                out.push(Node::new(self.schema(item, name, depth + 1)));
            }
        }
        let least = Self::limit(schema, "minItems").unwrap_or(1).clamp(0, 1000);
        let most = Self::limit(schema, "maxItems")
            .unwrap_or(least.max(3))
            .clamp(least, 1000);
        let unique = matches!(
            schema.value.get("uniqueItems").map(|n| &n.value),
            Some(Value::Bool(true))
        );
        let Some(items) = schema.value.get("items") else {
            return Value::List(out);
        };
        let count = if depth > MAX_DEPTH / 2 {
            least
        } else {
            self.between(least, most)
        } as usize;
        let mut tries = 0;
        while out.len() < count && tries < count * 20 {
            tries += 1;
            let value = self.schema(items, name.strip_suffix('s').unwrap_or(name), depth + 1);
            if !unique || !out.iter().any(|n| same(&n.value, &value)) {
                out.push(Node::new(value));
            }
        }
        if out.len() < least as usize {
            self.note(&format!(
                "Not enough different items were found for \"{name}\"."
            ));
        }
        Value::List(out)
    }

    fn string(&mut self, schema: &Node, name: &str) -> Value {
        let text = match schema.value.get("format").map(|n| &n.value) {
            Some(Value::Text(format)) => match &**format {
                "date-time" => Some(self.moment()),
                "date" => Some(self.moment()[..10].to_owned()),
                "time" => Some(self.moment()[11..].to_owned()),
                "email" | "idn-email" => Some(self.email()),
                "uuid" => Some(self.uuid()),
                "uri" | "url" | "iri" | "uri-reference" => {
                    Some(format!("https://example.com/{}", self.word(&WORDS)))
                }
                "hostname" => Some(format!("{}.example.com", self.word(&WORDS))),
                // Addresses kept for examples (RFC 5737, RFC 3849).
                "ipv4" => Some(format!("192.0.2.{}", self.between(1, 254))),
                "ipv6" => Some(format!("2001:db8::{:x}", self.between(1, 65_535))),
                other => {
                    self.note(&format!("The format \"{other}\" is not followed."));
                    None
                }
            },
            _ => None,
        };
        if let Some(text) = text {
            return Value::Text(text);
        }
        let mut text = match self.by_name(name) {
            Value::Text(t) => t,
            _ => self.word(&WORDS).to_owned(),
        };
        let least = Self::limit(schema, "minLength")
            .unwrap_or(0)
            .clamp(0, 10_000) as usize;
        while text.chars().count() < least {
            text = format!("{text} {}", self.word(&WORDS));
        }
        if let Some(most) = Self::limit(schema, "maxLength") {
            text = text.chars().take(most.max(0) as usize).collect();
            if text.ends_with(' ') {
                text.pop();
                text.push('x');
            }
        }
        Value::Text(text)
    }

    /// Like `example`: what its name or its text says it is.
    fn like(&mut self, example: &'a Node, name: &str, depth: usize) -> Value {
        self.made += 1;
        if depth > MAX_DEPTH || self.made > MAX_VALUES {
            return Value::Null;
        }
        match &example.value {
            Value::Null => Value::Null,
            Value::Bool(_) => Value::Bool(self.next().is_multiple_of(2)),
            Value::Number(n) => {
                if name.eq_ignore_ascii_case("id") {
                    return Value::Number(self.between(1, 99_999).to_string());
                }
                let size = n.parse::<f64>().map_or(100.0, f64::abs).clamp(10.0, 1e15) as i64;
                let whole = self.between(0, size.saturating_mul(2));
                match n.split_once('.') {
                    Some((_, part)) if part.bytes().all(|b| b.is_ascii_digit()) => {
                        let digits = part.len().min(9);
                        let most = 10_i64.pow(digits as u32) - 1;
                        let part = self.between(0, most);
                        Value::Number(format!("{whole}.{part:0digits$}"))
                    }
                    _ => Value::Number(whole.to_string()),
                }
            }
            Value::DateTime(t) => Value::DateTime(self.moment_like(t)),
            Value::Text(t) => Value::Text(self.text_like(t, name)),
            Value::List(items) if items.is_empty() => Value::List(Vec::new()),
            Value::List(items) => {
                let count = self.between(1, items.len().clamp(1, 20) as i64 + 1);
                let singular = name.strip_suffix('s').unwrap_or(name);
                let list = (0..count).map(|_| {
                    let item = self.pick(items);
                    Node::new(self.like(item, singular, depth + 1))
                });
                Value::List(list.collect())
            }
            Value::Map(members) => Value::Map(
                members
                    .iter()
                    .map(|(k, n)| (k.clone(), Node::new(self.like(n, k, depth + 1))))
                    .collect(),
            ),
        }
    }

    fn moment_like(&mut self, text: &str) -> String {
        let moment = self.moment();
        if text.len() == 10 {
            moment[..10].to_owned()
        } else if text.contains(':') && !text.contains('-') {
            moment[11..19].to_owned()
        } else {
            moment
        }
    }

    fn text_like(&mut self, text: &str, name: &str) -> String {
        let b = text.as_bytes();
        let dated =
            b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(u8::is_ascii_digit);
        let uuid = b.len() == 36
            && [8, 13, 18, 23].iter().all(|i| b[*i] == b'-')
            && text.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        if uuid {
            self.uuid()
        } else if dated {
            self.moment_like(text)
        } else if text.contains('@') && !text.contains(' ') {
            self.email()
        } else if text.starts_with("http://") || text.starts_with("https://") {
            format!("https://example.com/{}", self.word(&WORDS))
        } else {
            match self.by_name(name) {
                Value::Text(t) => t,
                _ => self.word(&WORDS).to_owned(),
            }
        }
    }

    /// What a member with this name usually is.
    fn by_name(&mut self, name: &str) -> Value {
        let plain: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        Value::Text(match &*plain {
            "firstname" | "givenname" => self.word(&FIRST).to_owned(),
            "lastname" | "surname" | "familyname" => self.word(&LAST).to_owned(),
            "name" | "fullname" | "author" | "owner" | "user" | "username" => {
                format!("{} {}", self.word(&FIRST), self.word(&LAST))
            }
            "email" | "mail" => self.email(),
            "city" | "town" => self.word(&CITIES).to_owned(),
            "phone" | "telephone" => format!("+1 555 01{:02}", self.between(0, 99)),
            "id" | "uuid" | "guid" => self.uuid(),
            "url" | "website" | "link" => format!("https://example.com/{}", self.word(&WORDS)),
            _ => format!("{} {}", self.word(&WORDS), self.word(&WORDS)),
        })
    }

    fn email(&mut self) -> String {
        let (first, last) = (self.word(&FIRST), self.word(&LAST));
        format!("{first}.{last}@example.com").to_ascii_lowercase()
    }

    /// Version 4 in form; made from the seed, so not unique in the world.
    fn uuid(&mut self) -> String {
        let (a, b) = (self.next(), self.next());
        format!(
            "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
            a >> 32,
            a >> 16 & 0xffff,
            a & 0xfff,
            b >> 48 & 0x3fff | 0x8000,
            b & 0xffff_ffff_ffff
        )
    }

    /// Between 2020 and 2029.
    fn moment(&mut self) -> String {
        format!(
            "{}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            self.between(2020, 2029),
            self.between(1, 12),
            self.between(1, 28),
            self.between(0, 23),
            self.between(0, 59),
            self.between(0, 59)
        )
    }
}
