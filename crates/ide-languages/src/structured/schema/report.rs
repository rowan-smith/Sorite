//! Where a problem comes from, and what of a schema is not checked at all.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::index::{Index, REFERENCES, inside};
use super::{SchemaProblem, SchemaSet, compiled};
use crate::structured::{Analysis, Segment};

/// The two ends of a problem, as JSON pointers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    /// In the checked text.
    pub instance: String,
    /// The schema document, by the name it was loaded as, and the schema in
    /// it that is not followed. Empty where it is not known.
    pub document: String,
    pub schema: String,
}

/// A JSON pointer of steps.
pub fn pointer(steps: &[Segment]) -> String {
    let mut out = String::new();
    for step in steps {
        out.push('/');
        match step {
            Segment::Key(name) => out.push_str(&escaped(name)),
            Segment::Index(i) => out.push_str(&i.to_string()),
        }
    }
    out
}

pub(super) fn escaped(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// Where these schemas are (by their place in memory): the document, by the
/// name it was loaded as, and a JSON pointer.
pub(super) fn pointers(
    set: &SchemaSet,
    of: impl Iterator<Item = usize>,
) -> HashMap<usize, (String, String)> {
    let mut wanted: HashSet<usize> = of.collect();
    let mut out = HashMap::new();
    // One pointer for the way down; only what is asked for is copied.
    struct Level<'a> {
        next: Box<dyn Iterator<Item = (Step<'a>, &'a Value)> + 'a>,
        length: usize,
    }
    enum Step<'a> {
        Name(&'a str),
        Item(usize),
    }
    fn level(value: &Value, length: usize) -> Option<Level<'_>> {
        let next: Box<dyn Iterator<Item = _>> = match value {
            Value::Object(map) => Box::new(map.iter().map(|(k, v)| (Step::Name(k), v))),
            Value::Array(list) => {
                Box::new(list.iter().enumerate().map(|(i, v)| (Step::Item(i), v)))
            }
            _ => return None,
        };
        Some(Level { next, length })
    }
    for doc in std::iter::once(&set.main).chain(&set.others) {
        let mut at = String::new();
        let mut take = |value: &Value, at: &str| {
            let address = std::ptr::from_ref(value) as usize;
            if wanted.remove(&address) {
                out.insert(address, (doc.id.clone(), at.to_owned()));
            }
            !wanted.is_empty()
        };
        if !take(&doc.root, &at) {
            return out;
        }
        let mut stack: Vec<Level<'_>> = level(&doc.root, 0).into_iter().collect();
        while let Some(top) = stack.last_mut() {
            at.truncate(top.length);
            let Some((step, value)) = top.next.next() else {
                stack.pop();
                continue;
            };
            at.push('/');
            match step {
                Step::Name(name) => at.push_str(&escaped(name)),
                Step::Item(i) => at.push_str(&i.to_string()),
            }
            if !take(value, &at) {
                return out;
            }
            stack.extend(level(value, at.len()));
        }
    }
    out
}

/// Where each of `problems` comes from. They must be of a check of this
/// `analysis` with this `set`.
pub fn places(analysis: &Analysis, set: &SchemaSet, problems: &[SchemaProblem]) -> Vec<Place> {
    let found = pointers(set, problems.iter().map(|p| p.schema).filter(|s| *s != 0));
    problems
        .iter()
        .map(|p| {
            let (document, schema) = found.get(&p.schema).cloned().unwrap_or_default();
            let schema = match p.keyword {
                "" => schema,
                word => format!("{schema}/{word}"),
            };
            Place {
                instance: match analysis.nodes.len() > p.node {
                    true => pointer(&analysis.path_of(p.node)),
                    false => String::new(),
                },
                document,
                schema,
            }
        })
        .collect()
}

/// A schema that another one names and that is not in the set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// Its whole address, without `#` and what follows.
    pub address: String,
    /// As the reference says it, and the name of the document it is in.
    pub written: String,
    pub document: String,
}

/// Most schemas named that are not there.
const MAX_MISSING: usize = 256;

/// The documents that references of the set name and that are not in it.
pub fn missing(set: &SchemaSet) -> Vec<Missing> {
    let index = Index::new(set);
    let mut out: Vec<Missing> = Vec::new();
    for (resource, doc) in std::iter::once(&set.main).chain(&set.others).enumerate() {
        // The resources of the documents are not one after the other where
        // one has others in it.
        let resource = index.document(&doc.root).unwrap_or(resource);
        let mut stack = vec![super::At {
            resource,
            schema: &doc.root,
        }];
        while let Some(at) = stack.pop() {
            let Some(map) = at.schema.as_object() else {
                continue;
            };
            for key in ["$ref", "$dynamicRef"] {
                let Some(r) = index.get(at, key).and_then(Value::as_str) else {
                    continue;
                };
                let (base, _) = r.split_once('#').unwrap_or((r, ""));
                let whole = index.address(at, base);
                if base.is_empty()
                    || index.has(&whole)
                    || index.has(base)
                    || out.iter().any(|m| m.address == whole)
                {
                    continue;
                }
                out.push(Missing {
                    address: whole,
                    written: base.to_owned(),
                    document: doc.id.clone(),
                });
                if out.len() >= MAX_MISSING {
                    return out;
                }
            }
            let parts = inside(map).into_iter().rev();
            stack.extend(parts.map(|(_, _, s)| index.sub(at, s)));
        }
    }
    out
}

/// Most notes of one schema.
const MAX_NOTES: usize = 50;

/// What of these schemas no check looks at, in sentences: a value that is
/// accepted can still break these.
pub fn unchecked(set: &SchemaSet) -> Vec<String> {
    let index = Index::new(set);
    let mut out: Vec<String> = Vec::new();
    // Only what the main schema leads to.
    let mut stack = vec![super::At {
        resource: 0,
        schema: &set.main.root,
    }];
    let mut seen = HashSet::new();
    while let Some(at) = stack.pop() {
        if !seen.insert(std::ptr::from_ref(at.schema)) || out.len() >= MAX_NOTES {
            continue;
        }
        let Some(map) = at.schema.as_object() else {
            continue;
        };
        let mut note = |text: String| {
            if !out.contains(&text) {
                out.push(text);
            }
        };
        for key in REFERENCES {
            match index.target(at, key, &[at.resource]) {
                Some((_, Some(target))) => stack.push(target),
                Some((r, None)) => note(format!("The schema `{r}` is not here.")),
                None => {}
            }
        }
        if let Some(format) = map.get("format").and_then(Value::as_str) {
            note(format!("The format `{format}` is not checked."));
        }
        let names = map.get("patternProperties").and_then(Value::as_object);
        let patterns = (map.get("pattern").and_then(Value::as_str).into_iter())
            .chain(names.into_iter().flat_map(|n| n.keys().map(String::as_str)));
        for p in patterns.filter(|p| compiled(p).is_none()) {
            note(format!("The pattern `{p}` cannot be checked here."));
        }
        // Definitions only count where something leads to them.
        let used = |word: &str| !matches!(word, "$defs" | "definitions");
        let parts = inside(map).into_iter().filter(|(word, ..)| used(word));
        let parts: Vec<_> = parts
            .filter(|(word, ..)| index.get(at, word).is_some())
            .map(|(_, _, s)| index.sub(at, s))
            .collect();
        stack.extend(parts.into_iter().rev());
    }
    out
}
