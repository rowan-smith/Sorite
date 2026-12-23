//! Python prediction: a conservative interpreter over the Tree-sitter
//! syntax of the paused function (or module).
//!
//! Only exact built-in `int` (arbitrary precision, bounded), `bool` and
//! `None` are modelled. Supported: assignment and augmented assignment to
//! a local name, literals, `+ - * // % & | ^`, `/` only to prove a
//! `ZeroDivisionError`, comparisons (chained, short-circuit), `is`/`is
//! not` where identity is certain, `and`/`or` (returning an operand),
//! `not`, unary `-`/`+`, `if`/`elif`/`else`, `pass` and `return`. Proven
//! errors are reported: `ZeroDivisionError`, `TypeError` for operations on
//! `None`, `AttributeError` for a non-dunder attribute of `None`.
//!
//! Everything else stops: calls, loops, other types (including `float`,
//! `str` and subclasses), attributes, `**`, shifts, imports, `with`, `try`.

use std::collections::HashMap;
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
pub(crate) struct PythonPrediction {
    id: ProviderId,
}

impl PythonPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.python/predict"),
        }
    }
}

/// Pyright's optional-value rules: a value that may be `None` used as an
/// object, sequence, callable, iterable, operand or context manager.
const HAZARDS: &[PredictionHazard] = &[PredictionHazard {
    kind: HazardKind::Null,
    sources: &["Pyright", "basedpyright"],
    codes: &[
        "reportOptionalMemberAccess",
        "reportOptionalSubscript",
        "reportOptionalCall",
        "reportOptionalIterable",
        "reportOptionalOperand",
        "reportOptionalContextManager",
    ],
    code_prefixes: &[],
}];

impl LanguageProvider for PythonPrediction {
    fn prediction_hazards(&self) -> &'static [PredictionHazard] {
        HAZARDS
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Prediction]
    }

    /// debugpy names a value's type by `type(value).__name__` and shows
    /// `repr(value)`. Only `int`, `bool` and `NoneType` with exactly the
    /// text their built-in `repr` gives are read.
    fn prediction_value(
        &self,
        adapter_id: &str,
        type_name: Option<&str>,
        value: &str,
    ) -> Result<Value, String> {
        if adapter_id != "debugpy" {
            return Err(format!("values from {adapter_id} are not read"));
        }
        match (type_name.ok_or("the debugger gave no type")?, value) {
            ("bool", "True") => Ok(Value::Bool(true)),
            ("bool", "False") => Ok(Value::Bool(false)),
            ("NoneType", "None") => Ok(Value::Null),
            ("int", text) => parse_decimal(text)
                .map(|value| Value::Int {
                    value,
                    ty: IntType::Unbounded,
                })
                .ok_or_else(|| format!("`{text}` is not an exact integer the analysis can hold")),
            (other, _) => Err(format!("{other} is not analysed")),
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
    Return(Value, u32),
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
}

const CONTAINERS: &[&str] = &["block", "module"];

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let language: tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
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
    let Some(block) = stmt.parent() else {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    };
    if line_of(stmt) != input.line || !plain_code(block) {
        return PredictResult::unknown(
            input.line,
            "the paused line does not start a statement of a function or module",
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
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        names,
    };
    interp.rec.assume(
        "a value debugpy shows with type int, bool or NoneType is the built-in type, not a class with that name",
    );
    let end = match interp.run(block, stmt) {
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

/// The block is in a function or at module level (not a class body or a
/// lambda).
fn plain_code(block: Node<'_>) -> bool {
    let mut node = Some(block);
    while let Some(n) = node {
        match n.kind() {
            "function_definition" | "module" => return true,
            "class_definition" | "lambda" => return false,
            _ => node = n.parent(),
        }
    }
    false
}

fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

fn type_name(value: Value) -> &'static str {
    match value {
        Value::Int { .. } => "int",
        Value::Bool(_) => "bool",
        Value::Null => "NoneType",
    }
}

fn render(value: Value) -> String {
    match value {
        Value::Int { value, .. } => value.to_string(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
    }
}

fn truthy(value: Value) -> bool {
    match value {
        Value::Int { value, .. } => value != 0,
        Value::Bool(b) => b,
        Value::Null => false,
    }
}

/// `bool` takes part in arithmetic as `int`.
fn as_int(value: Value) -> Option<i128> {
    match value {
        Value::Int { value, .. } => Some(value),
        Value::Bool(b) => Some(i128::from(b)),
        Value::Null => None,
    }
}

fn int(value: i128) -> Value {
    Value::Int {
        value,
        ty: IntType::Unbounded,
    }
}

impl<'s> Interp<'s, '_> {
    fn text(&self, node: Node<'_>) -> &'s str {
        self.src.get(node.byte_range()).unwrap_or("")
    }

    fn run(&mut self, mut block: Node<'_>, stmt: Node<'_>) -> Result<PredictEnd, Stop> {
        let mut from = Some(stmt);
        loop {
            if let Flow::Return(value, line) = self.block_from(block, from)? {
                return Ok(self.returned(line, value));
            }
            if block.kind() == "module" {
                return Ok(PredictEnd::EndOfCode {
                    line: last_line_of(block),
                });
            }
            let mut outer = block.parent().expect("a block has a parent");
            match outer.kind() {
                "function_definition" => {
                    return Ok(self.returned(last_line_of(block), Value::Null));
                }
                "if_statement" | "elif_clause" | "else_clause" => {}
                "for_statement" | "while_statement" => {
                    return unknown(outer, "the loop may run again");
                }
                other => return unknown(outer, format!("`{other}` is not modelled")),
            }
            while outer.kind() != "if_statement" {
                outer = outer.parent().expect("a clause is in an if");
            }
            let container = outer.parent().expect("a statement has a parent");
            from = named_children(container)
                .into_iter()
                .skip_while(|c| *c != outer)
                .nth(1);
            block = container;
        }
    }

    fn returned(&mut self, line: u32, value: Value) -> PredictEnd {
        let text = self.rec.clip(render(value));
        PredictEnd::Returns {
            line,
            value: Some(text),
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
            "pass_statement" => Ok(Flow::Normal),
            "expression_statement" => {
                let children = named_children(node);
                let [expr] = children.as_slice() else {
                    return unknown(node, "tuples are not modelled");
                };
                match expr.kind() {
                    "assignment" => self.assignment(*expr)?,
                    "augmented_assignment" => self.augmented(*expr)?,
                    _ => {
                        self.eval(*expr, 1)?;
                    }
                }
                Ok(Flow::Normal)
            }
            "return_statement" => {
                let value = match node.named_child(0) {
                    Some(v) => self.eval(v, 1)?,
                    None => Value::Null,
                };
                let text = self.rec.clip(render(value));
                self.rec.item(
                    line_of(node),
                    node.byte_range(),
                    PredictKind::Returns(Some(text)),
                );
                Ok(Flow::Return(value, line_of(node)))
            }
            "if_statement" => self.if_statement(node),
            "for_statement" | "while_statement" => unknown(node, "loops are not followed"),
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
        // The `if`, then each `elif`, then `else`.
        let mut arms: Vec<(Option<Node<'_>>, Node<'_>, Node<'_>)> = Vec::new();
        arms.push((
            node.child_by_field_name("condition"),
            node.child_by_field_name("consequence").expect("grammar"),
            node,
        ));
        let mut cursor = node.walk();
        for clause in node.children_by_field_name("alternative", &mut cursor) {
            match clause.kind() {
                "elif_clause" => arms.push((
                    clause.child_by_field_name("condition"),
                    clause.child_by_field_name("consequence").expect("grammar"),
                    clause,
                )),
                _ => arms.push((
                    None,
                    clause.child_by_field_name("body").expect("grammar"),
                    clause,
                )),
            }
        }
        let mut chosen = None;
        for (i, (condition, body, _)) in arms.iter().enumerate() {
            let Some(condition) = condition else {
                chosen = Some((i, *body));
                break;
            };
            let value = self.eval(*condition, 1)?;
            self.budget.branch()?;
            let taken = truthy(value);
            self.rec.item(
                line_of(*condition),
                condition.byte_range(),
                PredictKind::Condition(taken),
            );
            if taken {
                chosen = Some((i, *body));
                break;
            }
        }
        for (i, (_, body, _)) in arms.iter().enumerate() {
            if chosen.is_none_or(|(c, _)| c != i) {
                // A branch whose condition was false, or after the chosen.
                self.rec.item(
                    line_of(*body),
                    body.byte_range(),
                    PredictKind::Unreachable {
                        last_line: last_line_of(*body),
                    },
                );
            }
        }
        match chosen {
            Some((_, body)) => self.run_block(body),
            None => Ok(Flow::Normal),
        }
    }

    fn assignment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to a name are modelled");
        }
        let Some(right) = node.child_by_field_name("right") else {
            // An annotation alone binds nothing.
            return Ok(());
        };
        if right.kind() == "assignment" {
            return unknown(right, "chained assignment is not modelled");
        }
        let value = self.eval(right, 1)?;
        self.set(node, left, value);
        Ok(())
    }

    fn augmented(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to a name are modelled");
        }
        let op = operator(node, self.src).unwrap_or("");
        let Some(op) = op.strip_suffix('=') else {
            return unknown(node, "unknown assignment");
        };
        let current = self.lookup(left)?;
        let value = self.eval(right, 1)?;
        let value = self.binary(node, op, current, value)?;
        self.set(node, left, value);
        Ok(())
    }

    fn set(&mut self, node: Node<'_>, name: Node<'_>, value: Value) {
        let name = self.text(name).to_owned();
        let text = self.rec.clip(render(value));
        self.rec.item(
            line_of(node),
            node.byte_range(),
            PredictKind::Assigned {
                name: name.clone(),
                value: text,
            },
        );
        self.names.insert(
            name,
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

    fn checked(&self, node: Node<'_>, value: i128) -> Result<Value, Stop> {
        if self.budget.int_fits(value) {
            Ok(int(value))
        } else {
            unknown(node, "the integer is too large to analyse")
        }
    }

    fn eval(&mut self, node: Node<'_>, depth: usize) -> Result<Value, Stop> {
        self.budget.node(depth)?;
        match node.kind() {
            "integer" => {
                let text: String = self
                    .text(node)
                    .chars()
                    .filter(|c| *c != '_')
                    .collect::<String>()
                    .to_ascii_lowercase();
                let (radix, digits) = match text.get(..2) {
                    Some("0x") => (16, &text[2..]),
                    Some("0o") => (8, &text[2..]),
                    Some("0b") => (2, &text[2..]),
                    _ => (10, text.as_str()),
                };
                match i128::from_str_radix(digits, radix) {
                    Ok(v) if !digits.starts_with(['+', '-']) => self.checked(node, v),
                    _ => unknown(node, "this literal is not modelled"),
                }
            }
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "none" => Ok(Value::Null),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                self.eval(inner, depth + 1)
            }
            "not_operator" => {
                let arg = node.child_by_field_name("argument").expect("grammar");
                Ok(Value::Bool(!truthy(self.eval(arg, depth + 1)?)))
            }
            "unary_operator" => {
                let op = operator(node, self.src).unwrap_or("");
                let arg = node.child_by_field_name("argument").expect("grammar");
                let value = self.eval(arg, depth + 1)?;
                let Some(v) = as_int(value) else {
                    return fail(
                        node,
                        format!("TypeError: bad operand type for unary {op}: 'NoneType'"),
                    );
                };
                match op {
                    "-" => self.checked(node, -v),
                    "+" => Ok(int(v)),
                    _ => unknown(node, format!("`{op}` is not modelled")),
                }
            }
            "boolean_operator" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                let l = self.eval(left, depth + 1)?;
                // `and`/`or` give one of their operands; the right one is
                // only evaluated when needed.
                let decided = if op == "and" { !truthy(l) } else { truthy(l) };
                if decided {
                    Ok(l)
                } else {
                    self.eval(right, depth + 1)
                }
            }
            "comparison_operator" => self.comparison(node, depth),
            "binary_operator" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                let l = self.eval(left, depth + 1)?;
                let r = self.eval(right, depth + 1)?;
                self.binary(node, op, l, r)
            }
            "attribute" => {
                let object = node.child_by_field_name("object").expect("grammar");
                let attribute = node.child_by_field_name("attribute").expect("grammar");
                let name = self.text(attribute);
                if !name.starts_with("__") && self.eval(object, depth + 1)? == Value::Null {
                    return fail(
                        node,
                        format!("AttributeError: 'NoneType' object has no attribute '{name}'"),
                    );
                }
                unknown(node, "attributes are not modelled")
            }
            "subscript" => {
                let value = node.child_by_field_name("value").expect("grammar");
                if self.eval(value, depth + 1)? == Value::Null {
                    return fail(node, "TypeError: 'NoneType' object is not subscriptable");
                }
                unknown(node, "subscripts are not modelled")
            }
            "call" => unknown(node, "calls are not followed"),
            "float" => unknown(node, "floating-point values are not modelled"),
            "string" | "concatenated_string" => unknown(node, "strings are not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// `a < b <= c`: each comparison in turn, stopping at the first false.
    fn comparison(&mut self, node: Node<'_>, depth: usize) -> Result<Value, Stop> {
        let operands = named_children(node);
        let mut cursor = node.walk();
        let ops: Vec<String> = node
            .children_by_field_name("operators", &mut cursor)
            .map(|op| {
                self.text(op)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        if operands.len() != ops.len() + 1 || ops.is_empty() {
            return unknown(node, "this comparison is not modelled");
        }
        let mut left = self.eval(operands[0], depth + 1)?;
        for (op, right_node) in ops.iter().zip(&operands[1..]) {
            let right = self.eval(*right_node, depth + 1)?;
            let result = self.compare(node, op, left, right)?;
            if !result {
                return Ok(Value::Bool(false));
            }
            left = right;
        }
        Ok(Value::Bool(true))
    }

    fn compare(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<bool, Stop> {
        match op {
            "is" | "is not" => {
                let same = match (l, r) {
                    (Value::Null, Value::Null) => true,
                    (Value::Null, _) | (_, Value::Null) => false,
                    (Value::Bool(a), Value::Bool(b)) => a == b,
                    (Value::Bool(_), Value::Int { .. }) | (Value::Int { .. }, Value::Bool(_)) => {
                        false
                    }
                    _ => return unknown(node, "the identity of integers is not defined"),
                };
                Ok(if op == "is" { same } else { !same })
            }
            "==" | "!=" => {
                let equal = match (as_int(l), as_int(r)) {
                    (Some(a), Some(b)) => a == b,
                    _ => l == r,
                };
                Ok(if op == "==" { equal } else { !equal })
            }
            "<" | ">" | "<=" | ">=" => {
                let (Some(a), Some(b)) = (as_int(l), as_int(r)) else {
                    return fail(
                        node,
                        format!(
                            "TypeError: '{op}' not supported between instances of '{}' and '{}'",
                            type_name(l),
                            type_name(r)
                        ),
                    );
                };
                Ok(match op {
                    "<" => a < b,
                    ">" => a > b,
                    "<=" => a <= b,
                    _ => a >= b,
                })
            }
            _ => unknown(node, format!("`{op}` is not modelled")),
        }
    }

    fn binary(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        let (Some(a), Some(b)) = (as_int(l), as_int(r)) else {
            return fail(
                node,
                format!(
                    "TypeError: unsupported operand type(s) for {op}: '{}' and '{}'",
                    type_name(l),
                    type_name(r)
                ),
            );
        };
        // `bool` with `bool` stays `bool` for the bitwise operators.
        if let (Value::Bool(x), Value::Bool(y)) = (l, r) {
            match op {
                "&" => return Ok(Value::Bool(x & y)),
                "|" => return Ok(Value::Bool(x | y)),
                "^" => return Ok(Value::Bool(x ^ y)),
                _ => {}
            }
        }
        match op {
            "+" => match a.checked_add(b) {
                Some(v) => self.checked(node, v),
                None => unknown(node, "the integer is too large to analyse"),
            },
            "-" => match a.checked_sub(b) {
                Some(v) => self.checked(node, v),
                None => unknown(node, "the integer is too large to analyse"),
            },
            "*" => match a.checked_mul(b) {
                Some(v) => self.checked(node, v),
                None => unknown(node, "the integer is too large to analyse"),
            },
            "//" | "%" => {
                if b == 0 {
                    return fail(
                        node,
                        if op == "//" {
                            "ZeroDivisionError: integer division or modulo by zero"
                        } else {
                            "ZeroDivisionError: integer modulo by zero"
                        },
                    );
                }
                // Floor division; the remainder takes the divisor's sign.
                let (Some(q), Some(rem)) = (a.checked_div(b), a.checked_rem(b)) else {
                    return unknown(node, "the integer is too large to analyse");
                };
                let q = if rem != 0 && ((rem < 0) != (b < 0)) {
                    q - 1
                } else {
                    q
                };
                let m = if rem != 0 && ((rem < 0) != (b < 0)) {
                    rem + b
                } else {
                    rem
                };
                self.checked(node, if op == "//" { q } else { m })
            }
            "/" => {
                if b == 0 {
                    return fail(node, "ZeroDivisionError: division by zero");
                }
                unknown(node, "`/` gives a float; floats are not modelled")
            }
            "&" => self.checked(node, a & b),
            "|" => self.checked(node, a | b),
            "^" => self.checked(node, a ^ b),
            _ => unknown(node, format!("`{op}` is not modelled")),
        }
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
