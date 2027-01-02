//! An OpenAPI document as text that is worked on: which references it
//! holds, what is wrong with them, where a name is used and what a rename
//! changes.
//!
//! Examples, default values and words that begin with `x-` are data of
//! the person: a `$ref` in them is none, and nothing there is reported.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use ide_contracts::tree::{Node, Value};

use crate::read::version;
use crate::reference::{Library, Lost, Target, at, pointer, target};

/// The kinds of parts under `components`.
pub const COMPONENTS: [&str; 11] = [
    "schemas",
    "responses",
    "parameters",
    "examples",
    "requestBodies",
    "headers",
    "securitySchemes",
    "links",
    "callbacks",
    "pathItems",
    "mediaTypes",
];

const METHODS: [&str; 9] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace", "query",
];

/// Most mistakes that are told for one document.
pub const MAX_MISTAKES: usize = 500;

/// A reference in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The characters of the value, with its quotes.
    pub range: Range<usize>,
    /// As written.
    pub text: String,
    pub target: Result<Target, Lost>,
    /// The words before it, for what it has to name.
    pub within: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weight {
    Error,
    Warning,
    Info,
}

/// Something wrong in a document that its schema does not see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub range: Range<usize>,
    pub weight: Weight,
    /// Short and stable (`reference`, `operation-id`).
    pub code: &'static str,
    pub message: String,
}

/// A change of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub file: String,
    pub range: Range<usize>,
    pub text: String,
}

/// Whether the members of what stands under `key` have names of the
/// person instead of words of OpenAPI.
fn names_follow(key: &str) -> bool {
    COMPONENTS.contains(&key)
        || [
            "properties",
            "patternProperties",
            "$defs",
            "definitions",
            "dependentSchemas",
            "paths",
            "webhooks",
            "content",
            "encoding",
            "variables",
        ]
        .contains(&key)
}

fn is_data(key: &str) -> bool {
    ["example", "default", "enum", "const", "value", "dataValue"].contains(&key)
        || key.starts_with("x-")
}

/// Every object and list that is part of the description, with the steps
/// to it. `names` says that its members have names of the person.
fn walk<'a>(root: &'a Node, mut each: impl FnMut(&[String], &'a Node, bool)) {
    fn go<'a>(
        node: &'a Node,
        steps: &mut Vec<String>,
        names: bool,
        each: &mut impl FnMut(&[String], &'a Node, bool),
    ) {
        if steps.len() > 200 {
            return;
        }
        each(steps, node, names);
        match &node.value {
            Value::Map(members) => {
                for (key, member) in members {
                    if !names && is_data(key) {
                        continue;
                    }
                    // A list under `examples` holds values themselves.
                    if !names && key == "examples" && matches!(member.value, Value::List(_)) {
                        continue;
                    }
                    let follow = match names {
                        // A callback holds addresses with their own names.
                        true => steps.last().is_some_and(|s| s == "callbacks"),
                        false => names_follow(key),
                    };
                    steps.push(key.clone());
                    go(member, steps, follow, each);
                    steps.pop();
                }
            }
            Value::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    steps.push(i.to_string());
                    go(item, steps, false, each);
                    steps.pop();
                }
            }
            _ => {}
        }
    }
    go(root, &mut Vec::new(), false, &mut each);
}

/// A name that `mapping` and `security` use without writing the way to
/// it.
fn is_name(text: &str) -> bool {
    !text.is_empty() && (text.chars()).all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The references of a file, in the order of its text.
pub fn references(file: &str, root: &Node) -> Vec<Reference> {
    let mut out = Vec::new();
    let component = |kind: &str, name: &str| {
        let steps = ["components", kind, name].map(str::to_owned).to_vec();
        Ok(Target {
            file: file.to_owned(),
            steps,
        })
    };
    walk(root, |steps, node, names| {
        if names {
            return;
        }
        let mut add = |value: &Node, text: &str, target| {
            out.push(Reference {
                range: value.range.clone(),
                text: text.to_owned(),
                target,
                within: steps.to_vec(),
            });
        };
        for key in ["$ref", "operationRef"] {
            if let Some(value) = node.value.get(key)
                && let Some(text) = value.value.as_text()
            {
                add(value, text, target(file, text));
            }
        }
        if steps.last().is_some_and(|s| s == "discriminator")
            && let Some(mapping) = node.value.get("mapping")
        {
            for (_, value) in mapping.value.members() {
                let Some(text) = value.value.as_text() else {
                    continue;
                };
                let known = root
                    .value
                    .get("components")
                    .and_then(|c| c.value.get("schemas"));
                let known = known.is_some_and(|s| s.value.get(text).is_some());
                match is_name(text) && (known || !text.contains('.')) {
                    true => add(value, text, component("schemas", text)),
                    false => add(value, text, target(file, text)),
                }
            }
        }
    });
    out.sort_by_key(|r| r.range.start);
    out
}

/// The name that stands at a place: one of `components`, or the one that
/// a reference leads to. With the characters it stands in.
pub fn name_at(file: &str, root: &Node, offset: usize) -> Option<(Target, Range<usize>)> {
    let on = |r: &Range<usize>| r.start <= offset && offset <= r.end && r.end > r.start;
    for r in references(file, root) {
        if on(&r.range) {
            return Some((r.target.ok()?, r.range));
        }
    }
    let mut found = None;
    walk(root, |steps, node, names| {
        let keeps = match steps {
            [a, _] => a == "components",
            [.., last] => last == "$defs" || last == "definitions",
            [] => false,
        };
        if !names || !keeps || found.is_some() {
            return;
        }
        for (name, member) in node.value.members() {
            if on(&member.key) {
                let mut steps = steps.to_vec();
                steps.push(name.clone());
                let file = file.to_owned();
                found = Some((Target { file, steps }, member.key.clone()));
            }
        }
    });
    found.or_else(|| {
        // A scheme under `security` is named without the way to it.
        let mut found = None;
        each_sign_in(root, |name, key| {
            if on(key) {
                found = Some((scheme(file, name), key.clone()));
            }
        });
        found
    })
}

fn scheme(file: &str, name: &str) -> Target {
    Target {
        file: file.to_owned(),
        steps: ["components", "securitySchemes", name]
            .map(str::to_owned)
            .to_vec(),
    }
}

/// Every name of a way to sign in that is asked for.
fn each_sign_in(root: &Node, mut each: impl FnMut(&str, &Range<usize>)) {
    walk(root, |_, node, names| {
        if names {
            return;
        }
        let Some(security) = node.value.get("security") else {
            return;
        };
        for way in security.value.items() {
            for (name, scopes) in way.value.members() {
                each(name, &scopes.key);
            }
        }
    });
}

/// Where a name is used, in the files that are given.
pub fn uses(files: &[(String, std::sync::Arc<Node>)], of: &Target) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    for (file, root) in files {
        for r in references(file, root) {
            if r.target.as_ref() == Ok(of) {
                out.push((file.clone(), r.range));
            }
        }
        if of.file == *file && of.steps.get(1).is_some_and(|s| s == "securitySchemes") {
            each_sign_in(root, |name, key| {
                if scheme(file, name) == *of {
                    out.push((file.clone(), key.clone()));
                }
            });
        }
    }
    out
}

/// What changes when `of` gets a new name: its own place, every
/// reference to it and to what is in it. `text` gives the text of a file.
///
/// # Errors
///
/// Why it cannot be renamed.
pub fn rename(
    files: &[(String, std::sync::Arc<Node>)],
    of: &Target,
    new: &str,
    text: impl Fn(&str) -> Option<String>,
) -> Result<Vec<Edit>, String> {
    let Some((old, parents)) = of.steps.split_last() else {
        return Err("Only a named part can be renamed.".into());
    };
    let named = match parents {
        [a, kind] => a == "components" && COMPONENTS.contains(&kind.as_str()),
        [.., last] => last == "$defs" || last == "definitions",
        [] => false,
    };
    if !named {
        return Err("Only a named part of the document can be renamed.".into());
    }
    if !is_name(new) {
        return Err("A name has only letters, digits, `.`, `-` and `_`.".into());
    }
    let root = (files.iter().find(|(f, _)| *f == of.file))
        .map(|(_, r)| r)
        .ok_or("The file with the name cannot be read.")?;
    let parent = at(root, parents).ok_or("The name is not there any more.")?;
    let own = parent
        .value
        .get(old)
        .ok_or("The name is not there any more.")?;
    if old == new {
        return Ok(Vec::new());
    }
    if parent.value.get(new).is_some() {
        return Err(format!("There is a `{new}` already."));
    }
    let mut out = Vec::new();
    let mut change = |file: &str, range: &Range<usize>, steps_after: usize| -> Result<(), String> {
        let whole = text(file).ok_or_else(|| format!("{file} cannot be read."))?;
        let written: String = (whole.chars().skip(range.start))
            .take(range.end.saturating_sub(range.start))
            .collect();
        // The name is the step before the last `steps_after` ones, as it
        // is written: a name with escapes is not touched.
        let inner = written.trim_end_matches(['"', '\'']);
        let (mut end, mut left) = (inner.len(), steps_after);
        while left > 0 {
            end = inner[..end]
                .rfind('/')
                .ok_or("A reference is written in an unusual way.")?;
            left -= 1;
        }
        let start = end.checked_sub(old.len());
        let fits = start.is_some_and(|s| {
            inner.get(s..end) == Some(old.as_str())
                && !inner[..s].ends_with(|c: char| c.is_alphanumeric() || "._-%~\\".contains(c))
        });
        let (Some(start), true) = (start, fits) else {
            return Err(format!(
                "A place in {file} writes the name with escapes: rename it there by hand."
            ));
        };
        let before = inner[..start].chars().count();
        let from = range.start + before;
        out.push(Edit {
            file: file.to_owned(),
            range: from..from + old.chars().count(),
            text: new.to_owned(),
        });
        Ok(())
    };
    change(&of.file, &own.key, 0)?;
    for (file, root) in files {
        for r in references(file, root) {
            let Ok(t) = &r.target else { continue };
            if t.file == of.file && t.steps.starts_with(&of.steps) {
                change(file, &r.range, t.steps.len() - of.steps.len())?;
            }
        }
        if of.file == *file && parents.last().is_some_and(|k| k == "securitySchemes") {
            let mut keys = Vec::new();
            each_sign_in(root, |name, key| {
                if name == old {
                    keys.push(key.clone());
                }
            });
            for key in keys {
                change(file, &key, 0)?;
            }
        }
    }
    out.sort_by(|a, b| (&a.file, a.range.start).cmp(&(&b.file, b.range.start)));
    out.dedup();
    Ok(out)
}

/// What can be written as a reference at a place whose words before it
/// are `within`: those of `names` (kind and name of each part under
/// `components`) that fit there.
pub fn fitting<'a>(
    names: impl IntoIterator<Item = (&'a str, &'a str)>,
    within: &[String],
) -> Vec<String> {
    let kind = kind_of(within);
    (names.into_iter())
        .filter(|(k, _)| kind.is_none_or(|kind| kind == *k))
        .map(|(k, name)| pointer(&["components".into(), k.into(), name.into()]))
        .collect()
}

/// The kind of part that has to stand where these words lead.
fn kind_of(within: &[String]) -> Option<&'static str> {
    let last = within.last()?.as_str();
    let before = within.len().checked_sub(2).map(|i| within[i].as_str());
    let listed = |word: &str| before == Some(word);
    Some(match last {
        "schema"
        | "items"
        | "additionalProperties"
        | "not"
        | "itemSchema"
        | "contains"
        | "propertyNames"
        | "if"
        | "then"
        | "else"
        | "unevaluatedProperties"
        | "unevaluatedItems" => "schemas",
        "requestBody" => "requestBodies",
        _ if [
            "properties",
            "allOf",
            "anyOf",
            "oneOf",
            "schemas",
            "$defs",
            "prefixItems",
        ]
        .iter()
        .any(|w| listed(w)) =>
        {
            "schemas"
        }
        _ => COMPONENTS.into_iter().find(|k| listed(k))?,
    })
}

/// What a schema cannot see: references without an end, names that are
/// used twice, parameters that do not fit their path.
pub fn mistakes(file: &str, library: &mut Library<'_>) -> Vec<Mistake> {
    let Ok(root) = library.open(file) else {
        return Vec::new();
    };
    let root = &*root;
    let mut out = Vec::new();
    follow(file, root, library, &mut out);
    if version(root).is_some() {
        paths(file, root, library, &mut out);
        sign_in(root, &mut out);
        unused(file, root, &mut out);
    }
    out.sort_by_key(|m| (m.range.start, m.weight));
    out.truncate(MAX_MISTAKES);
    out
}

fn add(
    out: &mut Vec<Mistake>,
    range: &Range<usize>,
    weight: Weight,
    code: &'static str,
    message: String,
) {
    out.push(Mistake {
        range: range.clone(),
        weight,
        code,
        message,
    });
}

fn follow(file: &str, root: &Node, library: &mut Library<'_>, out: &mut Vec<Mistake>) {
    for r in references(file, root) {
        let lost = match &r.target {
            Ok(t) if t.file == file => match at(root, &t.steps) {
                Some(_) => None,
                None => Some(Lost::Nothing(t.clone())),
            },
            Ok(_) => library.follow(file, &r.text).err(),
            Err(lost) => Some(lost.clone()),
        };
        match lost {
            Some(lost @ Lost::Remote(_)) => {
                let message = format!("The reference is not checked: {lost}.");
                add(out, &r.range, Weight::Info, "remote-reference", message);
            }
            Some(Lost::Nothing(t)) if t.file == file => {
                let message = format!("`{}` is not in this document.", pointer(&t.steps));
                add(out, &r.range, Weight::Error, "reference", message);
            }
            Some(lost) => {
                let message = format!("The reference leads nowhere: {lost}.");
                add(out, &r.range, Weight::Error, "reference", message);
            }
            None => {
                let Ok(t) = &r.target else { continue };
                circle(t, &r, library, out);
                // A parameter where a schema has to be.
                if let ([a, kind, _], Some(wanted)) = (t.steps.as_slice(), kind_of(&r.within))
                    && a == "components"
                    && COMPONENTS.contains(&kind.as_str())
                    && kind != wanted
                    && r.text.contains('#')
                {
                    let message = format!("One of `{wanted}` belongs here, not one of `{kind}`.");
                    add(out, &r.range, Weight::Warning, "reference-kind", message);
                }
            }
        }
    }
}

/// References that only lead to references, and back.
fn circle(from: &Target, r: &Reference, library: &mut Library<'_>, out: &mut Vec<Mistake>) {
    let mut seen = vec![from.clone()];
    loop {
        let last = &seen[seen.len() - 1];
        let Ok(root) = library.open(&last.file) else {
            return;
        };
        let next = (at(&root, &last.steps))
            .and_then(crate::reference::of)
            .and_then(|text| target(&last.file, text).ok());
        let Some(next) = next else { return };
        if seen.contains(&next) {
            let message = "The reference leads in a circle and names nothing.".to_owned();
            return add(out, &r.range, Weight::Error, "circle", message);
        }
        if seen.len() > 64 {
            return;
        }
        seen.push(next);
    }
}

/// An object, or what its reference names.
fn whole(
    file: &str,
    node: &Node,
    library: &mut Library<'_>,
) -> Option<(String, std::sync::Arc<Node>, Target)> {
    let (mut file, mut text) = (file.to_owned(), crate::reference::of(node)?.to_owned());
    for _ in 0..32 {
        let (t, root) = library.follow(&file, &text).ok()?;
        let next = crate::reference::of(at(&root, &t.steps)?).map(str::to_owned);
        match next {
            None => return Some((t.file.clone(), root, t)),
            Some(next) => (file, text) = (t.file, next),
        }
    }
    None
}

/// Name, place and whether it is required, of each parameter of a list.
/// `false` when one cannot be read.
type Given = Vec<(String, String, bool, Range<usize>)>;

fn parameters(file: &str, of: &Node, library: &mut Library<'_>) -> (Given, bool) {
    let (mut given, mut all) = (Vec::new(), true);
    let Some(list) = of.value.get("parameters") else {
        return (given, all);
    };
    for item in list.value.items() {
        let found = whole(file, item, library);
        let node = match &found {
            Some((_, root, t)) => at(root, &t.steps),
            None if crate::reference::of(item).is_some() => None,
            None => Some(item),
        };
        let word = |key: &str| Some(node?.value.get(key)?.value.as_text()?.to_owned());
        match (word("name"), word("in")) {
            (Some(name), Some(within)) => {
                let required = node
                    .and_then(|n| n.value.get("required"))
                    .is_some_and(|r| r.value == Value::Bool(true));
                let range = match crate::reference::of(item) {
                    Some(_) => item.value.get("$ref").map(|n| n.range.clone()),
                    None => item.value.get("name").map(|n| n.range.clone()),
                };
                let range = range.unwrap_or_else(|| item.range.clone());
                given.push((name, within, required, range));
            }
            _ => all = false,
        }
    }
    (given, all)
}

fn paths(file: &str, root: &Node, library: &mut Library<'_>, out: &mut Vec<Mistake>) {
    let Some(paths) = root.value.get("paths") else {
        return;
    };
    let mut shapes: BTreeMap<String, &str> = BTreeMap::new();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for (path, item) in paths.value.members() {
        if path.starts_with("x-") {
            continue;
        }
        if let Some(first) = shapes.insert(crate::compare::shape(path), path)
            && first != path
        {
            let message = format!(
                "It is the same path as `{first}`: only the names of the parameters differ."
            );
            add(out, &item.key, Weight::Error, "same-path", message);
        }
        let asked: Vec<&str> = (path.split('{').skip(1))
            .filter_map(|s| s.split_once('}'))
            .map(|(name, _)| name)
            .collect();
        for (i, name) in asked.iter().enumerate() {
            if asked[..i].contains(name) {
                let message = format!("`{{{name}}}` stands twice in the path.");
                add(out, &item.key, Weight::Error, "path-parameter", message);
            }
        }
        // An item from another place has its parameters there.
        let elsewhere = item.value.get("$ref").is_some();
        let (shared, all_shared) = parameters(file, item, library);
        twice(&shared, out);
        for (method, operation) in item.value.members() {
            if !METHODS.contains(&method.as_str()) {
                continue;
            }
            if let Some(id) = operation.value.get("operationId")
                && let Some(text) = id.value.as_text()
            {
                let name = format!("{} {path}", method.to_ascii_uppercase());
                if let Some(first) = ids.insert(text.to_owned(), name) {
                    let message = format!("`{text}` is the `operationId` of {first} already.");
                    add(out, &id.range, Weight::Error, "operation-id", message);
                }
            }
            let (own, all_own) = parameters(file, operation, library);
            twice(&own, out);
            let given: BTreeSet<&str> = (shared.iter().chain(&own))
                .filter(|(_, within, ..)| within == "path")
                .map(|(name, ..)| name.as_str())
                .collect();
            if all_shared && all_own && !elsewhere {
                for name in asked.iter().collect::<BTreeSet<_>>() {
                    if !given.contains(name) {
                        let message = format!(
                            "The path has `{{{name}}}`, and no path parameter of this name is described."
                        );
                        add(
                            out,
                            &operation.key,
                            Weight::Error,
                            "path-parameter",
                            message,
                        );
                    }
                }
            }
            for (name, within, required, range) in &own {
                path_parameter(path, &asked, (name, within, *required, range), out);
            }
        }
        for (name, within, required, range) in &shared {
            path_parameter(path, &asked, (name, within, *required, range), out);
        }
    }
    // Links name operations by their id.
    walk(root, |steps, node, names| {
        let link = steps.len() >= 2 && steps[steps.len() - 2] == "links";
        if names || !link {
            return;
        }
        if let Some(id) = node.value.get("operationId")
            && let Some(text) = id.value.as_text()
            && !ids.contains_key(text)
        {
            let message = format!("No operation here has the `operationId` `{text}`.");
            add(out, &id.range, Weight::Warning, "link", message);
        }
    });
}

fn path_parameter(
    path: &str,
    asked: &[&str],
    (name, within, required, range): (&str, &str, bool, &Range<usize>),
    out: &mut Vec<Mistake>,
) {
    if within != "path" {
        return;
    }
    if !asked.contains(&name) {
        let message = format!("`{path}` has no `{{{name}}}`.");
        add(out, range, Weight::Error, "path-parameter", message);
    } else if !required {
        let message = format!("A path parameter is always there: `{name}` needs `required: true`.");
        add(out, range, Weight::Error, "path-parameter", message);
    }
}

fn twice(given: &Given, out: &mut Vec<Mistake>) {
    for (i, (name, within, _, range)) in given.iter().enumerate() {
        let same = |(n, w, ..): &(String, String, bool, Range<usize>)| {
            w == within
                && match within.as_str() {
                    "header" => n.eq_ignore_ascii_case(name),
                    _ => n == name,
                }
        };
        if given[..i].iter().any(same) {
            let message = format!("The {within} parameter `{name}` is described twice.");
            add(out, range, Weight::Error, "same-parameter", message);
        }
    }
}

fn sign_in(root: &Node, out: &mut Vec<Mistake>) {
    let schemes = (root.value.get("components")).and_then(|c| c.value.get("securitySchemes"));
    // 3.2 takes an address here too.
    let addresses = version(root).is_some_and(|v| v.starts_with("3.2"));
    let mut found = Vec::new();
    each_sign_in(root, |name, key| {
        let known = schemes.is_some_and(|s| s.value.get(name).is_some());
        if !known && !(addresses && !is_name(name)) {
            let message = format!("`{name}` is not one of `components/securitySchemes`.");
            add(&mut found, key, Weight::Error, "sign-in", message);
        }
    });
    out.append(&mut found);
}

/// Schemas and other parts that nothing here names. Another file may.
fn unused(file: &str, root: &Node, out: &mut Vec<Mistake>) {
    let Some(components) = root.value.get("components") else {
        return;
    };
    let has = |key: &str| {
        root.value
            .get(key)
            .is_some_and(|n| !n.value.members().is_empty())
    };
    if !has("paths") && !has("webhooks") {
        // A collection for others.
        return;
    }
    let mut used: BTreeSet<Vec<String>> = BTreeSet::new();
    for r in references(file, root) {
        if let Ok(t) = r.target
            && t.file == file
        {
            // What names itself is not used by that.
            if !r.within.starts_with(&t.steps) {
                used.insert(t.steps.into_iter().take(3).collect());
            }
        }
    }
    for (kind, named) in components.value.members() {
        if kind == "securitySchemes" || !COMPONENTS.contains(&kind.as_str()) {
            continue;
        }
        for (name, part) in named.value.members() {
            let steps = vec!["components".to_owned(), kind.clone(), name.clone()];
            if !used.contains(&steps) {
                let message = format!("Nothing in this document uses `{name}`.");
                add(out, &part.key, Weight::Info, "unused", message);
            }
        }
    }
}
