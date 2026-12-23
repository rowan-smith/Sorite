//! JavaScript and TypeScript prediction: a conservative interpreter over
//! the Tree-sitter syntax of the paused function or script.
//!
//! Values: `number` only while it holds an integer a double represents
//! exactly (magnitude at most 2^53), `boolean` and `null`. Supported:
//! `let`/`const`/`var` declarations, assignment, compound and logical
//! assignment and `++`/`--` statements on locals, integer literals
//! (decimal, `0x`, `0o`, `0b`), `+ - * / %` while the result is an exact
//! integer and not `-0`, bitwise operators and shifts (exact: they work on
//! 32-bit integers), comparisons, strict equality, loose equality between
//! values of one type or with `null`, `!`, `&&`/`||`/`??` (which return an
//! operand), `?:`, `if`/`else`, `return`, and TypeScript's type-only
//! syntax (`as`, `!`, `satisfies`, annotations). Reading a property of
//! `null` throws a `TypeError`.
//!
//! Everything else stops: calls, loops, property reads on anything but
//! `null` (getters, proxies), coercion between types, strings, fractions,
//! `Infinity`/`NaN`, `undefined`, `BigInt`, `typeof`, `with`, generators.
//! A `let`/`const` in a nested block restores the outer binding when the
//! block ends, and an assignment to a name declared `const` anywhere in the
//! function is not predicted.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

use ide_language_api::predict::{
    Budget, Halt, HazardKind, IntType, PredictEnd, PredictInput, PredictKind, PredictResult,
    PredictionHazard, Recorder, Value, last_line_of, line_of, node_at_line, operator, parse,
    parse_decimal,
};
use ide_language_api::prelude::{
    CancelToken, LanguageProvider, ProviderError, ProviderId, ProviderRole,
};

#[derive(Debug)]
pub(crate) struct JsPrediction {
    id: ProviderId,
}

impl JsPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.javascript/predict"),
        }
    }
}

const NUMBER: IntType = IntType::Number;

/// Adapters whose variables this reads: js-debug for Node.js.
const ADAPTERS: &[&str] = &["pwa-node"];

fn type_error_reading(name: &str) -> String {
    format!("TypeError: Cannot read properties of null (reading '{name}')")
}

/// TypeScript's possibly-null and possibly-undefined errors.
const HAZARDS: &[PredictionHazard] = &[PredictionHazard {
    kind: HazardKind::Null,
    sources: &["typescript", "ts", "tsc"],
    codes: &["2531", "2532", "2533", "18047", "18048", "18049"],
    code_prefixes: &[],
}];

impl LanguageProvider for JsPrediction {
    fn prediction_hazards(&self) -> &'static [PredictionHazard] {
        HAZARDS
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Prediction]
    }

    fn prediction_value(
        &self,
        adapter_id: &str,
        type_name: Option<&str>,
        value: &str,
    ) -> Result<Value, String> {
        if !ADAPTERS.contains(&adapter_id) {
            return Err(format!("values from {adapter_id} are not read"));
        }
        let type_name = type_name.ok_or("the debugger gave no type")?;
        match (type_name, value) {
            ("boolean", "true") => Ok(Value::Bool(true)),
            ("boolean", "false") => Ok(Value::Bool(false)),
            ("object" | "null", "null") => Ok(Value::Null),
            ("number", text) => {
                let number =
                    parse_decimal(text).ok_or_else(|| format!("`{text}` is not an integer"))?;
                number_value(number).ok_or_else(|| format!("`{text}` is not exact"))
            }
            (ty, _) => Err(format!("{ty} values are not analysed")),
        }
    }

    fn predict(
        &self,
        input: &PredictInput,
        cancel: &CancelToken,
    ) -> Result<PredictResult, ProviderError> {
        Ok(predict(input, cancel))
    }
}

/// An integer as a JavaScript number, if a double holds it exactly.
fn number_value(value: i128) -> Option<Value> {
    let (min, max) = NUMBER.range()?;
    (min..=max)
        .contains(&value)
        .then_some(Value::Int { value, ty: NUMBER })
}

enum Stop {
    Fail(Range<usize>, u32, String),
    Unknown(Range<usize>, u32, String),
    Halt(Halt),
}

impl From<Halt> for Stop {
    fn from(h: Halt) -> Self {
        Stop::Halt(h)
    }
}

fn unknown<T>(node: Node<'_>, why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Unknown(node.byte_range(), line_of(node), why.into()))
}

fn fail<T>(node: Node<'_>, why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Fail(node.byte_range(), line_of(node), why.into()))
}

enum Flow {
    Normal,
    Return(Option<Value>, u32),
}

#[derive(Clone)]
enum Binding {
    Known {
        value: Value,
        origin: Option<String>,
    },
    /// Declared without a value (`undefined`): may be assigned.
    Unassigned,
    Opaque(String),
    /// Not usable at all here: a `let` before its declaration, or a name
    /// whose binding after a block ends was never observed.
    Unavailable(String),
    Ambiguous,
}

struct Interp<'s, 'c> {
    src: &'s str,
    budget: Budget<'c>,
    rec: Recorder,
    names: HashMap<String, Binding>,
    /// Names declared `const` anywhere in the function or script.
    constants: HashSet<String>,
    /// Bindings that `let`/`const` in a block being run replaced: restored
    /// when the block ends.
    scopes: Vec<Vec<(String, Option<Binding>)>>,
}

const CONTAINERS: &[&str] = &["statement_block", "program"];
const FUNCTIONS: &[&str] = &[
    "function_declaration",
    "function_expression",
    "arrow_function",
    "method_definition",
];

fn language_for(path: &std::path::Path) -> tree_sitter::Language {
    match path.extension().and_then(|e| e.to_str()) {
        Some("ts" | "mts" | "cts") => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Some("tsx") => tree_sitter_typescript::LANGUAGE_TSX.into(),
        _ => tree_sitter_javascript::LANGUAGE.into(),
    }
}

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let language = language_for(&input.path);
    let tree = match parse(&input.source, &language, &input.limits) {
        Ok(tree) => tree,
        Err(why) => return PredictResult::unknown(input.line, why),
    };
    let src: &str = &input.source;
    let Some(start) = node_at_line(&tree, src, input.line) else {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    };
    let mut stmt = start;
    while stmt
        .parent()
        .is_some_and(|p| !CONTAINERS.contains(&p.kind()))
    {
        stmt = stmt.parent().expect("checked");
    }
    let Some(container) = stmt.parent() else {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    };
    let Some(scope_root) = plain_code(container) else {
        return PredictResult::unknown(
            input.line,
            "the paused line is not a statement of a plain function or script",
        );
    };
    if line_of(stmt) != input.line {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    }
    let mut names = HashMap::new();
    for local in &input.locals {
        let binding = if names.contains_key(&local.name) {
            Binding::Ambiguous
        } else {
            Binding::Known {
                value: local.value,
                origin: Some(local.origin.clone()),
            }
        };
        names.insert(local.name.clone(), binding);
    }
    for opaque in &input.opaque {
        let binding = if names.contains_key(&opaque.name) {
            Binding::Ambiguous
        } else {
            Binding::Opaque(opaque.why.clone())
        };
        names.insert(opaque.name.clone(), binding);
    }
    let mut constants = HashSet::new();
    collect_constants(scope_root, src, &mut constants);
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        names,
        constants,
        scopes: Vec::new(),
    };
    let end = match interp.run(container, stmt) {
        Ok(end) => end,
        Err(Stop::Fail(range, line, message)) => {
            interp
                .rec
                .item(line, range, PredictKind::Failure(message.clone()));
            PredictEnd::Fails { line, message }
        }
        Err(Stop::Unknown(range, line, reason)) => {
            interp
                .rec
                .item(line, range, PredictKind::Unknown(reason.clone()));
            PredictEnd::Unknown { line, reason }
        }
        Err(Stop::Halt(Halt::Cancelled)) => PredictEnd::Limit("cancelled".into()),
        Err(Stop::Halt(Halt::Limit(why))) => PredictEnd::Limit(why),
    };
    interp.rec.finish(end)
}

/// The function (or script) the block belongs to, when it is plain code:
/// not a generator, a class static block, or inside `with`.
fn plain_code(container: Node<'_>) -> Option<Node<'_>> {
    let mut root = None;
    let mut node = Some(container);
    while let Some(n) = node {
        match n.kind() {
            "with_statement"
            | "class_static_block"
            | "generator_function"
            | "generator_function_declaration" => return None,
            "method_definition" if n.child(0).is_some_and(|c| c.kind() == "*") => return None,
            k if root.is_none() && (FUNCTIONS.contains(&k) || k == "program") => root = Some(n),
            _ => {}
        }
        node = n.parent();
    }
    root
}

/// Names declared `const` in `node`, not counting nested functions.
fn collect_constants(node: Node<'_>, src: &str, out: &mut HashSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "lexical_declaration"
            && child
                .child_by_field_name("kind")
                .is_some_and(|k| k.kind() == "const")
        {
            let mut c = child.walk();
            for declarator in child.named_children(&mut c) {
                if let Some(name) = declarator.child_by_field_name("name")
                    && let Some(text) = src.get(name.byte_range())
                {
                    out.insert(text.to_owned());
                }
            }
        }
        if !FUNCTIONS.contains(&child.kind()) || node.kind() == "program" {
            collect_constants(child, src, out);
        }
    }
}

fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

fn render(value: Value) -> String {
    match value {
        Value::Int { value, .. } => value.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
    }
}

fn truthy(value: Value) -> bool {
    match value {
        Value::Int { value, .. } => value != 0,
        Value::Bool(b) => b,
        Value::Null => false,
    }
}

/// ToInt32 of an exact integer (ECMA-262 7.1.6).
fn to_int32(value: i128) -> i128 {
    IntType::fixed(true, 32).wrap(value).expect("fixed")
}

/// ToUint32 of an exact integer.
fn to_uint32(value: i128) -> i128 {
    value.rem_euclid(1 << 32)
}

/// A name a `let`, `const` or `class` declares directly in a block.
fn lexical_names<'s>(block: Node<'_>, src: &'s str) -> Vec<&'s str> {
    let mut out = Vec::new();
    for child in named_children(block) {
        match child.kind() {
            "lexical_declaration" => {
                let mut c = child.walk();
                for declarator in child.named_children(&mut c) {
                    if let Some(name) = declarator.child_by_field_name("name")
                        && let Some(text) = src.get(name.byte_range())
                    {
                        out.push(text);
                    }
                }
            }
            "class_declaration" => {
                if let Some(name) = child.child_by_field_name("name")
                    && let Some(text) = src.get(name.byte_range())
                {
                    out.push(text);
                }
            }
            _ => {}
        }
    }
    out
}

impl<'s> Interp<'s, '_> {
    fn text(&self, node: Node<'_>) -> &'s str {
        self.src.get(node.byte_range()).unwrap_or("")
    }

    fn run(&mut self, mut container: Node<'_>, stmt: Node<'_>) -> Result<PredictEnd, Stop> {
        let mut from = Some(stmt);
        loop {
            if let Flow::Return(value, line) = self.block_from(container, from)? {
                return Ok(self.returned(line, value));
            }
            if container.kind() == "program" {
                let last = named_children(container)
                    .last()
                    .copied()
                    .unwrap_or(container);
                return Ok(PredictEnd::EndOfCode {
                    line: last_line_of(last),
                });
            }
            // Leaving the block: its `let`/`const` bindings end, and the
            // outer ones they may hide were never observed.
            for name in lexical_names(container, self.src) {
                self.names.insert(
                    name.to_owned(),
                    Binding::Unavailable("the outer binding of this name was not observed".into()),
                );
            }
            // Climb to the statement that holds this block.
            let mut outer = container;
            loop {
                let up = outer.parent().expect("a block has a parent");
                match up.kind() {
                    k if FUNCTIONS.contains(&k) => {
                        return Ok(self.returned(last_line_of(container), None));
                    }
                    "if_statement" | "else_clause" => outer = up,
                    "statement_block" | "program" => break,
                    "for_statement" | "for_in_statement" | "while_statement" | "do_statement" => {
                        return unknown(up, "the loop may run again");
                    }
                    other => return unknown(up, format!("`{other}` is not modelled")),
                }
            }
            let block = outer.parent().expect("checked");
            from = named_children(block)
                .into_iter()
                .skip_while(|c| *c != outer)
                .nth(1);
            container = block;
        }
    }

    fn returned(&mut self, line: u32, value: Option<Value>) -> PredictEnd {
        PredictEnd::Returns {
            line,
            value: value.map(|v| self.rec.clip(render(v))),
        }
    }

    fn block_from(&mut self, block: Node<'_>, from: Option<Node<'_>>) -> Result<Flow, Stop> {
        let children = named_children(block);
        let start = match from {
            Some(stmt) => children.iter().position(|c| *c == stmt).unwrap_or(0),
            None => children.len(),
        };
        for child in children.into_iter().skip(start) {
            self.budget.statement()?;
            self.rec.step(line_of(child));
            if let flow @ Flow::Return(..) = self.statement(child)? {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn statement(&mut self, node: Node<'_>) -> Result<Flow, Stop> {
        self.budget.node(1)?;
        match node.kind() {
            "empty_statement" | "function_declaration" => Ok(Flow::Normal),
            "lexical_declaration" | "variable_declaration" => {
                self.declaration(node)?;
                Ok(Flow::Normal)
            }
            "expression_statement" => {
                let expr = node.named_child(0).expect("grammar");
                match expr.kind() {
                    "assignment_expression" => self.assignment(expr)?,
                    "augmented_assignment_expression" => self.compound(expr)?,
                    "update_expression" => self.increment(expr)?,
                    _ => {
                        self.eval(expr, 1)?;
                    }
                }
                Ok(Flow::Normal)
            }
            "return_statement" => {
                let value = match node.named_child(0) {
                    Some(v) => Some(self.eval(v, 1)?),
                    None => None,
                };
                let text = value.map(|v| self.rec.clip(render(v)));
                self.rec
                    .item(line_of(node), node.byte_range(), PredictKind::Returns(text));
                Ok(Flow::Return(value, line_of(node)))
            }
            "if_statement" => self.if_statement(node),
            "statement_block" => self.run_block(node),
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement" => {
                unknown(node, "loops are not followed")
            }
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// Run a nested block in its own lexical scope.
    fn run_block(&mut self, block: Node<'_>) -> Result<Flow, Stop> {
        // Its `let`/`const` names are uninitialised from the start of the
        // block (the temporal dead zone) and hide the outer ones.
        let mut saved = Vec::new();
        for name in lexical_names(block, self.src) {
            if !saved.iter().any(|(n, _): &(String, _)| n == name) {
                saved.push((name.to_owned(), self.names.get(name).cloned()));
            }
            self.names.insert(
                name.to_owned(),
                Binding::Unavailable("used before its declaration".into()),
            );
        }
        self.scopes.push(saved);
        let first = named_children(block).into_iter().next();
        let flow = match first {
            Some(first) => self.block_from(block, Some(first)),
            None => Ok(Flow::Normal),
        };
        let scope = self.scopes.pop().expect("pushed");
        for (name, previous) in scope.into_iter().rev() {
            match previous {
                Some(binding) => self.names.insert(name, binding),
                None => self.names.remove(&name),
            };
        }
        flow
    }

    fn if_statement(&mut self, node: Node<'_>) -> Result<Flow, Stop> {
        let condition = node.child_by_field_name("condition").expect("grammar");
        let taken = truthy(self.eval(condition, 1)?);
        self.budget.branch()?;
        self.rec.item(
            line_of(condition),
            condition.byte_range(),
            PredictKind::Condition(taken),
        );
        let consequence = node.child_by_field_name("consequence").expect("grammar");
        let alternative = node
            .child_by_field_name("alternative")
            .and_then(|e| e.named_child(0));
        let (run, skip) = if taken {
            (Some(consequence), alternative)
        } else {
            (alternative, Some(consequence))
        };
        if let Some(skip) = skip {
            self.rec.item(
                line_of(skip),
                skip.byte_range(),
                PredictKind::Unreachable {
                    last_line: last_line_of(skip),
                },
            );
        }
        match run {
            None => Ok(Flow::Normal),
            Some(n) if n.kind() == "statement_block" => self.run_block(n),
            Some(n) => {
                self.budget.statement()?;
                self.rec.step(line_of(n));
                self.statement(n)
            }
        }
    }

    fn declaration(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let lexical = node.kind() == "lexical_declaration";
        let mut cursor = node.walk();
        let declarators: Vec<_> = node
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "variable_declarator")
            .collect();
        for declarator in declarators {
            let name_node = declarator.child_by_field_name("name").expect("grammar");
            if name_node.kind() != "identifier" {
                return unknown(name_node, "destructuring is not modelled");
            }
            let name = self.text(name_node).to_owned();
            let value = match declarator.child_by_field_name("value") {
                Some(init) => Some(self.eval(init, 1)?),
                None => None,
            };
            match value {
                Some(value) => self.set(declarator, &name, value),
                // `var x;` keeps the value it already has.
                None if !lexical && self.names.contains_key(&name) => {}
                None => {
                    self.names.insert(name, Binding::Unassigned);
                }
            }
        }
        Ok(())
    }

    /// The binding `left` assigns to, refusing what is not a plain local.
    fn target(&self, left: Node<'_>) -> Result<String, Stop> {
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to locals are modelled");
        }
        let name = self.text(left);
        if self.constants.contains(name) {
            return unknown(left, format!("`{name}` may be a constant"));
        }
        match self.names.get(name) {
            Some(Binding::Ambiguous) => {
                unknown(left, format!("the debugger shows more than one `{name}`"))
            }
            Some(Binding::Unavailable(why)) => unknown(left, format!("`{name}`: {why}")),
            Some(_) => Ok(name.to_owned()),
            None => unknown(left, format!("`{name}` is not a local of this frame")),
        }
    }

    fn assignment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        let name = self.target(left)?;
        let value = self.eval(right, 1)?;
        self.set(node, &name, value);
        Ok(())
    }

    fn compound(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        let name = self.target(left)?;
        let op = operator(node, self.src).unwrap_or("");
        let Some(op) = op.strip_suffix('=') else {
            return unknown(node, "unknown assignment");
        };
        let current = self.lookup(left)?;
        // Logical assignment evaluates and assigns only when needed.
        let assign = match op {
            "&&" => truthy(current),
            "||" => !truthy(current),
            "??" => current == Value::Null,
            _ => {
                let value = self.eval(right, 1)?;
                let value = self.binary(node, op, current, value)?;
                self.set(node, &name, value);
                return Ok(());
            }
        };
        if assign {
            let value = self.eval(right, 1)?;
            self.set(node, &name, value);
        }
        Ok(())
    }

    fn increment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let operand = node.child_by_field_name("argument").expect("grammar");
        let name = self.target(operand)?;
        let Value::Int { value, .. } = self.lookup(operand)? else {
            return unknown(node, "not a number");
        };
        let delta = if operator(node, self.src) == Some("++") {
            1
        } else {
            -1
        };
        let next = self.exact(node, value + delta)?;
        self.set(node, &name, next);
        Ok(())
    }

    fn exact(&self, node: Node<'_>, value: i128) -> Result<Value, Stop> {
        match number_value(value) {
            Some(v) => Ok(v),
            None => unknown(node, "the result is too large to be exact"),
        }
    }

    fn set(&mut self, node: Node<'_>, name: &str, value: Value) {
        let text = self.rec.clip(render(value));
        self.rec.item(
            line_of(node),
            node.byte_range(),
            PredictKind::Assigned {
                name: name.to_owned(),
                value: text,
            },
        );
        self.names.insert(
            name.to_owned(),
            Binding::Known {
                value,
                origin: None,
            },
        );
    }

    fn lookup(&mut self, node: Node<'_>) -> Result<Value, Stop> {
        let name = self.text(node);
        match self.names.get(name).cloned() {
            Some(Binding::Known { value, origin }) => {
                if let Some(origin) = origin {
                    self.rec
                        .evidence(ide_language_api::predict::observed_evidence(
                            name,
                            &render(value),
                            &origin,
                        ));
                }
                Ok(value)
            }
            Some(Binding::Unassigned) => unknown(node, format!("`{name}` is undefined")),
            Some(Binding::Opaque(why) | Binding::Unavailable(why)) => {
                unknown(node, format!("`{name}`: {why}"))
            }
            Some(Binding::Ambiguous) => {
                unknown(node, format!("the debugger shows more than one `{name}`"))
            }
            None => unknown(node, format!("`{name}` is not a local of this frame")),
        }
    }

    fn eval(&mut self, node: Node<'_>, depth: usize) -> Result<Value, Stop> {
        self.budget.node(depth)?;
        match node.kind() {
            "number" => self.number(node),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                if inner.kind() == "sequence_expression" {
                    return unknown(inner, "comma expressions are not modelled");
                }
                self.eval(inner, depth + 1)
            }
            // TypeScript's type-only syntax does nothing at run time.
            "as_expression" | "satisfies_expression" | "non_null_expression" => {
                let inner = node.named_child(0).expect("grammar");
                self.eval(inner, depth + 1)
            }
            "unary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let operand = node.child_by_field_name("argument").expect("grammar");
                if !matches!(op, "!" | "-" | "+" | "~") {
                    return unknown(node, format!("`{op}` is not modelled"));
                }
                let value = self.eval(operand, depth + 1)?;
                self.unary(node, op, value)
            }
            "binary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                if matches!(op, "&&" | "||" | "??") {
                    let l = self.eval(left, depth + 1)?;
                    let short = match op {
                        "&&" => !truthy(l),
                        "||" => truthy(l),
                        _ => l != Value::Null,
                    };
                    if short {
                        return Ok(l);
                    }
                    return self.eval(right, depth + 1);
                }
                let l = self.eval(left, depth + 1)?;
                let r = self.eval(right, depth + 1)?;
                self.binary(node, op, l, r)
            }
            "ternary_expression" => {
                let condition = node.child_by_field_name("condition").expect("grammar");
                let taken = truthy(self.eval(condition, depth + 1)?);
                self.budget.branch()?;
                let field = if taken { "consequence" } else { "alternative" };
                let branch = node.child_by_field_name(field).expect("grammar");
                self.eval(branch, depth + 1)
            }
            "member_expression" => {
                self.null_receiver(node)?;
                unknown(node, "properties are not modelled (getters, proxies)")
            }
            "call_expression" => {
                // The callee is read before any argument: `x.f(...)` on
                // `null` throws there.
                if let Some(function) = node.child_by_field_name("function")
                    && function.kind() == "member_expression"
                {
                    self.null_receiver(function)?;
                }
                unknown(node, "calls are not followed")
            }
            "string" | "template_string" => unknown(node, "strings are not modelled"),
            "undefined" => unknown(node, "`undefined` is not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// `x.name` (not `x?.name`) where `x` is a local observed as `null`
    /// throws a `TypeError`.
    fn null_receiver(&mut self, member: Node<'_>) -> Result<(), Stop> {
        if member.child_by_field_name("optional_chain").is_some() {
            return Ok(());
        }
        let object = member.child_by_field_name("object").expect("grammar");
        let Some(property) = member.child_by_field_name("property") else {
            return Ok(());
        };
        if object.kind() != "identifier" || property.kind() != "property_identifier" {
            return Ok(());
        }
        let observed_null = matches!(
            self.names.get(self.text(object)),
            Some(Binding::Known {
                value: Value::Null,
                ..
            })
        );
        if observed_null {
            self.lookup(object)?;
            return fail(member, type_error_reading(self.text(property)));
        }
        Ok(())
    }

    fn number(&self, node: Node<'_>) -> Result<Value, Stop> {
        let text: String = self.text(node).chars().filter(|c| *c != '_').collect();
        let lower = text.to_ascii_lowercase();
        let (radix, digits) = match lower.get(..2) {
            Some("0x") => (16, &lower[2..]),
            Some("0o") => (8, &lower[2..]),
            Some("0b") => (2, &lower[2..]),
            _ => {
                if lower.len() > 1 && lower.starts_with('0') {
                    return unknown(node, "legacy octal literals are not modelled");
                }
                (10, lower.as_str())
            }
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return unknown(node, "only integer literals are modelled");
        }
        let Ok(value) = i128::from_str_radix(digits, radix) else {
            return unknown(node, "the literal is too large to be exact");
        };
        match number_value(value) {
            Some(v) => Ok(v),
            None => unknown(node, "the literal is too large to be exact"),
        }
    }

    fn unary(&self, node: Node<'_>, op: &str, value: Value) -> Result<Value, Stop> {
        match (op, value) {
            ("!", v) => Ok(Value::Bool(!truthy(v))),
            ("+", v @ Value::Int { .. }) => Ok(v),
            ("-", Value::Int { value: 0, .. }) => unknown(node, "the result is -0"),
            ("-", Value::Int { value, .. }) => self.exact(node, -value),
            ("~", Value::Int { value, .. }) => self.exact(node, !to_int32(value)),
            _ => unknown(node, format!("`{op}` converts this value")),
        }
    }

    fn binary(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        let same_type = std::mem::discriminant(&l) == std::mem::discriminant(&r);
        match op {
            "===" | "!==" => {
                // Values of different types are never strictly equal.
                let equal = same_type && l == r;
                return Ok(Value::Bool(equal == (op == "===")));
            }
            "==" | "!=" if same_type || l == Value::Null || r == Value::Null => {
                // `null` loosely equals only `null` and `undefined`.
                let equal = l == r;
                return Ok(Value::Bool(equal == (op == "==")));
            }
            _ => {}
        }
        let (Value::Int { value: a, .. }, Value::Int { value: b, .. }) = (l, r) else {
            return unknown(node, format!("`{op}` converts these values"));
        };
        let value = match op {
            "<" => return Ok(Value::Bool(a < b)),
            ">" => return Ok(Value::Bool(a > b)),
            "<=" => return Ok(Value::Bool(a <= b)),
            ">=" => return Ok(Value::Bool(a >= b)),
            "+" => a + b,
            "-" => a - b,
            "*" => {
                let p = a * b;
                if p == 0 && (a < 0 || b < 0) {
                    return unknown(node, "the result is -0");
                }
                p
            }
            "/" => {
                if b == 0 {
                    return unknown(node, "dividing by zero gives Infinity or NaN");
                }
                if a % b != 0 {
                    return unknown(node, "the result is a fraction");
                }
                if a == 0 && b < 0 {
                    return unknown(node, "the result is -0");
                }
                a / b
            }
            "%" => {
                if b == 0 {
                    return unknown(node, "the remainder of dividing by zero is NaN");
                }
                let m = a % b;
                if m == 0 && a < 0 {
                    return unknown(node, "the result is -0");
                }
                m
            }
            "&" => to_int32(a) & to_int32(b),
            "|" => to_int32(a) | to_int32(b),
            "^" => to_int32(a) ^ to_int32(b),
            "<<" => to_int32(to_int32(a) << (to_uint32(b) & 31)),
            ">>" => to_int32(a) >> (to_uint32(b) & 31),
            ">>>" => to_uint32(a) >> (to_uint32(b) & 31),
            _ => return unknown(node, format!("`{op}` is not modelled")),
        };
        self.exact(node, value)
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
