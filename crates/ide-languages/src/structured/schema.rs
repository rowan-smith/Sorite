//! JSON Schema over the structured model: validation, completion and
//! hover for JSON, YAML and TOML alike.
//!
//! Supported keywords (drafts 4 to 2020-12, the parts real configuration
//! schemas use): `type`, `enum`, `const`, `properties`,
//! `patternProperties`, `additionalProperties`, `required`,
//! `propertyNames`, `minProperties`/`maxProperties`, `items` (schema or
//! tuple), `prefixItems`, `additionalItems`, `minItems`/`maxItems`,
//! `uniqueItems`, `contains`, numeric bounds (`minimum`, `maximum`,
//! exclusive forms, `multipleOf`), `minLength`/`maxLength`, `pattern`,
//! `allOf`/`anyOf`/`oneOf`/`not`, `if`/`then`/`else`, `dependencies`/
//! `dependentRequired`/`dependentSchemas`, `unevaluatedProperties`,
//! `unevaluatedItems`, `deprecated`, `$ref` (local pointers, `$defs`
//! and `definitions`, `$id`-relative references to other loaded schemas)
//! and `$dynamicRef` with `$dynamicAnchor`.
//! Keywords not listed (`format`, …) are accepted without checks, never
//! guessed. A reference to a schema that
//! is not loaded accepts anything.
//!
//! Bounds: reference chains, steps (each keyword check), problems and
//! wall time are limited; when a bound is hit, validation stops and says so.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Analysis, Kind, Segment, Severity};

/// One loaded schema document.
#[derive(Debug, Clone)]
pub struct SchemaDoc {
    /// Absolute id (`$id`, or the URL / bundled id it was loaded as).
    pub id: String,
    pub root: Arc<Value>,
}

/// The schema of a document with every other schema its references may
/// need (bundled companions or downloaded ones).
#[derive(Debug, Clone)]
pub struct SchemaSet {
    pub main: SchemaDoc,
    pub others: Vec<SchemaDoc>,
}

impl SchemaSet {
    pub fn single(id: &str, root: Value) -> Self {
        Self {
            main: SchemaDoc {
                id: id.to_owned(),
                root: Arc::new(root),
            },
            others: Vec::new(),
        }
    }

    fn doc(&self, id: &str) -> Option<&SchemaDoc> {
        let id = id.trim_end_matches('#');
        std::iter::once(&self.main)
            .chain(&self.others)
            .find(|d| d.id.trim_end_matches('#') == id || doc_id(&d.root).is_some_and(|i| i == id))
    }
}

fn doc_id(root: &Value) -> Option<&str> {
    root.get("$id")
        .or_else(|| root.get("id"))
        .and_then(Value::as_str)
        .map(|s| s.trim_end_matches('#'))
}

/// Bounds of one validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaLimits {
    pub max_steps: usize,
    pub max_ref_depth: usize,
    pub max_problems: usize,
    pub max_time: Duration,
}

impl Default for SchemaLimits {
    fn default() -> Self {
        Self {
            max_steps: 500_000,
            max_ref_depth: 64,
            max_problems: 200,
            max_time: Duration::from_millis(250),
        }
    }
}

/// A schema problem (kept apart from syntax problems).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaProblem {
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
    /// `schema` or `deprecated`; `schema-incomplete` when a bound stopped
    /// validation.
    pub code: &'static str,
}

/// Deepest recursion of one validation (data nesting plus schema steps);
/// the analysis worker runs with a stack sized for it.
const MAX_RECURSION: usize = 1024;

/// A schema location: the document it belongs to and the value.
#[derive(Clone, Copy)]
struct At<'a> {
    doc: &'a SchemaDoc,
    schema: &'a Value,
}

/// The members or items of one value that a schema looked at, by node.
type Looked = Vec<usize>;

struct Validator<'a> {
    set: &'a SchemaSet,
    analysis: &'a Analysis,
    limits: SchemaLimits,
    steps: usize,
    deadline: Instant,
    stopped: bool,
    /// Current recursion depth (data and references together).
    active: usize,
    regexes: HashMap<String, Option<regex::Regex>>,
    /// The documents whose schemas led here, outermost first: where a
    /// `$dynamicRef` looks.
    scope: Vec<&'a SchemaDoc>,
    /// Dynamic anchors found, by document and name.
    anchors: HashMap<(*const SchemaDoc, String), Option<&'a Value>>,
    /// Some schema has an `unevaluated…` keyword, so every branch that
    /// matches counts, not only the first.
    collects: bool,
}

/// Validate every document of `analysis` against the set's main schema.
pub fn validate(analysis: &Analysis, set: &SchemaSet, limits: SchemaLimits) -> Vec<SchemaProblem> {
    let mut v = Validator {
        set,
        analysis,
        limits,
        steps: 0,
        deadline: Instant::now() + limits.max_time,
        stopped: false,
        active: 0,
        regexes: HashMap::new(),
        scope: Vec::new(),
        anchors: HashMap::new(),
        collects: std::iter::once(&set.main)
            .chain(&set.others)
            .any(|d| has_unevaluated(&d.root)),
    };
    let mut out = Vec::new();
    let root = At {
        doc: &set.main,
        schema: &set.main.root,
    };
    for &doc in &analysis.documents {
        v.node(doc, root, 0, &mut out);
    }
    if v.stopped {
        let at = analysis.documents.first().map_or(0..0, |&d| {
            let r = &analysis.nodes[d].range;
            r.start..r.start
        });
        out.push(SchemaProblem {
            range: at,
            severity: Severity::Info,
            message: "Schema checks stopped early (the file or schema is too large)".into(),
            code: "schema-incomplete",
        });
    }
    out.truncate(limits.max_problems + 1);
    out
}

impl<'a> Validator<'a> {
    fn tick(&mut self) -> bool {
        self.steps += 1;
        if self.steps > self.limits.max_steps
            || (self.steps.is_multiple_of(1024) && Instant::now() > self.deadline)
        {
            self.stopped = true;
        }
        !self.stopped
    }

    fn problem(&self, out: &mut Vec<SchemaProblem>, range: Range<usize>, message: String) {
        if out.len() < self.limits.max_problems {
            out.push(SchemaProblem {
                range,
                severity: Severity::Warning,
                message,
                code: "schema",
            });
        }
    }

    /// The range to underline for a node: its key when it has one.
    fn place(&self, node: usize) -> Range<usize> {
        let n = &self.analysis.nodes[node];
        match &n.key {
            _ if !n.kind.is_container() && !n.range.is_empty() => n.range.clone(),
            Some(k) if !k.range.is_empty() => k.range.clone(),
            _ => n.range.start..(n.range.start + 1).min(n.range.end.max(n.range.start + 1)),
        }
    }

    /// The key of a member, else its value.
    fn place_key(&self, node: usize) -> Range<usize> {
        match &self.analysis.nodes[node].key {
            Some(k) if !k.range.is_empty() => k.range.clone(),
            _ => self.place(node),
        }
    }

    /// Check `node` against `at`. `depth` counts schema steps (references
    /// and combinators) taken without moving into the data; it restarts
    /// for each child value.
    fn node(
        &mut self,
        node: usize,
        at: At<'a>,
        depth: usize,
        out: &mut Vec<SchemaProblem>,
    ) -> Looked {
        if !self.tick() {
            return Looked::new();
        }
        if self.active >= MAX_RECURSION {
            self.stopped = true;
            return Looked::new();
        }
        self.active += 1;
        let enters = !self.scope.last().is_some_and(|d| std::ptr::eq(*d, at.doc));
        if enters {
            self.scope.push(at.doc);
        }
        let looked = self.node_inner(node, at, depth, out);
        if enters {
            self.scope.pop();
        }
        self.active -= 1;
        looked
    }

    fn node_inner(
        &mut self,
        node: usize,
        at: At<'a>,
        depth: usize,
        out: &mut Vec<SchemaProblem>,
    ) -> Looked {
        let mut looked = Looked::new();
        let node = self.analysis.resolve(node);
        let schema = at.schema;
        match schema {
            Value::Bool(false) => {
                self.problem(out, self.place(node), "No value is allowed here".into());
                return looked;
            }
            Value::Object(_) => {}
            _ => return looked,
        }
        for key in ["$ref", "$dynamicRef"] {
            let Some(r) = schema.get(key).and_then(Value::as_str) else {
                continue;
            };
            if depth >= self.limits.max_ref_depth {
                self.stopped = true;
                return looked;
            }
            let target = match key {
                "$ref" => self.reference(at.doc, r),
                _ => self.dynamic_reference(at.doc, r),
            };
            if let Some(target) = target {
                looked.extend(self.node(node, target, depth + 1, out));
            }
            // Draft 2019+ allows siblings of $ref; older drafts ignore
            // them, and real schemas rarely depend on either.
        }
        let n = &self.analysis.nodes[node];
        let kind = n.kind;
        if kind == Kind::Alias {
            return looked; // unresolved alias: nothing to check
        }
        // type
        if let Some(t) = schema.get("type") {
            let ok = match t {
                Value::String(s) => type_matches(kind, s),
                Value::Array(list) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|s| type_matches(kind, s)),
                _ => true,
            };
            if !ok {
                let wanted = match t {
                    Value::String(s) => s.clone(),
                    Value::Array(list) => list
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" or "),
                    _ => String::new(),
                };
                self.problem(
                    out,
                    self.place(node),
                    format!(
                        "Expected {}, found {}",
                        article(&wanted),
                        article(kind.schema_type())
                    ),
                );
                return looked;
            }
        }
        if let Some(Value::Array(values)) = schema.get("enum")
            && !values.iter().any(|e| self.equals(node, e))
        {
            let shown: Vec<String> = values.iter().take(8).map(short).collect();
            let more = if values.len() > 8 { ", …" } else { "" };
            self.problem(
                out,
                self.place(node),
                format!(
                    "Value is not accepted. Valid values: {}{more}",
                    shown.join(", ")
                ),
            );
        }
        if let Some(c) = schema.get("const")
            && !self.equals(node, c)
        {
            self.problem(out, self.place(node), format!("Value must be {}", short(c)));
        }
        if schema.get("deprecated") == Some(&Value::Bool(true))
            && out.len() < self.limits.max_problems
        {
            let message = schema
                .get("deprecationMessage")
                .and_then(Value::as_str)
                .map_or_else(|| "This is deprecated".to_owned(), str::to_owned);
            out.push(SchemaProblem {
                range: self.place_key(node),
                severity: Severity::Info,
                message,
                code: "deprecated",
            });
        }
        match kind {
            Kind::Object => looked.extend(self.object(node, at, depth, out)),
            Kind::Array => looked.extend(self.array(node, at, depth, out)),
            Kind::String | Kind::DateTime => self.string(node, schema, out),
            Kind::Integer | Kind::Float => self.number(node, schema, out),
            _ => {}
        }
        // Combinators.
        if let Some(Value::Array(all)) = schema.get("allOf") {
            for s in all {
                let more = self.node(
                    node,
                    At {
                        doc: at.doc,
                        schema: s,
                    },
                    depth + 1,
                    out,
                );
                looked.extend(more);
            }
        }
        for (key, exactly_one) in [("anyOf", false), ("oneOf", true)] {
            if let Some(Value::Array(branches)) = schema.get(key) {
                looked.extend(self.branches(node, at, branches, exactly_one, depth, out));
            }
        }
        if let Some(not) = schema.get("not") {
            let mut sub = Vec::new();
            self.node(
                node,
                At {
                    doc: at.doc,
                    schema: not,
                },
                depth + 1,
                &mut sub,
            );
            if sub.iter().all(|p| p.code != "schema") && !self.stopped {
                self.problem(
                    out,
                    self.place(node),
                    "Value matches a schema it must not match".into(),
                );
            }
        }
        if let Some(cond) = schema.get("if") {
            let mut sub = Vec::new();
            let more = self.node(
                node,
                At {
                    doc: at.doc,
                    schema: cond,
                },
                depth + 1,
                &mut sub,
            );
            let branch = if sub.iter().any(|p| p.code == "schema") {
                "else"
            } else {
                looked.extend(more);
                "then"
            };
            if let Some(s) = schema.get(branch) {
                let more = self.node(
                    node,
                    At {
                        doc: at.doc,
                        schema: s,
                    },
                    depth + 1,
                    out,
                );
                looked.extend(more);
            }
        }
        if self.collects {
            self.unevaluated(node, at, &mut looked, out);
        }
        looked
    }

    /// `unevaluatedProperties` and `unevaluatedItems`: what no keyword of
    /// this schema, nor of the schemas it applies to the same value, has
    /// looked at.
    fn unevaluated(
        &mut self,
        node: usize,
        at: At<'a>,
        looked: &mut Looked,
        out: &mut Vec<SchemaProblem>,
    ) {
        let n = &self.analysis.nodes[node];
        let key = match n.kind {
            Kind::Object => "unevaluatedProperties",
            Kind::Array => "unevaluatedItems",
            _ => return,
        };
        let Some(rest) = at.schema.get(key) else {
            return;
        };
        let known: std::collections::HashSet<usize> = looked.iter().copied().collect();
        let left: Vec<usize> = n
            .children
            .iter()
            .copied()
            .filter(|c| !known.contains(c))
            .collect();
        for child in left {
            // Stopped early: what was left out was perhaps looked at.
            if self.stopped {
                return;
            }
            looked.push(child);
            let name = self.analysis.nodes[child].key.as_ref();
            match (rest, name) {
                (_, Some(k)) if k.name == "<<" => {}
                (Value::Bool(false), Some(k)) => {
                    let all = expand(self.set, vec![Scoped::new(at, &self.scope)]);
                    let names: Vec<&str> = (all.iter())
                        .filter_map(|s| s.at.schema.get("properties")?.as_object())
                        .flat_map(|p| p.keys().map(String::as_str))
                        .collect();
                    let message = not_allowed(&k.name, &names);
                    self.problem(out, k.range.clone(), message);
                }
                (Value::Bool(false), None) => {
                    self.problem(out, self.place(child), "No more items are allowed".into());
                }
                _ => {
                    self.node(
                        child,
                        At {
                            doc: at.doc,
                            schema: rest,
                        },
                        0,
                        out,
                    );
                }
            }
        }
    }

    fn branches(
        &mut self,
        node: usize,
        at: At<'a>,
        branches: &'a [Value],
        exactly_one: bool,
        depth: usize,
        out: &mut Vec<SchemaProblem>,
    ) -> Looked {
        let mut looked = Looked::new();
        let mut best: Option<(Vec<SchemaProblem>, Looked)> = None;
        let mut matched = 0;
        for b in branches {
            let mut sub = Vec::new();
            let seen = self.node(
                node,
                At {
                    doc: at.doc,
                    schema: b,
                },
                depth + 1,
                &mut sub,
            );
            if self.stopped {
                return looked;
            }
            let errors = sub.iter().filter(|p| p.code == "schema").count();
            if errors == 0 {
                matched += 1;
                // Deprecation notes of the matching branch still apply.
                if matched == 1 {
                    out.extend(sub.into_iter().filter(|p| p.code == "deprecated"));
                }
                looked.extend(seen);
                if !exactly_one && !self.collects {
                    return looked;
                }
            } else if best
                .as_ref()
                .is_none_or(|(b, _)| errors < b.iter().filter(|p| p.code == "schema").count())
            {
                best = Some((sub, seen));
            }
        }
        if matched == 0 {
            // Report the closest branch's problems.
            if let Some((best, seen)) = best {
                looked = seen;
                for p in best {
                    if out.len() < self.limits.max_problems {
                        out.push(p);
                    }
                }
            }
        } else if exactly_one && matched > 1 {
            self.problem(
                out,
                self.place(node),
                "Value matches more than one of the allowed shapes".into(),
            );
        }
        looked
    }

    fn object(
        &mut self,
        node: usize,
        at: At<'a>,
        depth: usize,
        out: &mut Vec<SchemaProblem>,
    ) -> Looked {
        let mut looked = Looked::new();
        let schema = at.schema;
        let children = self.analysis.nodes[node].children.clone();
        let props = schema.get("properties").and_then(Value::as_object);
        let patterns = schema.get("patternProperties").and_then(Value::as_object);
        let additional = schema.get("additionalProperties");
        for &child in &children {
            if self.stopped {
                return looked;
            }
            let Some(key) = self.analysis.nodes[child].key.clone() else {
                continue;
            };
            if key.name == "<<" {
                continue; // YAML merge key: not a member
            }
            if let Some(names) = schema.get("propertyNames") {
                let names = At {
                    doc: at.doc,
                    schema: names,
                };
                if let Some(why) = self.name_refused(&key.name, names, 0) {
                    self.problem(out, key.range.clone(), why);
                }
            }
            let mut matched = false;
            if let Some(s) = props.and_then(|p| p.get(&key.name)) {
                matched = true;
                self.node(
                    child,
                    At {
                        doc: at.doc,
                        schema: s,
                    },
                    0,
                    out,
                );
            }
            if let Some(patterns) = patterns {
                for (pattern, s) in patterns {
                    if self.regex(pattern).is_some_and(|r| r.is_match(&key.name)) {
                        matched = true;
                        self.node(
                            child,
                            At {
                                doc: at.doc,
                                schema: s,
                            },
                            0,
                            out,
                        );
                    }
                }
            }
            if matched || additional.is_some() {
                looked.push(child);
            }
            if !matched {
                match additional {
                    Some(Value::Bool(false)) => {
                        let names: Vec<&str> = props
                            .into_iter()
                            .flat_map(|p| p.keys().map(String::as_str))
                            .collect();
                        let message = not_allowed(&key.name, &names);
                        self.problem(out, key.range.clone(), message);
                    }
                    Some(s @ Value::Object(_)) => {
                        self.node(
                            child,
                            At {
                                doc: at.doc,
                                schema: s,
                            },
                            0,
                            out,
                        );
                    }
                    _ => {}
                }
            }
        }
        let has = |name: &str| {
            children.iter().any(|&c| {
                self.analysis.nodes[c]
                    .key
                    .as_ref()
                    .is_some_and(|k| k.name == name)
            })
        };
        if let Some(Value::Array(required)) = schema.get("required") {
            let missing: Vec<&str> = required
                .iter()
                .filter_map(Value::as_str)
                .filter(|r| !has(r))
                .collect();
            if !missing.is_empty() {
                let list = missing
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let noun = if missing.len() == 1 {
                    "property"
                } else {
                    "properties"
                };
                self.problem(
                    out,
                    self.place(node),
                    format!("Missing required {noun}: {list}"),
                );
            }
        }
        let deps = schema
            .get("dependentRequired")
            .or_else(|| schema.get("dependencies"));
        if let Some(Value::Object(deps)) = deps {
            for (name, needs) in deps {
                if !has(name) {
                    continue;
                }
                match needs {
                    Value::Array(list) => {
                        for need in list.iter().filter_map(Value::as_str) {
                            if !has(need) {
                                self.problem(
                                    out,
                                    self.place(node),
                                    format!("`{name}` requires `{need}`"),
                                );
                            }
                        }
                    }
                    s @ Value::Object(_) => {
                        let more = self.node(
                            node,
                            At {
                                doc: at.doc,
                                schema: s,
                            },
                            depth + 1,
                            out,
                        );
                        looked.extend(more);
                    }
                    _ => {}
                }
            }
        }
        if let Some(Value::Object(deps)) = schema.get("dependentSchemas") {
            for (name, s) in deps {
                if has(name) {
                    let more = self.node(
                        node,
                        At {
                            doc: at.doc,
                            schema: s,
                        },
                        depth + 1,
                        out,
                    );
                    looked.extend(more);
                }
            }
        }
        let count = children.len() as u64;
        if let Some(min) = schema.get("minProperties").and_then(Value::as_u64)
            && count < min
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at least {min} properties"),
            );
        }
        if let Some(max) = schema.get("maxProperties").and_then(Value::as_u64)
            && count > max
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at most {max} properties"),
            );
        }
        looked
    }

    /// Why a schema of `propertyNames` refuses a name: a name is text, so
    /// only what can be said of text counts.
    fn name_refused(&mut self, name: &str, at: At<'a>, depth: usize) -> Option<String> {
        let s = at.schema;
        let no = || Some(format!("Property name `{name}` is not allowed"));
        if s == &Value::Bool(false) {
            return no();
        }
        if depth > 16 || !self.tick() {
            return None;
        }
        if let Some(p) = s.get("pattern").and_then(Value::as_str)
            && self.regex(p).is_some_and(|r| !r.is_match(name))
        {
            return Some(format!("Property name `{name}` does not match `{p}`"));
        }
        let length = name.chars().count() as u64;
        let limit = |key: &str| s.get(key).and_then(Value::as_u64);
        let is = |v: &Value| v.as_str() == Some(name);
        if s.get("enum")
            .and_then(Value::as_array)
            .is_some_and(|values| !values.iter().any(is))
            || s.get("const").is_some_and(|v| !is(v))
            || limit("minLength").is_some_and(|l| length < l)
            || limit("maxLength").is_some_and(|l| length > l)
        {
            return no();
        }
        let sub = |schema| At {
            doc: at.doc,
            schema,
        };
        if let Some(not) = s.get("not")
            && self.name_refused(name, sub(not), depth + 1).is_none()
        {
            return no();
        }
        if let Some(target) =
            (s.get("$ref").and_then(Value::as_str)).and_then(|r| self.reference(at.doc, r))
            && let Some(why) = self.name_refused(name, target, depth + 1)
        {
            return Some(why);
        }
        if let Some(Value::Array(all)) = s.get("allOf") {
            let why = (all.iter()).find_map(|s| self.name_refused(name, sub(s), depth + 1));
            if why.is_some() {
                return why;
            }
        }
        if let Some(Value::Array(any)) = s.get("anyOf") {
            let mut why = None;
            for s in any {
                why = self.name_refused(name, sub(s), depth + 1);
                if why.is_none() {
                    break;
                }
            }
            return why;
        }
        None
    }

    fn array(
        &mut self,
        node: usize,
        at: At<'a>,
        _depth: usize,
        out: &mut Vec<SchemaProblem>,
    ) -> Looked {
        let mut looked = Looked::new();
        let schema = at.schema;
        let children = self.analysis.nodes[node].children.clone();
        let tuple = schema
            .get("prefixItems")
            .and_then(Value::as_array)
            .or_else(|| schema.get("items").and_then(Value::as_array));
        let rest = if schema.get("prefixItems").is_some() {
            schema.get("items")
        } else if tuple.is_some() {
            schema.get("additionalItems")
        } else {
            schema.get("items")
        };
        for (i, &child) in children.iter().enumerate() {
            if self.stopped {
                return looked;
            }
            let item = tuple.and_then(|t| t.get(i)).or(rest);
            if item.is_some() {
                looked.push(child);
            }
            match item {
                Some(Value::Bool(false)) => {
                    self.problem(out, self.place(child), "No more items are allowed".into());
                }
                Some(s) => {
                    self.node(
                        child,
                        At {
                            doc: at.doc,
                            schema: s,
                        },
                        0,
                        out,
                    );
                }
                None => {}
            }
        }
        let len = children.len() as u64;
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
            && len < min
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at least {min} items"),
            );
        }
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
            && len > max
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at most {max} items"),
            );
        }
        if schema.get("uniqueItems") == Some(&Value::Bool(true)) {
            let mut seen = std::collections::HashSet::new();
            for &child in &children {
                let n = &self.analysis.nodes[child];
                if n.kind.is_container() {
                    continue;
                }
                if !seen.insert((n.kind.schema_type(), n.value.clone())) {
                    self.problem(out, self.place(child), "Items must be unique".into());
                }
            }
        }
        if let Some(contains) = schema.get("contains") {
            let least = schema.get("minContains").and_then(Value::as_u64);
            let most = schema.get("maxContains").and_then(Value::as_u64);
            let mut matches = 0;
            for &child in &children {
                let mut sub = Vec::new();
                self.node(
                    child,
                    At {
                        doc: at.doc,
                        schema: contains,
                    },
                    0,
                    &mut sub,
                );
                if sub.iter().all(|p| p.code != "schema") {
                    looked.push(child);
                    matches += 1;
                    if !self.collects && most.is_none() && least.is_none_or(|l| matches >= l) {
                        break;
                    }
                }
            }
            if let Some(most) = most
                && matches > most
                && !self.stopped
            {
                let message = format!("Expected at most {most} items of one kind, found {matches}");
                self.problem(out, self.place(node), message);
            }
            if matches < least.unwrap_or(1) && !self.stopped {
                self.problem(
                    out,
                    self.place(node),
                    "No item matches what the array must contain".into(),
                );
            }
        }
        looked
    }

    fn string(&mut self, node: usize, schema: &Value, out: &mut Vec<SchemaProblem>) {
        let Some(text) = self.analysis.nodes[node].value.clone() else {
            return;
        };
        let len = text.chars().count() as u64;
        if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
            && len < min
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at least {min} characters"),
            );
        }
        if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
            && len > max
        {
            self.problem(
                out,
                self.place(node),
                format!("Expected at most {max} characters"),
            );
        }
        if let Some(p) = schema.get("pattern").and_then(Value::as_str)
            && self.regex(p).is_some_and(|r| !r.is_match(&text))
        {
            let message = schema
                .get("patternErrorMessage")
                .and_then(Value::as_str)
                .map_or_else(
                    || format!("Value does not match the pattern `{p}`"),
                    str::to_owned,
                );
            self.problem(out, self.place(node), message);
        }
    }

    fn number(&mut self, node: usize, schema: &Value, out: &mut Vec<SchemaProblem>) {
        let Some(x) = self.analysis.nodes[node]
            .value
            .as_deref()
            .and_then(parse_number)
        else {
            return;
        };
        let get = |k: &str| schema.get(k).and_then(Value::as_f64);
        let draft4_exclusive = |k: &str| schema.get(k) == Some(&Value::Bool(true));
        if let Some(min) = get("minimum") {
            let bad = if draft4_exclusive("exclusiveMinimum") {
                x <= min
            } else {
                x < min
            };
            if bad {
                self.problem(
                    out,
                    self.place(node),
                    format!("Value is below the minimum of {min}"),
                );
            }
        }
        if let Some(max) = get("maximum") {
            let bad = if draft4_exclusive("exclusiveMaximum") {
                x >= max
            } else {
                x > max
            };
            if bad {
                self.problem(
                    out,
                    self.place(node),
                    format!("Value is above the maximum of {max}"),
                );
            }
        }
        if let Some(min) = get("exclusiveMinimum")
            && x <= min
        {
            self.problem(
                out,
                self.place(node),
                format!("Value must be greater than {min}"),
            );
        }
        if let Some(max) = get("exclusiveMaximum")
            && x >= max
        {
            self.problem(
                out,
                self.place(node),
                format!("Value must be less than {max}"),
            );
        }
        if let Some(m) = get("multipleOf")
            && m > 0.0
            && ((x / m) - (x / m).round()).abs() > 1e-9
        {
            self.problem(
                out,
                self.place(node),
                format!("Value must be a multiple of {m}"),
            );
        }
    }

    fn equals(&self, node: usize, value: &Value) -> bool {
        let n = &self.analysis.nodes[self.analysis.resolve(node)];
        let text = n.value.as_deref().unwrap_or("");
        match (n.kind, value) {
            (Kind::Array, Value::Array(items)) => {
                n.children.len() == items.len()
                    && (n.children.iter().zip(items)).all(|(&c, v)| self.equals(c, v))
            }
            (Kind::Object, Value::Object(map)) => {
                n.children.len() == map.len()
                    && n.children.iter().all(|&c| {
                        let key = self.analysis.nodes[c].key.as_ref();
                        key.and_then(|k| map.get(&k.name))
                            .is_some_and(|v| self.equals(c, v))
                    })
            }
            (Kind::String | Kind::DateTime, Value::String(s)) => s == text,
            (Kind::Bool, Value::Bool(b)) => matches!(
                (text, b),
                ("true" | "True" | "TRUE", true) | ("false" | "False" | "FALSE", false)
            ),
            (Kind::Null, Value::Null) => true,
            (Kind::Integer | Kind::Float, Value::Number(x)) => parse_number(text)
                .zip(x.as_f64())
                .is_some_and(|(a, b)| a == b),
            _ => false,
        }
    }

    fn regex(&mut self, pattern: &str) -> Option<&regex::Regex> {
        self.regexes
            .entry(pattern.to_owned())
            .or_insert_with(|| {
                regex::RegexBuilder::new(&as_written_for_json(pattern))
                    .size_limit(1 << 20)
                    .dfa_size_limit(1 << 20)
                    .build()
                    .ok()
            })
            .as_ref()
    }

    /// Resolve `$ref` relative to the document `doc`.
    fn reference(&self, doc: &'a SchemaDoc, r: &str) -> Option<At<'a>> {
        resolve_ref(self.set, doc, r)
    }

    /// Resolve `$dynamicRef`: the anchor of the outermost document on the
    /// way here that has it.
    fn dynamic_reference(&mut self, doc: &'a SchemaDoc, r: &str) -> Option<At<'a>> {
        let scope = std::mem::take(&mut self.scope);
        let found = resolve_dynamic(self.set, doc, r, &scope, |d, name| {
            *(self.anchors.entry((std::ptr::from_ref(d), name.to_owned())))
                .or_insert_with(|| find_anchor(&d.root, name, &["$dynamicAnchor"]))
        });
        self.scope = scope;
        found
    }
}

/// In the patterns of JSON Schema, which are those of JavaScript, `\d` and
/// `\w` mean ASCII only.
fn as_written_for_json(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('d') => out.push_str("[0-9]"),
            Some('D') => out.push_str("[^0-9]"),
            Some('w') => out.push_str("[A-Za-z0-9_]"),
            Some('W') => out.push_str("[^A-Za-z0-9_]"),
            other => {
                out.push('\\');
                out.extend(other);
            }
        }
    }
    out
}

fn not_allowed(name: &str, names: &[&str]) -> String {
    if names.contains(&name) {
        return format!("Property `{name}` is not allowed here");
    }
    match nearest(name, names) {
        Some(n) => format!("Property `{name}` is not allowed (did you mean `{n}`?)"),
        None => format!("Property `{name}` is not allowed"),
    }
}

/// Whether a schema has a keyword about what no other keyword looked at.
fn has_unevaluated(root: &Value) -> bool {
    let mut stack = vec![root];
    while let Some(v) = stack.pop() {
        match v {
            Value::Object(map) => {
                if map.contains_key("unevaluatedProperties") || map.contains_key("unevaluatedItems")
                {
                    return true;
                }
                stack.extend(map.values());
            }
            Value::Array(list) => stack.extend(list),
            _ => {}
        }
    }
    false
}

/// A `$dynamicRef` of `doc`, reached through the documents of `scope`.
/// Where its anchor is an ordinary one, it is an ordinary reference.
fn resolve_dynamic<'a>(
    set: &'a SchemaSet,
    doc: &'a SchemaDoc,
    r: &str,
    scope: &[&'a SchemaDoc],
    mut anchor: impl FnMut(&'a SchemaDoc, &str) -> Option<&'a Value>,
) -> Option<At<'a>> {
    let first = resolve_ref(set, doc, r)?;
    let name = r.split_once('#').map_or("", |(_, f)| f);
    if first.schema.get("$dynamicAnchor").and_then(Value::as_str) != Some(name) {
        return Some(first);
    }
    let outermost = (scope.iter()).find_map(|&doc| {
        Some(At {
            doc,
            schema: anchor(doc, name)?,
        })
    });
    Some(outermost.unwrap_or(first))
}

fn resolve_ref<'a>(set: &'a SchemaSet, doc: &'a SchemaDoc, r: &str) -> Option<At<'a>> {
    let (base, fragment) = match r.split_once('#') {
        Some((b, f)) => (b, f),
        None => (r, ""),
    };
    let target = if base.is_empty() {
        doc
    } else {
        let absolute = join_url(doc_id(&doc.root).unwrap_or(&doc.id), base);
        set.doc(&absolute).or_else(|| set.doc(base))?
    };
    let schema = if fragment.is_empty() {
        &*target.root
    } else if fragment.starts_with('/') {
        target.root.pointer(&decode_pointer(fragment))?
    } else {
        find_anchor(&target.root, fragment, &["$anchor", "$dynamicAnchor"])?
    };
    Some(At {
        doc: target,
        schema,
    })
}

/// `#name` anchors (one of `keys`, or an `$id` of `#name` in draft 7).
fn find_anchor<'v>(root: &'v Value, name: &str, keys: &[&str]) -> Option<&'v Value> {
    let mut stack = vec![root];
    let mut steps = 0;
    while let Some(v) = stack.pop() {
        steps += 1;
        if steps > 100_000 {
            return None;
        }
        match v {
            Value::Object(map) => {
                if (keys.iter()).any(|k| map.get(*k).and_then(Value::as_str) == Some(name))
                    || map.get("$id").and_then(Value::as_str) == Some(&format!("#{name}"))
                {
                    return Some(v);
                }
                stack.extend(map.values());
            }
            Value::Array(list) => stack.extend(list),
            _ => {}
        }
    }
    None
}

fn decode_pointer(fragment: &str) -> String {
    // Percent-decoding of the few characters schemas use in pointers.
    fragment
        .replace("%25", "%")
        .replace("%22", "\"")
        .replace("%5E", "^")
        .replace("%7C", "|")
}

/// Resolve a relative reference against a base URL or id.
pub fn join_url(base: &str, relative: &str) -> String {
    if relative.contains("://") || base.is_empty() {
        return relative.to_owned();
    }
    let base = base.split('#').next().unwrap_or(base);
    if let Some(rest) = relative.strip_prefix('/')
        && let Some((scheme, after)) = base.split_once("://")
    {
        let host = after.split('/').next().unwrap_or("");
        return format!("{scheme}://{host}/{rest}");
    }
    match base.rfind('/') {
        Some(i) => format!("{}/{}", &base[..i], relative.trim_start_matches("./")),
        None => relative.to_owned(),
    }
}

fn type_matches(kind: Kind, wanted: &str) -> bool {
    match wanted {
        "number" => matches!(kind, Kind::Integer | Kind::Float),
        "integer" => kind == Kind::Integer,
        "string" => matches!(kind, Kind::String | Kind::DateTime),
        "any" => true,
        other => kind.schema_type() == other,
    }
}

fn parse_number(text: &str) -> Option<f64> {
    let t = text.replace('_', "");
    if let Some(h) = t.strip_prefix("0x") {
        return i64::from_str_radix(h, 16).ok().map(|v| v as f64);
    }
    if let Some(o) = t.strip_prefix("0o") {
        return i64::from_str_radix(o, 8).ok().map(|v| v as f64);
    }
    if let Some(b) = t.strip_prefix("0b") {
        return i64::from_str_radix(b, 2).ok().map(|v| v as f64);
    }
    t.trim_start_matches('+').parse().ok()
}

fn article(t: &str) -> String {
    let first = t.chars().next().unwrap_or('x');
    if t.contains(" or ") {
        return t.to_owned();
    }
    if "aeiou".contains(first) {
        format!("an {t}")
    } else {
        format!("a {t}")
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(40).collect::<String>())
    } else {
        s
    }
}

/// The closest name by edit distance (at most 2 edits), for suggestions.
fn nearest<'n>(name: &str, names: &[&'n str]) -> Option<&'n str> {
    names
        .iter()
        .map(|n| (distance(name, n), *n))
        .filter(|(d, _)| *d <= 2)
        .min()
        .map(|(_, n)| n)
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 || a.len() > 64 || b.len() > 64 {
        return usize::MAX;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

// ---- completion and hover ------------------------------------------------------

/// What the schema says about one place in a document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaInfo {
    pub title: Option<String>,
    pub description: Option<String>,
    pub types: Vec<String>,
    pub default: Option<String>,
    pub deprecated: bool,
}

/// One completion proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaCompletion {
    pub label: String,
    /// `property` or `value`.
    pub kind: &'static str,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    /// The property is required by the schema.
    pub required: bool,
    pub deprecated: bool,
}

/// A schema with the documents that led to it, outermost first.
#[derive(Clone)]
struct Scoped<'a> {
    at: At<'a>,
    scope: Vec<&'a SchemaDoc>,
}

impl<'a> Scoped<'a> {
    fn new(at: At<'a>, scope: &[&'a SchemaDoc]) -> Self {
        let mut scope = scope.to_vec();
        if !scope.iter().any(|d| std::ptr::eq(*d, at.doc)) {
            scope.push(at.doc);
        }
        Self { at, scope }
    }

    /// A schema inside this one.
    fn sub(&self, schema: &'a Value) -> Self {
        let at = At {
            doc: self.at.doc,
            schema,
        };
        Self::new(at, &self.scope)
    }
}

/// Most candidate subschemas gathered for one place.
const MAX_CANDIDATES: usize = 64;
/// Most completion proposals.
pub const MAX_COMPLETIONS: usize = 500;

/// The subschemas that apply at `path` (through references and
/// combinators), bounded.
fn schemas_at<'a>(set: &'a SchemaSet, path: &[Segment]) -> Vec<Scoped<'a>> {
    let root = At {
        doc: &set.main,
        schema: &set.main.root,
    };
    let mut current = expand(set, vec![Scoped::new(root, &[])]);
    for segment in path {
        let mut next = Vec::new();
        for scoped in &current {
            let s = scoped.at.schema;
            match segment {
                Segment::Key(name) => {
                    let mut found = false;
                    if let Some(p) = s.get("properties").and_then(|p| p.get(name)) {
                        next.push(scoped.sub(p));
                        found = true;
                    }
                    if let Some(Value::Object(patterns)) = s.get("patternProperties") {
                        for (pattern, p) in patterns {
                            if regex::Regex::new(&as_written_for_json(pattern))
                                .is_ok_and(|r| r.is_match(name))
                            {
                                next.push(scoped.sub(p));
                                found = true;
                            }
                        }
                    }
                    if !found && let Some(a @ Value::Object(_)) = s.get("additionalProperties") {
                        next.push(scoped.sub(a));
                    }
                }
                Segment::Index(i) => {
                    let tuple = s
                        .get("prefixItems")
                        .or_else(|| s.get("items"))
                        .and_then(Value::as_array);
                    if let Some(item) = tuple.and_then(|t| t.get(*i)) {
                        next.push(scoped.sub(item));
                    } else if let Some(item @ Value::Object(_)) = s.get("items") {
                        next.push(scoped.sub(item));
                    } else if let Some(item @ Value::Object(_)) = s.get("additionalItems") {
                        next.push(scoped.sub(item));
                    }
                }
            }
            if next.len() >= MAX_CANDIDATES {
                break;
            }
        }
        current = expand(set, next);
        if current.is_empty() {
            break;
        }
    }
    current
}

/// Follow `$ref`, `allOf`, `anyOf`, `oneOf` and `then`/`else` so that each
/// returned schema can be read directly. Bounded.
fn expand<'a>(set: &'a SchemaSet, start: Vec<Scoped<'a>>) -> Vec<Scoped<'a>> {
    let mut out: Vec<Scoped<'a>> = Vec::new();
    let mut stack: Vec<(Scoped<'a>, usize)> = start.into_iter().map(|a| (a, 0)).collect();
    let mut steps = 0;
    while let Some((scoped, depth)) = stack.pop() {
        steps += 1;
        if steps > 4096 || out.len() >= MAX_CANDIDATES || depth > 32 {
            break;
        }
        let At { doc, schema } = scoped.at;
        if !schema.is_object() {
            continue;
        }
        let refer = |key: &str| schema.get(key).and_then(Value::as_str);
        let dynamic = refer("$dynamicRef").and_then(|r| {
            resolve_dynamic(set, doc, r, &scoped.scope, |d, name| {
                find_anchor(&d.root, name, &["$dynamicAnchor"])
            })
        });
        let plain = refer("$ref").and_then(|r| resolve_ref(set, doc, r));
        for target in dynamic.into_iter().chain(plain) {
            stack.push((Scoped::new(target, &scoped.scope), depth + 1));
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            if let Some(Value::Array(list)) = schema.get(key) {
                stack.extend(list.iter().map(|s| (scoped.sub(s), depth + 1)));
            }
        }
        for key in ["then", "else"] {
            if let Some(s) = schema.get(key) {
                stack.push((scoped.sub(s), depth + 1));
            }
        }
        if let Some(Value::Object(deps)) = schema.get("dependentSchemas") {
            stack.extend(deps.values().map(|s| (scoped.sub(s), depth + 1)));
        }
        out.push(scoped);
    }
    out
}

fn text_of(s: &Value, key: &str) -> Option<String> {
    s.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Hover information for a path.
pub fn info_at(set: &SchemaSet, path: &[Segment]) -> Option<SchemaInfo> {
    let schemas = schemas_at(set, path);
    if schemas.is_empty() {
        return None;
    }
    let mut info = SchemaInfo::default();
    for scoped in &schemas {
        let s = scoped.at.schema;
        info.title = info.title.or_else(|| text_of(s, "title"));
        info.description = info
            .description
            .or_else(|| text_of(s, "markdownDescription"))
            .or_else(|| text_of(s, "description"));
        if let Some(t) = s.get("type") {
            let types: Vec<String> = match t {
                Value::String(t) => vec![t.clone()],
                Value::Array(list) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            for t in types {
                if !info.types.contains(&t) {
                    info.types.push(t);
                }
            }
        }
        info.default = info.default.or_else(|| s.get("default").map(short));
        info.deprecated |= s.get("deprecated") == Some(&Value::Bool(true));
    }
    (info != SchemaInfo::default()).then_some(info)
}

/// Property names an object at `path` may have (minus `existing`).
pub fn property_completions(
    set: &SchemaSet,
    path: &[Segment],
    existing: &[&str],
) -> Vec<SchemaCompletion> {
    let mut out: Vec<SchemaCompletion> = Vec::new();
    for scoped in schemas_at(set, path) {
        let at = scoped.at;
        let required: Vec<&str> = at
            .schema
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let Some(Value::Object(props)) = at.schema.get("properties") else {
            continue;
        };
        for (name, s) in props {
            if existing.contains(&name.as_str()) || out.iter().any(|c| &c.label == name) {
                continue;
            }
            let resolved = expand(set, vec![scoped.sub(s)]);
            let pick = |key: &str| resolved.iter().find_map(|a| text_of(a.at.schema, key));
            out.push(SchemaCompletion {
                label: name.clone(),
                kind: "property",
                detail: pick("title").or_else(|| {
                    resolved
                        .iter()
                        .find_map(|a| a.at.schema.get("type").map(short))
                }),
                documentation: pick("markdownDescription").or_else(|| pick("description")),
                required: required.contains(&name.as_str()),
                deprecated: resolved
                    .iter()
                    .any(|a| a.at.schema.get("deprecated") == Some(&Value::Bool(true))),
            });
            if out.len() >= MAX_COMPLETIONS {
                break;
            }
        }
    }
    out.sort_by_key(|c| (!c.required, c.deprecated));
    out
}

/// Values a scalar at `path` may take (enums, constants, booleans,
/// defaults and examples), as they would be written in JSON.
pub fn value_completions(set: &SchemaSet, path: &[Segment]) -> Vec<SchemaCompletion> {
    let mut out: Vec<SchemaCompletion> = Vec::new();
    let push = |label: String, documentation: Option<String>, out: &mut Vec<SchemaCompletion>| {
        if out.len() < MAX_COMPLETIONS && !out.iter().any(|c| c.label == label) {
            out.push(SchemaCompletion {
                label,
                kind: "value",
                detail: None,
                documentation,
                required: false,
                deprecated: false,
            });
        }
    };
    for scoped in schemas_at(set, path) {
        let s = scoped.at.schema;
        if let Some(Value::Array(values)) = s.get("enum") {
            let docs = s
                .get("markdownEnumDescriptions")
                .or_else(|| s.get("enumDescriptions"))
                .and_then(Value::as_array);
            for (i, v) in values.iter().enumerate() {
                let doc = docs
                    .and_then(|d| d.get(i))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                push(v.to_string(), doc, &mut out);
            }
        }
        if let Some(c) = s.get("const") {
            push(c.to_string(), text_of(s, "description"), &mut out);
        }
        let types: Vec<&str> = match s.get("type") {
            Some(Value::String(t)) => vec![t.as_str()],
            Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if types.contains(&"boolean") {
            push("true".into(), None, &mut out);
            push("false".into(), None, &mut out);
        }
        if let Some(d) = s.get("default")
            && !d.is_object()
            && !d.is_array()
        {
            push(d.to_string(), Some("Default".into()), &mut out);
        }
        if let Some(Value::Array(examples)) = s.get("examples") {
            for e in examples.iter().filter(|e| !e.is_object() && !e.is_array()) {
                push(e.to_string(), Some("Example".into()), &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structured::{Format, Limits, analyze};
    use serde_json::json;

    fn check(format: Format, text: &str, schema: Value) -> Vec<(String, String)> {
        let a = analyze(format, text, Limits::default());
        assert!(a.problems.is_empty(), "{:?}", a.problems);
        let set = SchemaSet::single("https://example.test/s.json", schema);
        validate(&a, &set, SchemaLimits::default())
            .into_iter()
            .map(|p| {
                let at: String = text
                    .chars()
                    .skip(p.range.start)
                    .take(p.range.end - p.range.start)
                    .collect();
                (at, p.message)
            })
            .collect()
    }

    fn schema() -> Value {
        json!({
            "type": "object",
            "required": ["name", "version"],
            "additionalProperties": false,
            "properties": {
                "name": {"type": "string", "pattern": "^[a-z-]+$", "description": "The name"},
                "version": {"$ref": "#/definitions/version"},
                "edition": {"enum": ["2018", "2021", "2024"]},
                "count": {"type": "integer", "minimum": 1},
                "old": {"type": "boolean", "deprecated": true},
                "tags": {"type": "array", "items": {"type": "string"}, "uniqueItems": true},
                "mode": {"oneOf": [{"const": "fast"}, {"const": "slow"}]},
                "nested": {"type": "object", "properties": {"x": {"type": "number"}}}
            },
            "definitions": {"version": {"type": "string", "minLength": 1}}
        })
    }

    #[test]
    fn members_that_no_schema_looked_at_are_found() {
        let schema = json!({
            "allOf": [{"properties": {"name": {"type": "string"}}}],
            "anyOf": [
                {"properties": {"kind": {"const": "a"}, "size": true}, "required": ["size"]},
                {"properties": {"kind": {"const": "a"}, "color": true}, "required": ["color"]},
                {"properties": {"kind": true}}
            ],
            "if": {"properties": {"kind": {"const": "a"}}, "required": ["kind"]},
            "then": {"properties": {"more": true}},
            "dependentSchemas": {"name": {"properties": {"title": true}}},
            "patternProperties": {"^x-": true},
            "unevaluatedProperties": false
        });
        let check = |text| check(Format::Json, text, schema.clone());
        let good =
            r#"{"name": "n", "title": 1, "kind": "a", "size": 1, "color": 2, "more": 3, "x-y": 4}"#;
        assert_eq!(check(good), []);
        let said = |name: &str, more: &str| {
            let message = format!("Property `{name}` is not allowed{more}");
            vec![(format!("\"{name}\""), message)]
        };
        assert_eq!(check(r#"{"kind": "b", "more": 1}"#), said("more", " here"));
        assert_eq!(
            check(r#"{"kind": "a", "title": 1}"#),
            said("title", " here")
        );
        assert_eq!(
            check(r#"{"kind": "a", "colour": 1}"#),
            said("colour", " (did you mean `color`?)")
        );
        let items = json!({"prefixItems": [true], "contains": {"type": "string"}, "unevaluatedItems": {"type": "null"}});
        let check = |text| self::check(Format::Json, text, items.clone());
        assert_eq!(check(r#"[1, "a", null]"#), []);
        assert_eq!(check(r#"[1, "a", 2]"#).len(), 1);
    }

    /// A schema says which schema stands for "any schema", and the one that
    /// was used first decides (the schemas of OpenAPI 3.1 do this).
    #[test]
    fn a_dynamic_reference_goes_to_the_outermost_anchor() {
        let doc = |id: &str, root: Value| SchemaDoc {
            id: id.to_owned(),
            root: Arc::new(root),
        };
        let inner = json!({
            "$id": "https://example.test/inner",
            "properties": {"schema": {"$dynamicRef": "#meta"}},
            "$defs": {"any": {"$dynamicAnchor": "meta"}}
        });
        let outer = json!({
            "$id": "https://example.test/outer",
            "$ref": "inner",
            "$defs": {"strict": {"$dynamicAnchor": "meta", "properties": {"type": {"enum": ["text"]}}}}
        });
        let strict = SchemaSet {
            main: doc("https://example.test/outer", outer),
            others: vec![doc("https://example.test/inner", inner.clone())],
        };
        let loose = SchemaSet::single("https://example.test/inner", inner);
        let a = analyze(Format::Yaml, "schema:\n  type: words\n", Limits::default());
        assert_eq!(validate(&a, &strict, SchemaLimits::default()).len(), 1);
        assert_eq!(validate(&a, &loose, SchemaLimits::default()), []);
        let path = ["schema", "type"].map(|k| Segment::Key(k.into()));
        assert_eq!(value_completions(&strict, &path)[0].label, "\"text\"");
        assert!(value_completions(&loose, &path).is_empty());
    }

    #[test]
    fn names_digits_and_whole_values_are_compared() {
        let schema = json!({
            "propertyNames": {"pattern": "^\\w+$", "not": {"enum": ["GET"]}},
            "properties": {"v": {"pattern": "^\\d$"}, "one": {"const": {"a": [1, "b"]}}}
        });
        let check = |text| check(Format::Yaml, text, schema.clone());
        assert_eq!(check("v: '4'\none: {a: [1, b]}\n"), []);
        // A digit, but not one of JSON Schema.
        assert_eq!(check("v: '\u{9ea}'\n").len(), 1);
        assert_eq!(check("GET: 1\n")[0].1, "Property name `GET` is not allowed");
        assert_eq!(
            check("a-b: 1\n")[0].1,
            "Property name `a-b` does not match `^\\w+$`"
        );
        assert_eq!(check("one: {a: [1, c]}\n").len(), 1);
    }

    #[test]
    fn json_yaml_and_toml_are_validated_alike() {
        let json = r#"{"name": "Bad Name", "edition": "2020", "count": 0, "tags": ["a", "a"], "mode": "medium", "nmae": 1, "nested": {"x": "y"}}"#;
        let got = check(Format::Json, json, schema());
        let messages: Vec<&str> = got.iter().map(|(_, m)| m.as_str()).collect();
        assert!(
            messages.contains(&"Value does not match the pattern `^[a-z-]+$`"),
            "{got:?}"
        );
        assert!(
            messages
                .iter()
                .any(|m| m.starts_with("Value is not accepted. Valid values: \"2018\""))
        );
        assert!(messages.contains(&"Value is below the minimum of 1"));
        assert!(messages.contains(&"Items must be unique"));
        assert!(messages.contains(&"Property `nmae` is not allowed (did you mean `name`?)"));
        assert!(messages.contains(&"Missing required property: `version`"));
        assert!(messages.contains(&"Expected a number, found a string"));
        assert!(
            messages.iter().any(|m| m.starts_with("Value must be \"")),
            "oneOf reports the closest branch: {got:?}"
        );
        let nmae = got.iter().find(|(_, m)| m.contains("nmae")).unwrap();
        assert_eq!(nmae.0, "\"nmae\"");

        let yaml = "name: ok\nversion: ''\nold: true\ncount: 2\n";
        let got = check(Format::Yaml, yaml, schema());
        assert_eq!(
            got,
            [
                ("''".to_owned(), "Expected at least 1 characters".to_owned()),
                ("old".to_owned(), "This is deprecated".to_owned())
            ]
        );
        let toml = "name = \"ok\"\nversion = \"1\"\ncount = 1.5\n[nested]\nx = 1\n";
        let got = check(Format::Toml, toml, schema());
        assert_eq!(
            got,
            [(
                "1.5".to_owned(),
                "Expected an integer, found a number".to_owned()
            )]
        );
    }

    #[test]
    fn deprecation_is_reported_as_information() {
        let a = analyze(
            Format::Yaml,
            "name: ok\nversion: '1'\nold: true\n",
            Limits::default(),
        );
        let set = SchemaSet::single("s", schema());
        let problems = validate(&a, &set, SchemaLimits::default());
        assert_eq!(problems.len(), 1);
        assert_eq!(
            (problems[0].code, problems[0].severity),
            ("deprecated", Severity::Info)
        );
    }

    #[test]
    fn recursive_references_and_huge_inputs_are_bounded() {
        // A schema that refers to itself forever, and one that recurses
        // through the data.
        let looping = json!({"$ref": "#"});
        let a = analyze(Format::Json, "{\"a\": 1}", Limits::default());
        let set = SchemaSet::single("s", looping);
        let problems = validate(&a, &set, SchemaLimits::default());
        assert_eq!(
            problems.iter().map(|p| p.code).collect::<Vec<_>>(),
            ["schema-incomplete"]
        );
        let tree = json!({"type": "array", "items": {"$ref": "#"}});
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        let a = analyze(Format::Json, &deep, Limits::default());
        let set = SchemaSet::single("s", tree);
        assert!(validate(&a, &set, SchemaLimits::default()).is_empty());
        // Many branches over many values hit the step bound, not the clock.
        let wide = format!("[{}]", vec!["{\"a\": 49}"; 20_000].join(","));
        let a = analyze(Format::Json, &wide, Limits::default());
        let branches: Vec<Value> = (0..50)
            .map(|i| json!({"properties": {"a": {"const": i}}, "required": ["a"]}))
            .collect();
        let set = SchemaSet::single("s", json!({"items": {"anyOf": branches}}));
        let started = Instant::now();
        let problems = validate(&a, &set, SchemaLimits::default());
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(problems.last().unwrap().code, "schema-incomplete");
    }

    #[test]
    fn references_across_loaded_schemas_and_unknown_ones() {
        let main = json!({"$id": "https://example.test/a.json", "properties": {"b": {"$ref": "b.json#/definitions/n"}, "c": {"$ref": "https://elsewhere.test/c.json"}}});
        let b = json!({"$id": "https://example.test/b.json", "definitions": {"n": {"type": "integer"}}});
        let mut set = SchemaSet::single("https://example.test/a.json", main);
        set.others.push(SchemaDoc {
            id: "https://example.test/b.json".into(),
            root: Arc::new(b),
        });
        let a = analyze(
            Format::Json,
            "{\"b\": \"x\", \"c\": \"anything\"}",
            Limits::default(),
        );
        let problems = validate(&a, &set, SchemaLimits::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].message, "Expected an integer, found a string");
        assert_eq!(
            join_url("https://h.test/x/a.json", "../b.json"),
            "https://h.test/x/../b.json"
        );
        assert_eq!(
            join_url("https://h.test/x/a.json", "/b.json"),
            "https://h.test/b.json"
        );
    }

    #[test]
    fn completion_and_hover_follow_references_and_combinators() {
        let set = SchemaSet::single("s", schema());
        let props = property_completions(&set, &[], &["name"]);
        let labels: Vec<&str> = props.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels[0], "version", "required first: {labels:?}");
        assert!(!labels.contains(&"name"));
        assert_eq!(labels.last(), Some(&"old"), "deprecated last");
        let values: Vec<String> = value_completions(&set, &[Segment::Key("edition".into())])
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(values, ["\"2018\"", "\"2021\"", "\"2024\""]);
        let modes: Vec<String> = value_completions(&set, &[Segment::Key("mode".into())])
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert_eq!(modes.len(), 2);
        let info = info_at(&set, &[Segment::Key("name".into())]).unwrap();
        assert_eq!(info.description.as_deref(), Some("The name"));
        assert_eq!(info.types, ["string"]);
        let version = info_at(&set, &[Segment::Key("version".into())]).unwrap();
        assert_eq!(version.types, ["string"]);
        assert!(info_at(&set, &[Segment::Key("missing".into())]).is_none());
        let x = info_at(
            &set,
            &[Segment::Key("nested".into()), Segment::Key("x".into())],
        )
        .unwrap();
        assert_eq!(x.types, ["number"]);
    }
}
