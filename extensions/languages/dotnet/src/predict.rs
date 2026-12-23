//! C# prediction: a conservative interpreter over the Tree-sitter syntax
//! of the paused method, local function or top-level statements.
//!
//! Modelled types: `sbyte`, `byte`, `short`, `ushort`, `int`, `uint`,
//! `long`, `ulong`, `bool`, and `null`. Supported: local declarations
//! (`var` or a primitive type), assignment, compound assignment and `++`/
//! `--` statements on locals, literals with suffixes, binary numeric
//! promotion, `+ - * / %`, `& | ^`, comparisons, `&&`/`||`, `!`, unary
//! `-`/`+`/`~`, `checked`/`unchecked` blocks and expressions,
//! `if`/`else`, `return`. Integer division truncates. Division by zero
//! throws `DivideByZeroException`; overflow throws `OverflowException` in a
//! checked context and wraps in an unchecked one; outside an explicit
//! context it follows the project's `CheckForOverflowUnderflow` when known
//! and is unknown otherwise. `MIN / -1` (and `% -1`) throws in a checked
//! context and is implementation-defined (unknown) otherwise, as the C#
//! specification says. A `null` string local proves a
//! `NullReferenceException` for a few `System.String` instance members.
//!
//! Everything else stops: calls, loops, fields, properties of non-null
//! values, `char`, floating point, `decimal`, nullable value types.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use ide_language_api::predict::{
    Budget, BuildFacts, Halt, HazardKind, IntType, PredictEnd, PredictInput, PredictKind,
    PredictResult, PredictionHazard, Recorder, Value, last_line_of, line_of, node_at_line,
    operator, parse, parse_decimal,
};
use ide_language_api::prelude::{
    CancelToken, LanguageProvider, ProviderError, ProviderId, ProviderRole,
};

#[derive(Debug)]
pub(crate) struct CSharpPrediction {
    id: ProviderId,
}

impl CSharpPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.csharp/predict"),
        }
    }
}

const SBYTE: IntType = IntType::fixed(true, 8);
const BYTE: IntType = IntType::fixed(false, 8);
const SHORT: IntType = IntType::fixed(true, 16);
const USHORT: IntType = IntType::fixed(false, 16);
const INT: IntType = IntType::fixed(true, 32);
const UINT: IntType = IntType::fixed(false, 32);
const LONG: IntType = IntType::fixed(true, 64);
const ULONG: IntType = IntType::fixed(false, 64);

fn int_type(name: &str) -> Option<IntType> {
    Some(match name {
        "sbyte" | "System.SByte" => SBYTE,
        "byte" | "System.Byte" => BYTE,
        "short" | "System.Int16" => SHORT,
        "ushort" | "System.UInt16" => USHORT,
        "int" | "System.Int32" => INT,
        "uint" | "System.UInt32" => UINT,
        "long" | "System.Int64" => LONG,
        "ulong" | "System.UInt64" => ULONG,
        _ => return None,
    })
}

/// Reference types whose `null` the analysis may hold.
const REFERENCE_TYPES: &[&str] = &["string", "System.String", "object", "System.Object"];

/// `System.String` instance members: on a `null` string they throw before
/// anything else runs (an extension member can never hide an instance
/// member).
const STRING_MEMBERS: &[&str] = &[
    "Length",
    "Trim",
    "ToUpper",
    "ToLower",
    "ToUpperInvariant",
    "ToLowerInvariant",
    "TrimStart",
    "TrimEnd",
    "GetHashCode",
    "Clone",
];

const NULL_REFERENCE: &str =
    "System.NullReferenceException: Object reference not set to an instance of an object.";
const DIVIDE_BY_ZERO: &str = "System.DivideByZeroException: Attempted to divide by zero.";
const OVERFLOW: &str = "System.OverflowException: Arithmetic operation resulted in an overflow.";

/// The C# compiler's nullable warnings and the analysers' disposal rules.
const HAZARDS: &[PredictionHazard] = &[
    PredictionHazard {
        kind: HazardKind::Null,
        sources: &[],
        // Dereference, conversion, return and argument of a possibly
        // null value.
        codes: &["CS8600", "CS8602", "CS8603", "CS8604"],
        code_prefixes: &[],
    },
    PredictionHazard {
        kind: HazardKind::Lifecycle,
        sources: &[],
        // Dispose objects before losing scope; disposable fields.
        codes: &["CA2000", "CA1001", "CA2213"],
        code_prefixes: &[],
    },
];

impl LanguageProvider for CSharpPrediction {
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
        if adapter_id != "coreclr" {
            return Err(format!("values from {adapter_id} are not read"));
        }
        let type_name = type_name.ok_or("the debugger gave no type")?;
        if matches!(type_name, "bool" | "System.Boolean") {
            return match value {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(format!("`{value}` is not a bool")),
            };
        }
        if REFERENCE_TYPES.contains(&type_name) {
            return if value == "null" {
                Ok(Value::Null)
            } else {
                Err(format!(
                    "{type_name} values other than null are not analysed"
                ))
            };
        }
        let ty = int_type(type_name).ok_or_else(|| format!("{type_name} is not analysed"))?;
        let number = parse_decimal(value).ok_or_else(|| format!("`{value}` is not a number"))?;
        let (min, max) = ty.range().ok_or("out of range")?;
        if number < min || number > max {
            return Err(format!("`{value}` does not fit {type_name}"));
        }
        Ok(Value::Int { value: number, ty })
    }

    fn predict(
        &self,
        input: &PredictInput,
        cancel: &CancelToken,
    ) -> Result<PredictResult, ProviderError> {
        Ok(predict(input, cancel))
    }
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
    Opaque(String),
    Ambiguous,
}

struct Interp<'s, 'c> {
    src: &'s str,
    budget: Budget<'c>,
    rec: Recorder,
    names: HashMap<String, Binding>,
    /// `Some(true)` checked, `Some(false)` unchecked, innermost last.
    contexts: Vec<Option<bool>>,
}

const CONTAINERS: &[&str] = &["block", "global_statement"];
const FUNCTIONS: &[&str] = &[
    "method_declaration",
    "local_function_statement",
    "constructor_declaration",
];

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let language: tree_sitter::Language = tree_sitter_c_sharp::LANGUAGE.into();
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
    if line_of(stmt) != input.line || !plain_code(container) {
        return PredictResult::unknown(
            input.line,
            "the paused line does not start a statement of a method",
        );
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
    // Explicit checked/unchecked contexts around the paused statement.
    let mut contexts = vec![default_context(input.build)];
    let mut ancestors = Vec::new();
    let mut node = stmt.parent();
    while let Some(n) = node {
        if let Some(checked) = context_of(n, src) {
            ancestors.push(Some(checked));
        }
        node = n.parent();
    }
    contexts.extend(ancestors.into_iter().rev());
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        names,
        contexts,
    };
    if input.build.overflow_checks.is_none() {
        interp.rec.assume(
            "the project's CheckForOverflowUnderflow setting is not known, so overflow outside checked or unchecked code is reported as unknown",
        );
    }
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

fn default_context(build: BuildFacts) -> Option<bool> {
    build.overflow_checks
}

/// `checked`/`unchecked` for a `checked_statement` or `checked_expression`.
fn context_of(node: Node<'_>, src: &str) -> Option<bool> {
    if !matches!(node.kind(), "checked_statement" | "checked_expression") {
        return None;
    }
    let first = node.child(0)?;
    match src.get(first.byte_range())? {
        "checked" => Some(true),
        "unchecked" => Some(false),
        _ => None,
    }
}

fn plain_code(container: Node<'_>) -> bool {
    if container.kind() == "global_statement" {
        return true;
    }
    let mut node = Some(container);
    while let Some(n) = node {
        if FUNCTIONS.contains(&n.kind()) {
            return true;
        }
        if matches!(
            n.kind(),
            "lambda_expression" | "anonymous_method_expression" | "accessor_declaration"
        ) {
            return false;
        }
        node = n.parent();
    }
    false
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

/// The type of an integer literal or constant: `int`, else `uint`,
/// `long`, `ulong`, the first that holds it.
fn literal_type(value: i128) -> Option<IntType> {
    [INT, UINT, LONG, ULONG].into_iter().find(|t| {
        t.range()
            .is_some_and(|(min, max)| (min..=max).contains(&value))
    })
}

/// Binary numeric promotion (C# specification §12.4.7.3). A literal is
/// an `int` constant, which converts to `uint`/`ulong` when non-negative.
fn promote(a: (i128, IntType), b: (i128, IntType)) -> Option<IntType> {
    let resolve = |(v, t): (i128, IntType)| {
        if t == IntType::Literal {
            literal_type(v).map(|r| (r, r == INT))
        } else {
            Some((t, false))
        }
    };
    let (ta, ca) = resolve(a)?;
    let (tb, cb) = resolve(b)?;
    let signed = |t: IntType| matches!(t, IntType::Fixed { signed: true, .. });
    let constant_fits = |value: i128, to: IntType| {
        to.range()
            .is_some_and(|(min, max)| (min..=max).contains(&value))
    };
    if ta == ULONG || tb == ULONG {
        let (other, value, constant) = if ta == ULONG {
            (tb, b.0, cb)
        } else {
            (ta, a.0, ca)
        };
        if signed(other) && !(constant && constant_fits(value, ULONG)) {
            return None;
        }
        return Some(ULONG);
    }
    if ta == LONG || tb == LONG {
        return Some(LONG);
    }
    if ta == UINT || tb == UINT {
        let (other, value, constant) = if ta == UINT {
            (tb, b.0, cb)
        } else {
            (ta, a.0, ca)
        };
        if constant && constant_fits(value, UINT) {
            return Some(UINT);
        }
        return Some(if signed(other) { LONG } else { UINT });
    }
    Some(INT)
}

impl<'s> Interp<'s, '_> {
    fn text(&self, node: Node<'_>) -> &'s str {
        self.src.get(node.byte_range()).unwrap_or("")
    }

    fn context(&self) -> Option<bool> {
        *self.contexts.last().expect("there is a context")
    }

    fn run(&mut self, mut container: Node<'_>, stmt: Node<'_>) -> Result<PredictEnd, Stop> {
        if container.kind() == "global_statement" {
            return self.top_level(container);
        }
        let mut from = Some(stmt);
        loop {
            if let Flow::Return(value, line) = self.block_from(container, from)? {
                return Ok(self.returned(line, value));
            }
            // Climb to the statement that holds this block.
            let mut outer = container;
            loop {
                let up = outer.parent().expect("a block has a parent");
                match up.kind() {
                    k if FUNCTIONS.contains(&k) => {
                        return Ok(self.returned(last_line_of(container), None));
                    }
                    "if_statement" => outer = up,
                    "checked_statement" => {
                        self.contexts.pop();
                        outer = up;
                    }
                    "block" => break,
                    "global_statement" => {
                        // Top-level statements continue after this one.
                        return self.top_level_after(up);
                    }
                    "for_statement" | "foreach_statement" | "while_statement" | "do_statement" => {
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

    /// Paused on a top-level statement: run it and the ones after.
    fn top_level(&mut self, global: Node<'_>) -> Result<PredictEnd, Stop> {
        let Some(stmt) = global.named_child(0) else {
            return unknown(global, "empty statement");
        };
        self.budget.statement()?;
        self.rec.step(line_of(stmt));
        if let Flow::Return(value, line) = self.statement(stmt)? {
            return Ok(self.returned(line, value));
        }
        self.top_level_after(global)
    }

    fn top_level_after(&mut self, global: Node<'_>) -> Result<PredictEnd, Stop> {
        let mut next = global.next_named_sibling();
        while let Some(n) = next {
            if n.kind() == "global_statement" {
                return self.top_level(n);
            }
            next = n.next_named_sibling();
        }
        Ok(PredictEnd::EndOfCode {
            line: last_line_of(global),
        })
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
            if child.kind() == "local_function_statement" {
                continue;
            }
            self.budget.statement()?;
            self.rec.step(line_of(child));
            if let flow @ Flow::Return(..) = self.statement(child)? {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn statement(&mut self, node: Node<'_>) -> Result<Flow, Stop> {
        self.budget.node(self.contexts.len())?;
        match node.kind() {
            "empty_statement" | "local_function_statement" => Ok(Flow::Normal),
            "local_declaration_statement" => {
                let declaration = named_children(node)
                    .into_iter()
                    .find(|c| c.kind() == "variable_declaration")
                    .expect("grammar");
                self.declaration(declaration)?;
                Ok(Flow::Normal)
            }
            "expression_statement" => {
                let expr = node.named_child(0).expect("grammar");
                match expr.kind() {
                    "assignment_expression" => self.assignment(expr)?,
                    "postfix_unary_expression" | "prefix_unary_expression"
                        if matches!(operator(expr, self.src), Some("++" | "--"))
                            || self.text(expr).ends_with("++")
                            || self.text(expr).ends_with("--") =>
                    {
                        self.increment(expr)?
                    }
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
            "block" => self.run_block(node),
            "checked_statement" => {
                self.contexts.push(context_of(node, self.src));
                let block = named_children(node)
                    .into_iter()
                    .find(|c| c.kind() == "block")
                    .expect("grammar");
                let flow = self.run_block(block);
                self.contexts.pop();
                flow
            }
            "for_statement" | "foreach_statement" | "while_statement" | "do_statement" => {
                unknown(node, "loops are not followed")
            }
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    fn run_block(&mut self, block: Node<'_>) -> Result<Flow, Stop> {
        let first = named_children(block).into_iter().next();
        match first {
            Some(first) => self.block_from(block, Some(first)),
            None => Ok(Flow::Normal),
        }
    }

    fn if_statement(&mut self, node: Node<'_>) -> Result<Flow, Stop> {
        let condition = node.child_by_field_name("condition").expect("grammar");
        let Value::Bool(taken) = self.eval(condition, 1)? else {
            return unknown(condition, "the condition is not a bool");
        };
        self.budget.branch()?;
        self.rec.item(
            line_of(condition),
            condition.byte_range(),
            PredictKind::Condition(taken),
        );
        let consequence = node.child_by_field_name("consequence").expect("grammar");
        let alternative = node.child_by_field_name("alternative");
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
            Some(n) if n.kind() == "block" => self.run_block(n),
            Some(n) => {
                self.budget.statement()?;
                self.rec.step(line_of(n));
                self.statement(n)
            }
        }
    }

    fn declaration(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let ty = node.child_by_field_name("type").expect("grammar");
        let ty_text = self.text(ty);
        for declarator in named_children(node)
            .into_iter()
            .filter(|c| c.kind() == "variable_declarator")
        {
            let name_node = declarator.child_by_field_name("name").expect("grammar");
            let name = self.text(name_node).to_owned();
            let init = named_children(declarator)
                .into_iter()
                .find(|c| *c != name_node && c.kind() != "bracketed_argument_list");
            let Some(init) = init else {
                self.names
                    .insert(name, Binding::Opaque("not assigned yet".into()));
                continue;
            };
            let value = self.eval(init, 1)?;
            let value = match (ty.kind(), value) {
                (
                    "implicit_type",
                    Value::Int {
                        value: v,
                        ty: IntType::Literal,
                    },
                ) => match literal_type(v) {
                    Some(t) => Value::Int { value: v, ty: t },
                    None => return unknown(init, "the literal is too large"),
                },
                ("implicit_type", Value::Null) => return unknown(init, "`var` cannot be null"),
                ("implicit_type", v) => v,
                (_, v) => self.convert(init, ty_text, v)?,
            };
            self.set(declarator, &name, value);
        }
        Ok(())
    }

    /// Implicit conversion of `value` to the declared type `to`.
    fn convert(&self, at: Node<'_>, to: &str, value: Value) -> Result<Value, Stop> {
        match (to, value) {
            ("bool", Value::Bool(_)) => Ok(value),
            (t, Value::Null) if REFERENCE_TYPES.contains(&t) => Ok(value),
            (t, Value::Int { value: v, ty: from }) => {
                let Some(target) = int_type(t) else {
                    return unknown(at, format!("`{t}` is not modelled"));
                };
                let (min, max) = target.range().expect("fixed");
                let widening = match (from, target) {
                    (IntType::Literal, _) => (min..=max).contains(&v),
                    (
                        IntType::Fixed {
                            signed: fs,
                            bits: fb,
                        },
                        IntType::Fixed {
                            signed: ts,
                            bits: tb,
                        },
                    ) => (fs == ts && fb <= tb) || (!fs && ts && fb < tb),
                    _ => false,
                };
                if widening {
                    Ok(Value::Int {
                        value: v,
                        ty: target,
                    })
                } else {
                    unknown(at, "this conversion needs a cast")
                }
            }
            _ => unknown(at, format!("`{to}` is not modelled")),
        }
    }

    fn assignment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to locals are modelled");
        }
        let op = operator(node, self.src).unwrap_or("=");
        let current = self.lookup(left)?;
        let mut value = self.eval(right, 1)?;
        if op != "=" {
            let Some(op) = op.strip_suffix('=') else {
                return unknown(node, "unknown assignment");
            };
            if matches!(op, "??" | "<<" | ">>" | ">>>") {
                return unknown(node, format!("`{op}=` is not modelled"));
            }
            value = self.binary(node, op, current, value)?;
            // Compound assignment converts back to the variable's type
            // (§12.21.4): the result is wrapped or checked like a cast.
            if let (Value::Int { ty, .. }, Value::Int { value: v, .. }) = (current, value) {
                value = self.narrow(node, v, ty)?;
            }
        } else {
            let to = match current {
                Value::Int { ty, .. } => ty,
                _ => IntType::Literal,
            };
            value = match (current, value) {
                (Value::Int { .. }, Value::Int { value: v, ty: from }) => {
                    let ok = from == to
                        || (from == IntType::Literal
                            && to
                                .range()
                                .is_some_and(|(min, max)| (min..=max).contains(&v)));
                    if !ok {
                        return unknown(right, "this conversion is not modelled");
                    }
                    Value::Int { value: v, ty: to }
                }
                (Value::Bool(_), Value::Bool(_)) => value,
                (Value::Null, Value::Null) => value,
                _ => return unknown(right, "this conversion is not modelled"),
            };
        }
        let name = self.text(left).to_owned();
        self.set(node, &name, value);
        Ok(())
    }

    fn increment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let operand = node.named_child(0).expect("grammar");
        if operand.kind() != "identifier" {
            return unknown(operand, "only locals are modelled");
        }
        let current = self.lookup(operand)?;
        let Value::Int { value, ty } = current else {
            return unknown(node, "not an integer");
        };
        let delta = if self.text(node).contains("++") {
            1
        } else {
            -1
        };
        let next = self.narrow(node, value + delta, ty)?;
        let name = self.text(operand).to_owned();
        self.set(node, &name, next);
        Ok(())
    }

    /// Fit `v` into `ty` under the current overflow context.
    fn narrow(&self, node: Node<'_>, v: i128, ty: IntType) -> Result<Value, Stop> {
        let Some((min, max)) = ty.range() else {
            return unknown(node, "not modelled");
        };
        if (min..=max).contains(&v) {
            return Ok(Value::Int { value: v, ty });
        }
        match self.context() {
            Some(true) => fail(node, OVERFLOW),
            Some(false) => Ok(Value::Int {
                value: ty.wrap(v).expect("fixed"),
                ty,
            }),
            None => unknown(
                node,
                "this overflows; whether it throws depends on CheckForOverflowUnderflow",
            ),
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
            Some(Binding::Opaque(why)) => unknown(node, format!("`{name}`: {why}")),
            Some(Binding::Ambiguous) => {
                unknown(node, format!("the debugger shows more than one `{name}`"))
            }
            None => unknown(node, format!("`{name}` is not a local of this frame")),
        }
    }

    fn eval(&mut self, node: Node<'_>, depth: usize) -> Result<Value, Stop> {
        self.budget.node(depth)?;
        match node.kind() {
            "integer_literal" => self.integer(node),
            "boolean_literal" => Ok(Value::Bool(self.text(node) == "true")),
            "null_literal" => Ok(Value::Null),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                self.eval(inner, depth + 1)
            }
            "checked_expression" => {
                self.contexts.push(context_of(node, self.src));
                let inner = node.named_child(0).expect("grammar");
                let value = self.eval(inner, depth + 1);
                self.contexts.pop();
                value
            }
            "prefix_unary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let operand = node.named_child(0).expect("grammar");
                let value = self.eval(operand, depth + 1)?;
                self.unary(node, op, value)
            }
            "binary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                if op == "&&" || op == "||" {
                    let Value::Bool(l) = self.eval(left, depth + 1)? else {
                        return unknown(left, "not a bool");
                    };
                    if (op == "&&" && !l) || (op == "||" && l) {
                        return Ok(Value::Bool(l));
                    }
                    let Value::Bool(r) = self.eval(right, depth + 1)? else {
                        return unknown(right, "not a bool");
                    };
                    return Ok(Value::Bool(r));
                }
                let l = self.eval(left, depth + 1)?;
                let r = self.eval(right, depth + 1)?;
                self.binary(node, op, l, r)
            }
            "member_access_expression" => {
                let object = node.child_by_field_name("expression").expect("grammar");
                let name = node
                    .child_by_field_name("name")
                    .map(|n| self.text(n))
                    .unwrap_or("");
                if object.kind() == "identifier"
                    && STRING_MEMBERS.contains(&name)
                    && self.null_string(object)
                {
                    return fail(node, NULL_REFERENCE);
                }
                unknown(node, "members are not modelled")
            }
            "invocation_expression" => {
                // `s.Trim()` on a null string throws before the call.
                if let Some(function) = node.child_by_field_name("function")
                    && function.kind() == "member_access_expression"
                    && node
                        .child_by_field_name("arguments")
                        .is_some_and(|a| a.named_child_count() == 0)
                {
                    let object = function.child_by_field_name("expression").expect("grammar");
                    let name = function
                        .child_by_field_name("name")
                        .map(|n| self.text(n))
                        .unwrap_or("");
                    if object.kind() == "identifier"
                        && STRING_MEMBERS.contains(&name)
                        && self.null_string(object)
                    {
                        return fail(node, NULL_REFERENCE);
                    }
                }
                unknown(node, "calls are not followed")
            }
            "conditional_access_expression" => {
                let object = node.named_child(0).expect("grammar");
                if self.eval(object, depth + 1)? == Value::Null {
                    return Ok(Value::Null);
                }
                unknown(node, "members are not modelled")
            }
            "real_literal" => unknown(node, "floating-point values are not modelled"),
            "string_literal" | "interpolated_string_expression" | "verbatim_string_literal" => {
                unknown(node, "strings are not modelled")
            }
            "cast_expression" => unknown(node, "casts are not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// The identifier is a local observed as a `null` reference.
    fn null_string(&mut self, node: Node<'_>) -> bool {
        matches!(
            self.names.get(self.text(node)),
            Some(Binding::Known {
                value: Value::Null,
                ..
            })
        ) && self.lookup(node).is_ok()
    }

    fn integer(&self, node: Node<'_>) -> Result<Value, Stop> {
        let text: String = self
            .text(node)
            .chars()
            .filter(|c| *c != '_')
            .collect::<String>()
            .to_ascii_lowercase();
        let (radix, body) = match text.get(..2) {
            Some("0x") => (16, &text[2..]),
            Some("0b") => (2, &text[2..]),
            _ => (10, text.as_str()),
        };
        let end = body
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(body.len());
        let (digits, suffix) = body.split_at(end);
        let Ok(value) = i128::from_str_radix(digits, radix) else {
            return unknown(node, "the literal is too large");
        };
        // §6.4.5.3: the first type of the suffix's list that holds it.
        let candidates: &[IntType] = match suffix {
            "" => {
                return Ok(Value::Int {
                    value,
                    ty: IntType::Literal,
                });
            }
            "u" => &[UINT, ULONG],
            "l" => &[LONG, ULONG],
            "ul" | "lu" => &[ULONG],
            _ => return unknown(node, format!("`{suffix}` is not modelled")),
        };
        match candidates
            .iter()
            .find(|t| t.range().is_some_and(|(_, max)| value <= max))
        {
            Some(ty) => Ok(Value::Int { value, ty: *ty }),
            None => unknown(node, "the literal is too large"),
        }
    }

    fn unary(&self, node: Node<'_>, op: &str, value: Value) -> Result<Value, Stop> {
        match (op, value) {
            ("!", Value::Bool(b)) => Ok(Value::Bool(!b)),
            (
                "-",
                Value::Int {
                    value: v,
                    ty: IntType::Literal,
                },
            ) => Ok(Value::Int {
                value: -v,
                ty: IntType::Literal,
            }),
            ("+" | "-" | "~", Value::Int { value: v, ty }) => {
                // Unary promotion: small types become int, uint negates
                // as long; ulong cannot be negated.
                let promoted = match ty {
                    t if t == UINT && op == "-" => LONG,
                    t if t == UINT || t == LONG || t == ULONG => t,
                    _ => INT,
                };
                if promoted == ULONG && op == "-" {
                    return unknown(node, "a ulong cannot be negated");
                }
                match op {
                    "+" => Ok(Value::Int {
                        value: v,
                        ty: promoted,
                    }),
                    "-" => self.narrow(node, -v, promoted),
                    _ => {
                        let r = match promoted {
                            IntType::Fixed { signed: true, .. } => !v,
                            _ => promoted.range().expect("fixed").1 - v,
                        };
                        Ok(Value::Int {
                            value: r,
                            ty: promoted,
                        })
                    }
                }
            }
            _ => unknown(node, format!("`{op}` on this value is not modelled")),
        }
    }

    fn binary(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        let comparison = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        match (l, r) {
            (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(match op {
                "==" => a == b,
                "!=" => a != b,
                "&" => a & b,
                "|" => a | b,
                "^" => a ^ b,
                _ => return unknown(node, format!("`{op}` on bool is not valid")),
            })),
            (Value::Null, Value::Null) if op == "==" || op == "!=" => Ok(Value::Bool(op == "==")),
            (Value::Null, Value::Int { .. } | Value::Bool(_))
            | (Value::Int { .. } | Value::Bool(_), Value::Null)
                if op == "==" || op == "!=" =>
            {
                // A value type is never null (lifted comparison).
                Ok(Value::Bool(op == "!="))
            }
            (Value::Int { value: a, ty: ta }, Value::Int { value: b, ty: tb }) => {
                let both_constant = ta == IntType::Literal && tb == IntType::Literal;
                let Some(ty) = promote((a, ta), (b, tb)) else {
                    return unknown(node, "these operand types do not combine without a cast");
                };
                if comparison {
                    return Ok(Value::Bool(match op {
                        "==" => a == b,
                        "!=" => a != b,
                        "<" => a < b,
                        ">" => a > b,
                        "<=" => a <= b,
                        _ => a >= b,
                    }));
                }
                let (min, _) = ty.range().expect("fixed");
                let result = match op {
                    "+" | "-" | "*" => {
                        let r = match op {
                            "+" => a.checked_add(b),
                            "-" => a.checked_sub(b),
                            _ => a.checked_mul(b),
                        };
                        match r {
                            Some(r) => r,
                            None => return unknown(node, "too large to analyse"),
                        }
                    }
                    "/" | "%" => {
                        if b == 0 {
                            return fail(node, DIVIDE_BY_ZERO);
                        }
                        if a == min && b == -1 && min < 0 {
                            return match self.context() {
                                Some(true) => fail(node, OVERFLOW),
                                _ => unknown(
                                    node,
                                    "MIN / -1 is implementation-defined outside a checked context",
                                ),
                            };
                        }
                        if op == "/" { a / b } else { a % b }
                    }
                    "&" => a & b,
                    "|" => a | b,
                    "^" => a ^ b,
                    _ => return unknown(node, format!("`{op}` is not modelled")),
                };
                if both_constant {
                    // A constant expression: overflow is a compile error.
                    return match literal_type(result) {
                        Some(_)
                            if ty
                                .range()
                                .is_some_and(|(lo, hi)| (lo..=hi).contains(&result)) =>
                        {
                            Ok(Value::Int {
                                value: result,
                                ty: IntType::Literal,
                            })
                        }
                        _ => unknown(node, "this constant overflows"),
                    };
                }
                self.narrow(node, result, ty)
            }
            _ => unknown(node, "these operand types are not modelled"),
        }
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
