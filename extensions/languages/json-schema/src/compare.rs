//! What differs between two versions of a schema, and whether it then
//! accepts more or less. Worked out keyword by keyword: whether one schema
//! accepts all that another does cannot be decided in general, so what a
//! keyword alone does not say is called unclear, and never fine.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// What a change does to the values that are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effect {
    /// Some value that was accepted is not any more.
    Less,
    /// Cannot be said from the keyword.
    Unclear,
    /// Some value is accepted that was not, and none less.
    More,
    /// A note for people; the same values are accepted.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Where, as a JSON pointer: in the new schema, or where it was in the
    /// old one when it is gone.
    pub pointer: String,
    pub gone: bool,
    pub effect: Effect,
    pub says: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Comparison {
    pub changes: Vec<Change>,
    /// There are more than are listed.
    pub more: bool,
}

impl Comparison {
    pub fn count(&self, effect: Effect) -> usize {
        self.changes.iter().filter(|c| c.effect == effect).count()
    }
}

/// Most changes listed.
pub const MAX_CHANGES: usize = 2000;
const MAX_DEPTH: usize = 200;

pub fn compare(old: &Value, new: &Value) -> Comparison {
    let mut work = Work {
        out: Vec::new(),
        more: false,
    };
    work.schema(old, new, "", Side::Plain, 0);
    Comparison {
        changes: work.out,
        more: work.more,
    }
}

/// How a schema counts for the whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Accepting less here is accepting less.
    Plain,
    /// Under `not`: the other way round.
    Turned,
    /// In `if`, `oneOf` or `contains` with a most: it can be either.
    Either,
}

impl Side {
    fn of(self, effect: Effect) -> Effect {
        match (self, effect) {
            (_, Effect::Note) => Effect::Note,
            (Self::Plain, e) => e,
            (Self::Turned, Effect::Less) => Effect::More,
            (Self::Turned, Effect::More) => Effect::Less,
            (Self::Turned | Self::Either, _) => Effect::Unclear,
        }
    }

    fn turned(self) -> Self {
        match self {
            Self::Plain => Self::Turned,
            Self::Turned => Self::Plain,
            Self::Either => Self::Either,
        }
    }
}

struct Work {
    out: Vec<Change>,
    more: bool,
}

fn escaped(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

fn short(v: &Value) -> String {
    let all = v.to_string();
    match all.char_indices().nth(40) {
        Some((i, _)) => format!("{}…", &all[..i]),
        None => all,
    }
}

fn number(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

/// Words that only people read.
const NOTES: [&str; 13] = [
    "title",
    "description",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    "$comment",
    "format",
    "contentEncoding",
    "contentMediaType",
    "contentSchema",
    "$anchor",
];

/// A schema that accepts everything by what it says.
fn is_open(schema: &Value) -> bool {
    match schema {
        Value::Bool(b) => *b,
        Value::Object(map) => map.keys().all(|k| NOTES.contains(&&**k)),
        _ => true,
    }
}

impl Work {
    fn add(&mut self, side: Side, effect: Effect, pointer: &str, gone: bool, says: String) {
        if self.out.len() >= MAX_CHANGES {
            self.more = true;
            return;
        }
        self.out.push(Change {
            pointer: pointer.to_owned(),
            gone,
            effect: side.of(effect),
            says,
        });
    }

    fn schema(&mut self, old: &Value, new: &Value, at: &str, side: Side, depth: usize) {
        if old == new || self.more {
            return;
        }
        if depth > MAX_DEPTH {
            self.add(
                side,
                Effect::Unclear,
                at,
                false,
                "Too deep to compare".into(),
            );
            return;
        }
        let empty = Map::new();
        let (a, b) = match (old, new) {
            (Value::Object(a), Value::Object(b)) => (a, b),
            // `true` is a schema without a word.
            (Value::Object(a), Value::Bool(true)) => (a, &empty),
            (Value::Bool(true), Value::Object(b)) => (&empty, b),
            (Value::Bool(false), _) => {
                let says = "Nothing was accepted here; now something can be";
                return self.add(side, Effect::More, at, false, says.into());
            }
            (_, Value::Bool(false)) => {
                let says = "Nothing is accepted here any more";
                return self.add(side, Effect::Less, at, false, says.into());
            }
            _ => {
                let says = "This is no schema on both sides";
                return self.add(side, Effect::Unclear, at, false, says.into());
            }
        };
        let words: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for word in words {
            let (x, y) = (a.get(word), b.get(word));
            if x != y {
                self.word(word, (a, x), (b, y), at, side, depth);
            }
        }
    }

    fn word(
        &mut self,
        word: &str,
        (a, x): (&Map<String, Value>, Option<&Value>),
        (b, y): (&Map<String, Value>, Option<&Value>),
        at: &str,
        side: Side,
        depth: usize,
    ) {
        let here = format!("{at}/{}", escaped(word));
        let gone = y.is_none();
        let open = Value::Bool(true);
        let deeper = depth + 1;
        // A word that is there or not, or has another value.
        let plain = |added, removed, changed| match (x, y) {
            (None, _) => added,
            (_, None) => removed,
            _ => changed,
        };
        let told = match (x, y) {
            (None, Some(y)) => format!("`{word}` added: {}", short(y)),
            (Some(x), None) => format!("`{word}` removed: {}", short(x)),
            (Some(x), Some(y)) => format!("`{word}` was {} and is {}", short(x), short(y)),
            (None, None) => return,
        };
        use Effect::{Less, More, Note, Unclear};
        match word {
            _ if NOTES.contains(&word) => self.add(side, Note, &here, gone, told),
            "type" => {
                let (effect, says) = types(x, y);
                self.add(side, effect, &here, gone, says);
            }
            "enum" => self.values(x, y, &here, side, told),
            "const" => self.add(side, plain(Less, More, Less), &here, gone, told),
            "required" => self.names(x, y, &here, side),
            "minimum" | "exclusiveMinimum" | "minLength" | "minItems" | "minProperties"
            | "minContains" | "maximum" | "exclusiveMaximum" | "maxLength" | "maxItems"
            | "maxProperties" | "maxContains" => {
                let less = match (number(x), number(y)) {
                    (Some(x), Some(y)) => {
                        let low = word.starts_with("min") || word == "exclusiveMinimum";
                        if (y > x) == low { Less } else { More }
                    }
                    // Without `minContains` it is 1; `true` is Draft 4's.
                    _ if word == "minContains" => Unclear,
                    _ => plain(Less, More, Unclear),
                };
                self.add(side, less, &here, gone, told);
            }
            "multipleOf" => {
                let effect = match (number(x), number(y)) {
                    (Some(x), Some(y)) if x > 0.0 && (y / x).fract() == 0.0 => Less,
                    (Some(x), Some(y)) if y > 0.0 && (x / y).fract() == 0.0 => More,
                    _ => plain(Less, More, Unclear),
                };
                self.add(side, effect, &here, gone, told);
            }
            "uniqueItems" => {
                let is = |v: Option<&Value>| v == Some(&Value::Bool(true));
                let effect = match (is(x), is(y)) {
                    (false, true) => Less,
                    (true, false) => More,
                    _ => Note,
                };
                self.add(side, effect, &here, gone, told);
            }
            "pattern" => self.add(side, plain(Less, More, Unclear), &here, gone, told),
            "properties" => self.properties(a, b, &here, side, deeper),
            "patternProperties" | "dependentSchemas" | "dependencies" | "dependentRequired" => {
                self.named(x, y, &here, side, deeper);
            }
            "$defs" | "definitions" => {
                // They count only where something names them.
                self.definitions(x, y, &here, deeper);
            }
            "additionalProperties"
            | "unevaluatedProperties"
            | "additionalItems"
            | "unevaluatedItems"
            | "propertyNames" => {
                self.schema(x.unwrap_or(&open), y.unwrap_or(&open), &here, side, deeper);
            }
            "items" => match (x, y) {
                (Some(Value::Array(_)), _) | (_, Some(Value::Array(_))) => {
                    self.places(x, y, &here, side, deeper);
                }
                _ => self.schema(x.unwrap_or(&open), y.unwrap_or(&open), &here, side, deeper),
            },
            "prefixItems" => self.places(x, y, &here, side, deeper),
            "contains" => match (x, y) {
                (Some(x), Some(y)) => {
                    let most = a.contains_key("maxContains") || b.contains_key("maxContains");
                    let side = if most { Side::Either } else { side };
                    self.schema(x, y, &here, side, deeper);
                }
                _ => self.add(side, plain(Less, More, Unclear), &here, gone, told),
            },
            "not" => match (x, y) {
                (Some(x), Some(y)) => self.schema(x, y, &here, side.turned(), deeper),
                _ => self.add(side, plain(Less, More, Unclear), &here, gone, told),
            },
            "allOf" => self.choices(x, y, &here, (side, side), (Less, More), deeper),
            "anyOf" => self.choices(x, y, &here, (side, side), (More, Less), deeper),
            "oneOf" => self.choices(
                x,
                y,
                &here,
                (side, Side::Either),
                (Unclear, Unclear),
                deeper,
            ),
            "if" | "then" | "else" => match (x, y) {
                (Some(x), Some(y)) => {
                    let side = if word == "if" { Side::Either } else { side };
                    self.schema(x, y, &here, side, deeper);
                }
                _ => self.add(side, Unclear, &here, gone, told),
            },
            "$schema" => {
                let says = format!("{told}. The same words can mean something else");
                self.add(side, Unclear, &here, gone, says);
            }
            _ if word.starts_with('$') => self.add(side, Unclear, &here, gone, told),
            // No draft knows it.
            _ => self.add(side, Note, &here, gone, told),
        }
    }

    fn values(&mut self, x: Option<&Value>, y: Option<&Value>, at: &str, side: Side, told: String) {
        let (Some(Value::Array(x)), Some(Value::Array(y))) = (x, y) else {
            let effect = if y.is_some() {
                Effect::Less
            } else {
                Effect::More
            };
            return self.add(side, effect, at, y.is_none(), told);
        };
        for (from, to, effect, what) in [
            (x, y, Effect::Less, "is not accepted any more"),
            (y, x, Effect::More, "is accepted now"),
        ] {
            let lost: Vec<String> = (from.iter().filter(|v| !to.contains(v)))
                .map(short)
                .collect();
            if !lost.is_empty() {
                let says = format!("{} {what}", lost.join(", "));
                self.add(side, effect, at, false, says);
            }
        }
    }

    fn names(&mut self, x: Option<&Value>, y: Option<&Value>, at: &str, side: Side) {
        let of = |v: Option<&Value>| -> BTreeSet<String> {
            let all = v.and_then(Value::as_array).into_iter().flatten();
            all.filter_map(Value::as_str).map(str::to_owned).collect()
        };
        let (x, y) = (of(x), of(y));
        for name in y.difference(&x) {
            let says = format!("`{name}` has to be there now");
            self.add(side, Effect::Less, at, false, says);
        }
        for name in x.difference(&y) {
            let says = format!("`{name}` may be left out now");
            self.add(side, Effect::More, at, false, says);
        }
    }

    fn properties(
        &mut self,
        a: &Map<String, Value>,
        b: &Map<String, Value>,
        at: &str,
        side: Side,
        depth: usize,
    ) {
        let of = |m: &Map<String, Value>| {
            (m.get("properties").and_then(Value::as_object).cloned()).unwrap_or_default()
        };
        let closed = |m: &Map<String, Value>| {
            ["additionalProperties", "unevaluatedProperties"]
                .iter()
                .any(|w| m.get(*w).is_some_and(|v| !is_open(v)))
        };
        let (old, new) = (of(a), of(b));
        let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for name in names {
            let here = format!("{at}/{}", escaped(name));
            match (old.get(name), new.get(name)) {
                (Some(x), Some(y)) => self.schema(x, y, &here, side, depth),
                (None, Some(y)) => {
                    let (effect, says) = match (closed(a), is_open(y)) {
                        (true, _) => (Effect::More, "is allowed now"),
                        (false, true) => (Effect::Note, "is described now; it was allowed before"),
                        (false, false) => (
                            Effect::Less,
                            "is checked now; anything was allowed in it before",
                        ),
                    };
                    // What was allowed by another schema is not known here.
                    let effect = match a.get("additionalProperties") {
                        Some(Value::Object(_)) if closed(a) => Effect::Unclear,
                        _ => effect,
                    };
                    self.add(side, effect, &here, false, format!("`{name}` {says}"));
                }
                (Some(x), None) => {
                    let (effect, says) = match (closed(b), is_open(x)) {
                        (true, _) => (Effect::Less, "is not allowed any more"),
                        (false, true) => (Effect::Note, "is not described any more; it is allowed"),
                        (false, false) => (
                            Effect::More,
                            "is not checked any more; anything is allowed in it",
                        ),
                    };
                    let effect = match b.get("additionalProperties") {
                        Some(Value::Object(_)) if closed(b) => Effect::Unclear,
                        _ => effect,
                    };
                    self.add(side, effect, &here, true, format!("`{name}` {says}"));
                }
                (None, None) => {}
            }
        }
    }

    /// Schemas, or lists of names, that hold where a name does.
    fn named(&mut self, x: Option<&Value>, y: Option<&Value>, at: &str, side: Side, depth: usize) {
        let empty = Map::new();
        let of = |v: Option<&Value>| v.and_then(Value::as_object).unwrap_or(&empty).clone();
        let (x, y) = (of(x), of(y));
        let names: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
        for name in names {
            let here = format!("{at}/{}", escaped(name));
            let list = Value::Array(Vec::new());
            match (x.get(name), y.get(name)) {
                (Some(Value::Array(_)) | None, Some(Value::Array(_)))
                | (Some(Value::Array(_)), None) => self.names(
                    Some(x.get(name).unwrap_or(&list)),
                    Some(y.get(name).unwrap_or(&list)),
                    &here,
                    side,
                ),
                (x, y) => {
                    let open = Value::Bool(true);
                    self.schema(x.unwrap_or(&open), y.unwrap_or(&open), &here, side, depth);
                }
            }
        }
    }

    fn definitions(&mut self, x: Option<&Value>, y: Option<&Value>, at: &str, depth: usize) {
        let empty = Map::new();
        let of = |v: Option<&Value>| v.and_then(Value::as_object).unwrap_or(&empty).clone();
        let (x, y) = (of(x), of(y));
        let names: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
        for name in names {
            let here = format!("{at}/{}", escaped(name));
            match (x.get(name), y.get(name)) {
                // Under `not` something can name it: that is looked at
                // there, as a changed reference is not.
                (Some(x), Some(y)) => self.schema(x, y, &here, Side::Plain, depth),
                (None, _) => {
                    let says = format!("The definition `{name}` is new");
                    self.add(Side::Plain, Effect::Note, &here, false, says);
                }
                (_, None) => {
                    let says =
                        format!("The definition `{name}` is gone; who names it finds nothing");
                    self.add(Side::Plain, Effect::Unclear, &here, true, says);
                }
            }
        }
    }

    /// A schema for each place of a list.
    fn places(&mut self, x: Option<&Value>, y: Option<&Value>, at: &str, side: Side, depth: usize) {
        let (Some(Value::Array(x)), Some(Value::Array(y))) = (x, y) else {
            let says = "The items are described in another way".to_owned();
            return self.add(side, Effect::Unclear, at, y.is_none(), says);
        };
        for (i, (x, y)) in x.iter().zip(y).enumerate() {
            self.schema(x, y, &format!("{at}/{i}"), side, depth);
        }
        // What held for the rest does not hold for these, or does now.
        if x.len() != y.len() {
            let says = format!("{} places are described; it was {}", y.len(), x.len());
            self.add(side, Effect::Unclear, at, false, says);
        }
    }

    /// `allOf`, `anyOf` and `oneOf`. `inner` is how one of them counts, and
    /// `both` what one more and one fewer do.
    fn choices(
        &mut self,
        x: Option<&Value>,
        y: Option<&Value>,
        at: &str,
        (side, inner): (Side, Side),
        (added, removed): (Effect, Effect),
        depth: usize,
    ) {
        let (Some(Value::Array(x)), Some(Value::Array(y))) = (x, y) else {
            // No list asks for nothing, whatever the word.
            let (effect, says) = match y {
                Some(_) => (Effect::Less, "is asked for now"),
                None => (Effect::More, "is not asked for any more"),
            };
            let word = at.rsplit('/').next().unwrap_or(at);
            return self.add(side, effect, at, y.is_none(), format!("`{word}` {says}"));
        };
        // Equal ones belong together, wherever they stand.
        let mut old: Vec<usize> = (0..x.len()).filter(|i| !y.contains(&x[*i])).collect();
        let mut new: Vec<usize> = (0..y.len()).filter(|i| !x.contains(&y[*i])).collect();
        if old.len() == new.len() {
            for (i, j) in old.drain(..).zip(new.drain(..)) {
                self.schema(&x[i], &y[j], &format!("{at}/{j}"), inner, depth);
            }
        }
        for j in new {
            let says = format!("One more: {}", short(&y[j]));
            self.add(side, added, &format!("{at}/{j}"), false, says);
        }
        for i in old {
            let says = format!("One fewer: {}", short(&x[i]));
            self.add(side, removed, &format!("{at}/{i}"), true, says);
        }
    }
}

fn types(x: Option<&Value>, y: Option<&Value>) -> (Effect, String) {
    const ALL: [&str; 7] = [
        "array", "boolean", "integer", "null", "number", "object", "string",
    ];
    fn of(v: Option<&Value>) -> BTreeSet<&str> {
        let mut all: BTreeSet<&str> = match v {
            Some(Value::String(t)) => [t.as_str()].into(),
            Some(Value::Array(t)) => t.iter().filter_map(Value::as_str).collect(),
            _ => ALL.into(),
        };
        // Each whole number is a number.
        if all.contains("number") {
            all.insert("integer");
        }
        all
    }
    let (a, b) = (of(x), of(y));
    let says = match (x, y) {
        (None, Some(y)) => format!("Only {} now; any kind was accepted", short(y)),
        (Some(x), None) => format!("Any kind now; it was {}", short(x)),
        (Some(x), Some(y)) => format!("The type was {} and is {}", short(x), short(y)),
        (None, None) => String::new(),
    };
    let effect = match (a.is_subset(&b), b.is_subset(&a)) {
        (true, true) => Effect::Note,
        (true, false) => Effect::More,
        _ => Effect::Less,
    };
    (effect, says)
}
