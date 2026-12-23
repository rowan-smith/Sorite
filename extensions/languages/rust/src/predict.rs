//! Rust prediction: a conservative interpreter over the Tree-sitter syntax
//! of the paused function.
//!
//! Supported: `let` with an identifier pattern (and optional primitive
//! integer or `bool` annotation), assignment and compound assignment to
//! locals, integer and boolean literals (with suffixes and `0x`/`0o`/`0b`),
//! `+ - * / %`, `& | ^`, comparisons, `&&`/`||` (short-circuit), unary `-`
//! and `!`, `if`/`else if`/`else` statements, `return` and the function's
//! tail expression. Integer width and signedness come from the debugger's
//! type names; overflow follows the build's `overflow-checks` when known,
//! and is unknown otherwise. Division truncates; division or remainder by
//! zero and `MIN / -1` panic in every build.
//!
//! Everything else stops the prediction: calls, macros, loops, fields,
//! references, casts, shifts, `Option` and other enums, pattern matching.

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
pub(crate) struct RustPrediction {
    id: ProviderId,
}

impl RustPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.rust/predict"),
        }
    }
}

/// lldb without Rust support names Rust integers by their C equivalents
/// (`i32` is `int`, `usize` is `unsigned long` on 64-bit targets); a
/// debugger with Rust support uses Rust names. 8-bit integers are shown as
/// C characters (`'\xc8'`) and are refused.
fn lldb_int_type(name: &str) -> Option<IntType> {
    let pointer = u8::try_from(usize::BITS).ok()?;
    Some(match name {
        "i16" | "short" => IntType::fixed(true, 16),
        "u16" | "unsigned short" => IntType::fixed(false, 16),
        "i32" | "int" => IntType::fixed(true, 32),
        "u32" | "unsigned int" => IntType::fixed(false, 32),
        "i64" | "long" | "long long" => IntType::fixed(true, 64),
        "u64" | "unsigned long" | "unsigned long long" => IntType::fixed(false, 64),
        "i128" | "__int128" => IntType::fixed(true, 128),
        "u128" | "unsigned __int128" => IntType::fixed(false, 128),
        "isize" => IntType::fixed(true, pointer),
        "usize" => IntType::fixed(false, pointer),
        "i8" => IntType::fixed(true, 8),
        "u8" => IntType::fixed(false, 8),
        _ => return None,
    })
}

/// A Rust primitive type name in source.
fn source_int_type(name: &str) -> Option<IntType> {
    let pointer = u8::try_from(usize::BITS).ok()?;
    Some(match name {
        "i8" => IntType::fixed(true, 8),
        "u8" => IntType::fixed(false, 8),
        "i16" => IntType::fixed(true, 16),
        "u16" => IntType::fixed(false, 16),
        "i32" => IntType::fixed(true, 32),
        "u32" => IntType::fixed(false, 32),
        "i64" => IntType::fixed(true, 64),
        "u64" => IntType::fixed(false, 64),
        "i128" => IntType::fixed(true, 128),
        "u128" => IntType::fixed(false, 128),
        "isize" => IntType::fixed(true, pointer),
        "usize" => IntType::fixed(false, pointer),
        _ => return None,
    })
}

/// rustc's deny-by-default lints for operations that always panic.
const HAZARDS: &[PredictionHazard] = &[PredictionHazard {
    kind: HazardKind::Exception,
    sources: &["rustc"],
    codes: &["unconditional_panic", "arithmetic_overflow"],
    code_prefixes: &[],
}];

impl LanguageProvider for RustPrediction {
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
        if adapter_id != "lldb-dap" {
            return Err(format!("values from {adapter_id} are not read"));
        }
        let type_name = type_name.ok_or("the debugger gave no type")?;
        if type_name == "bool" {
            return match value {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(format!("`{value}` is not a bool")),
            };
        }
        let ty = lldb_int_type(type_name).ok_or_else(|| format!("{type_name} is not analysed"))?;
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

/// Why evaluation stopped.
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
    /// The block ended with this tail value (at this line).
    Tail(Value, u32),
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
    scopes: Vec<HashMap<String, Binding>>,
    build: BuildFacts,
}

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let language: tree_sitter::Language = tree_sitter_rust::LANGUAGE.into();
    let tree = match parse(&input.source, &language, &input.limits) {
        Ok(tree) => tree,
        Err(why) => return PredictResult::unknown(input.line, why),
    };
    let src: &str = &input.source;
    let Some(start) = node_at_line(&tree, src, input.line) else {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    };
    // The statement: the ancestor that is a child of a block.
    let mut stmt = start;
    while stmt.parent().is_some_and(|p| p.kind() != "block") {
        stmt = stmt.parent().expect("checked");
    }
    let Some(block) = stmt.parent() else {
        return PredictResult::unknown(input.line, "the paused line is not inside a function");
    };
    if line_of(stmt) != input.line || !inside_function(block) {
        return PredictResult::unknown(
            input.line,
            "the paused line does not start a statement of a function",
        );
    }

    let mut scope = HashMap::new();
    for local in &input.locals {
        let binding = if scope.contains_key(&local.name) {
            Binding::Ambiguous
        } else {
            Binding::Known {
                value: local.value,
                origin: Some(local.origin.clone()),
            }
        };
        scope.insert(local.name.clone(), binding);
    }
    for opaque in &input.opaque {
        let binding = if scope.contains_key(&opaque.name) {
            Binding::Ambiguous
        } else {
            Binding::Opaque(opaque.why.clone())
        };
        scope.insert(opaque.name.clone(), binding);
    }
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        scopes: vec![scope, HashMap::new()],
        build: input.build,
    };
    if input.build.overflow_checks.is_none() {
        interp
            .rec
            .assume("overflow-checks is not known, so arithmetic overflow is reported as unknown");
    }
    if [32, 64].contains(&usize::BITS) {
        interp.rec.assume(&format!(
            "usize and isize are {} bits, as on this computer",
            usize::BITS
        ));
    }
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

/// Whether `block` is (inside) the body of a function, not a closure or
/// a constant's initializer.
fn inside_function(block: Node<'_>) -> bool {
    let mut node = Some(block);
    while let Some(n) = node {
        match n.kind() {
            "function_item" => return true,
            "closure_expression" | "const_item" | "static_item" | "async_block" => return false,
            _ => node = n.parent(),
        }
    }
    false
}

fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| !matches!(c.kind(), "line_comment" | "block_comment"))
        .collect()
}

impl<'s> Interp<'s, '_> {
    fn text(&self, node: Node<'_>) -> &'s str {
        self.src.get(node.byte_range()).unwrap_or("")
    }

    /// Run the rest of `block` from `stmt`, then the code after each
    /// enclosing block, until the function returns or something stops it.
    fn run(&mut self, mut block: Node<'_>, stmt: Node<'_>) -> Result<PredictEnd, Stop> {
        let mut from = Some(stmt);
        loop {
            let flow = self.block_from(block, from)?;
            self.scopes.pop();
            let parent = block.parent().expect("a block has a parent");
            let tail = match flow {
                Flow::Return(value, line) => return Ok(self.returned(line, value)),
                Flow::Tail(value, line) => Some((value, line)),
                Flow::Normal => None,
            };
            if parent.kind() == "function_item" {
                return Ok(match tail {
                    Some((value, line)) => self.returned(line, Some(value)),
                    None => self.returned(last_line_of(block), None),
                });
            }
            // Climb to the statement of the enclosing block.
            let mut outer = block;
            while let Some(up) = outer.parent().filter(|p| p.kind() != "block") {
                match up.kind() {
                    "if_expression" | "else_clause" | "expression_statement" => outer = up,
                    "loop_expression" | "while_expression" | "for_expression" => {
                        return unknown(up, "the loop may run again");
                    }
                    other => return unknown(up, format!("`{other}` is not modelled")),
                }
            }
            let Some(enclosing) = outer.parent() else {
                return unknown(block, "the code outside this block is not a function");
            };
            let siblings = named_children(enclosing);
            let is_tail = outer.kind() != "expression_statement" && siblings.last() == Some(&outer);
            if is_tail
                && enclosing
                    .parent()
                    .is_some_and(|p| p.kind() == "function_item")
            {
                // The `if` is the function's value.
                return Ok(match tail {
                    Some((value, line)) => self.returned(line, Some(value)),
                    None => self.returned(last_line_of(enclosing), None),
                });
            }
            if is_tail && tail.is_some() {
                return unknown(outer, "a block's value is not modelled");
            }
            from = siblings.into_iter().skip_while(|c| *c != outer).nth(1);
            block = enclosing;
            self.scopes.push(HashMap::new());
            if from.is_none() {
                // `outer` was the last statement: this block ends too.
                let parent = block.parent().expect("a block has a parent");
                if parent.kind() == "function_item" {
                    self.scopes.pop();
                    return Ok(self.returned(last_line_of(block), None));
                }
                // Continue climbing with an empty run of this block.
            }
        }
    }

    fn returned(&mut self, line: u32, value: Option<Value>) -> PredictEnd {
        let rendered = value.map(|v| self.rec.clip(render(v)));
        if let Some(text) = &rendered {
            self.rec
                .item(line, 0..0, PredictKind::Returns(Some(text.clone())));
        }
        PredictEnd::Returns {
            line,
            value: rendered,
        }
    }

    /// Run `block`'s statements starting at `from` (none when `None`).
    fn block_from(&mut self, block: Node<'_>, from: Option<Node<'_>>) -> Result<Flow, Stop> {
        let children = named_children(block);
        let start = match from {
            Some(stmt) => children.iter().position(|c| *c == stmt).unwrap_or(0),
            None => children.len(),
        };
        let count = children.len();
        for (i, child) in children.into_iter().enumerate().skip(start) {
            let tail = i + 1 == count;
            if child.kind().ends_with("_item") {
                // Nested declarations do not run.
                continue;
            }
            self.budget.statement()?;
            self.rec.step(line_of(child));
            let flow = match child.kind() {
                "let_declaration" => {
                    self.let_declaration(child)?;
                    Flow::Normal
                }
                "expression_statement" => match child.named_child(0) {
                    Some(expr) => match self.statement_expression(expr)? {
                        // `if …;` discards the branch's value; without the
                        // `;` at the end of a block it is the block's value.
                        Flow::Tail(..) if self.text(child).trim_end().ends_with(';') || !tail => {
                            Flow::Normal
                        }
                        flow => flow,
                    },
                    None => Flow::Normal,
                },
                "empty_statement" => Flow::Normal,
                "if_expression" | "block" | "return_expression" | "loop_expression"
                | "while_expression" | "for_expression" | "match_expression" => {
                    self.statement_expression(child)?
                }
                _ if tail => Flow::Tail(self.eval(child, 1)?, line_of(child)),
                other => return unknown(child, format!("`{other}` is not modelled")),
            };
            match flow {
                Flow::Return(..) => return Ok(flow),
                Flow::Tail(..) if tail => return Ok(flow),
                _ => {}
            }
        }
        Ok(Flow::Normal)
    }

    /// Run a nested block from its top.
    fn enter(&mut self, block: Node<'_>) -> Result<Flow, Stop> {
        self.budget.node(self.scopes.len())?;
        self.scopes.push(HashMap::new());
        let first = named_children(block).into_iter().next();
        let flow = match first {
            Some(first) => self.block_from(block, Some(first)),
            None => Ok(Flow::Normal),
        };
        self.scopes.pop();
        flow
    }

    /// An expression used as a statement.
    fn statement_expression(&mut self, expr: Node<'_>) -> Result<Flow, Stop> {
        match expr.kind() {
            "assignment_expression" => {
                self.assign(expr, None)?;
                Ok(Flow::Normal)
            }
            "compound_assignment_expr" => {
                let op = operator(expr, self.src).unwrap_or("");
                let Some(op) = op.strip_suffix('=') else {
                    return unknown(expr, "unknown assignment");
                };
                self.assign(expr, Some(op))?;
                Ok(Flow::Normal)
            }
            "return_expression" => {
                let value = match expr.named_child(0) {
                    Some(value) => Some(self.eval(value, 1)?),
                    None => None,
                };
                Ok(Flow::Return(value, line_of(expr)))
            }
            "if_expression" => self.if_statement(expr),
            "block" => self.enter(expr),
            "loop_expression" | "while_expression" | "for_expression" => {
                unknown(expr, "loops are not followed")
            }
            "match_expression" => unknown(expr, "`match` is not modelled"),
            _ => {
                self.eval(expr, 1)?;
                Ok(Flow::Normal)
            }
        }
    }

    fn if_statement(&mut self, node: Node<'_>) -> Result<Flow, Stop> {
        let condition = node.child_by_field_name("condition").expect("grammar");
        if condition.kind() == "let_condition" || condition.kind() == "let_chain" {
            return unknown(condition, "pattern matching is not modelled");
        }
        let value = self.eval(condition, 1)?;
        let Value::Bool(taken) = value else {
            return unknown(condition, "the condition is not a bool");
        };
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
            Some(n) if n.kind() == "if_expression" => self.if_statement(n),
            Some(block) => self.enter(block),
        }
    }

    fn let_declaration(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let pattern = node.child_by_field_name("pattern").expect("grammar");
        if pattern.kind() != "identifier" {
            return unknown(pattern, "destructuring is not modelled");
        }
        let mut cursor = node.walk();
        if node
            .children(&mut cursor)
            .any(|c| c.kind() == "else_clause")
        {
            return unknown(node, "`let … else` is not modelled");
        }
        let name = self.text(pattern).to_owned();
        let Some(value_node) = node.child_by_field_name("value") else {
            // Declared, assigned later.
            self.bind(name, Binding::Opaque("not assigned yet".into()));
            return Ok(());
        };
        let mut value = self.eval(value_node, 1)?;
        if let Some(ty) = node.child_by_field_name("type") {
            value = self.annotate(ty, value, value_node)?;
        }
        self.record(node, &name, value);
        self.bind(
            name,
            Binding::Known {
                value,
                origin: None,
            },
        );
        Ok(())
    }

    /// Apply a `let` type annotation.
    fn annotate(&self, ty: Node<'_>, value: Value, at: Node<'_>) -> Result<Value, Stop> {
        let name = self.text(ty);
        match (name, value) {
            ("bool", Value::Bool(_)) => Ok(value),
            (_, Value::Int { value: v, ty: from }) => {
                let Some(to) = source_int_type(name) else {
                    return unknown(ty, format!("`{name}` is not modelled"));
                };
                if from != IntType::Literal && from != to {
                    return unknown(at, "mismatched integer types");
                }
                let (min, max) = to.range().ok_or(()).or_else(|_| unknown(ty, "u128"))?;
                if v < min || v > max {
                    return unknown(at, format!("the literal does not fit {name}"));
                }
                Ok(Value::Int { value: v, ty: to })
            }
            _ => unknown(ty, format!("`{name}` is not modelled")),
        }
    }

    fn assign(&mut self, node: Node<'_>, op: Option<&str>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to locals are modelled");
        }
        let name = self.text(left).to_owned();
        let current = self.lookup(left)?;
        let mut value = self.eval(right, 1)?;
        if let Some(op) = op {
            value = self.binary(node, op, current, value)?;
        }
        let value = match (current, value) {
            (Value::Int { ty: to, .. }, Value::Int { value: v, ty: from }) => {
                if from == IntType::Literal || to == IntType::Literal {
                    let ty = if to == IntType::Literal { from } else { to };
                    if let Some((min, max)) = ty.range()
                        && (v < min || v > max)
                    {
                        return unknown(right, "the literal does not fit the variable");
                    }
                    Value::Int { value: v, ty }
                } else if from == to {
                    value
                } else {
                    return unknown(right, "mismatched integer types");
                }
            }
            (Value::Bool(_), Value::Bool(_)) => value,
            _ => return unknown(right, "mismatched types"),
        };
        self.record(node, &name, value);
        // Assign in the scope that holds it.
        for scope in self.scopes.iter_mut().rev() {
            if let Some(slot) = scope.get_mut(&name) {
                *slot = Binding::Known {
                    value,
                    origin: None,
                };
                break;
            }
        }
        Ok(())
    }

    fn record(&mut self, node: Node<'_>, name: &str, value: Value) {
        let rendered = self.rec.clip(render(value));
        self.rec.item(
            line_of(node),
            node.byte_range(),
            PredictKind::Assigned {
                name: name.to_owned(),
                value: rendered,
            },
        );
    }

    fn bind(&mut self, name: String, binding: Binding) {
        self.scopes
            .last_mut()
            .expect("there is a scope")
            .insert(name, binding);
    }

    fn lookup(&mut self, node: Node<'_>) -> Result<Value, Stop> {
        let name = self.text(node);
        let binding = self.scopes.iter().rev().find_map(|s| s.get(name)).cloned();
        match binding {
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
            Some(Binding::Ambiguous) => unknown(
                node,
                format!("the debugger shows more than one `{name}` (shadowed)"),
            ),
            None => unknown(node, format!("`{name}` is not a local of this frame")),
        }
    }

    fn eval(&mut self, node: Node<'_>, depth: usize) -> Result<Value, Stop> {
        self.budget.node(depth)?;
        match node.kind() {
            "integer_literal" => self.integer(node),
            "boolean_literal" => Ok(Value::Bool(self.text(node) == "true")),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                self.eval(inner, depth + 1)
            }
            "unary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let operand = node.named_child(0).expect("grammar");
                match op {
                    "-" => {
                        let v = self.eval(operand, depth + 1)?;
                        self.negate(node, v)
                    }
                    "!" => match self.eval(operand, depth + 1)? {
                        Value::Bool(b) => Ok(Value::Bool(!b)),
                        Value::Int { value, ty } => match ty {
                            IntType::Fixed { signed: true, .. } => {
                                Ok(Value::Int { value: !value, ty })
                            }
                            IntType::Fixed { signed: false, .. } => {
                                let (_, max) =
                                    ty.range().ok_or(()).or_else(|_| unknown(node, "u128"))?;
                                Ok(Value::Int {
                                    value: max - value,
                                    ty,
                                })
                            }
                            _ => unknown(node, "the integer type is inferred"),
                        },
                        Value::Null => unknown(node, "not modelled"),
                    },
                    "*" => unknown(node, "dereferencing is not modelled"),
                    _ => unknown(node, format!("`{op}` is not modelled")),
                }
            }
            "binary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                if op == "&&" || op == "||" {
                    let Value::Bool(l) = self.eval(left, depth + 1)? else {
                        return unknown(left, "not a bool");
                    };
                    // Short circuit: the right side does not run.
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
            "call_expression" => unknown(node, "calls are not followed"),
            "macro_invocation" => unknown(node, "macros are not followed"),
            "field_expression" => unknown(node, "field access is not modelled"),
            "index_expression" => unknown(node, "indexing is not modelled"),
            "reference_expression" => unknown(node, "references are not modelled"),
            "type_cast_expression" => unknown(node, "casts are not modelled"),
            "if_expression" => unknown(node, "`if` used as a value is not modelled"),
            "scoped_identifier" => unknown(node, "paths (enums, constants) are not modelled"),
            "float_literal" => unknown(node, "floating-point values are not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    fn integer(&self, node: Node<'_>) -> Result<Value, Stop> {
        let text: String = self.text(node).chars().filter(|c| *c != '_').collect();
        let (radix, body) = match text.get(..2) {
            Some("0x") => (16, &text[2..]),
            Some("0o") => (8, &text[2..]),
            Some("0b") => (2, &text[2..]),
            _ => (10, text.as_str()),
        };
        let digits_end = body
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(body.len());
        let (digits, suffix) = body.split_at(digits_end);
        let Ok(value) = i128::from_str_radix(digits, radix) else {
            return unknown(node, "the literal is too large");
        };
        if suffix.is_empty() {
            return Ok(Value::Int {
                value,
                ty: IntType::Literal,
            });
        }
        let Some(ty) = source_int_type(suffix) else {
            return unknown(node, format!("`{suffix}` is not modelled"));
        };
        match ty.range() {
            Some((_, max)) if value <= max => Ok(Value::Int { value, ty }),
            _ => unknown(node, "the literal does not fit its type"),
        }
    }

    fn negate(&mut self, node: Node<'_>, v: Value) -> Result<Value, Stop> {
        match v {
            Value::Int {
                value,
                ty: IntType::Literal,
            } => Ok(Value::Int {
                value: -value,
                ty: IntType::Literal,
            }),
            Value::Int {
                value,
                ty: ty @ IntType::Fixed { signed: true, .. },
            } => self.fit(node, -value, ty, "negate"),
            _ => unknown(node, "negation of this type is not modelled"),
        }
    }

    /// Check an arithmetic result against its type, per the build's
    /// overflow mode.
    fn fit(&mut self, node: Node<'_>, value: i128, ty: IntType, verb: &str) -> Result<Value, Stop> {
        let Some((min, max)) = ty.range() else {
            return unknown(node, "this integer type is not modelled");
        };
        if (min..=max).contains(&value) {
            return Ok(Value::Int { value, ty });
        }
        match self.build.overflow_checks {
            Some(true) => fail(node, format!("attempt to {verb} with overflow")),
            Some(false) => match ty.wrap(value) {
                Some(value) => Ok(Value::Int { value, ty }),
                None => unknown(node, "128-bit overflow is not modelled"),
            },
            None => unknown(
                node,
                "this would overflow; whether it panics depends on overflow-checks",
            ),
        }
    }

    fn binary(&mut self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        let comparison = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        match (l, r) {
            (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(match op {
                "==" => a == b,
                "!=" => a != b,
                "&" => a & b,
                "|" => a | b,
                "^" => a ^ b,
                "<" => !a & b,
                ">" => a & !b,
                "<=" => a <= b,
                ">=" => a >= b,
                _ => return unknown(node, format!("`{op}` on bool is not valid")),
            })),
            (Value::Int { value: a, ty: ta }, Value::Int { value: b, ty: tb }) => {
                let ty = match (ta, tb) {
                    (IntType::Literal, IntType::Literal) if comparison => IntType::Literal,
                    (IntType::Literal, IntType::Literal) => {
                        return unknown(node, "the integer type is inferred by the compiler");
                    }
                    (IntType::Literal, t) | (t, IntType::Literal) => {
                        let lit = if ta == IntType::Literal { a } else { b };
                        match t.range() {
                            Some((min, max)) if (min..=max).contains(&lit) => t,
                            _ => {
                                return unknown(node, "the literal does not fit the other operand");
                            }
                        }
                    }
                    (x, y) if x == y => x,
                    _ => return unknown(node, "mismatched integer types"),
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
                let signed = matches!(ty, IntType::Fixed { signed: true, .. });
                let min = ty.range().map_or(0, |r| r.0);
                match op {
                    "+" | "-" | "*" => {
                        let (result, verb) = match op {
                            "+" => (a.checked_add(b), "add"),
                            "-" => (a.checked_sub(b), "subtract"),
                            _ => (a.checked_mul(b), "multiply"),
                        };
                        match result {
                            Some(v) => self.fit(node, v, ty, verb),
                            None => unknown(node, "128-bit overflow is not modelled"),
                        }
                    }
                    "/" | "%" => {
                        let divide = op == "/";
                        if b == 0 {
                            return fail(
                                node,
                                if divide {
                                    "attempt to divide by zero"
                                } else {
                                    "attempt to calculate the remainder with a divisor of zero"
                                },
                            );
                        }
                        if signed && a == min && b == -1 {
                            return fail(
                                node,
                                if divide {
                                    "attempt to divide with overflow"
                                } else {
                                    "attempt to calculate the remainder with overflow"
                                },
                            );
                        }
                        // Truncating division; the remainder takes the
                        // dividend's sign.
                        let v = if divide {
                            a.checked_div(b)
                        } else {
                            a.checked_rem(b)
                        };
                        match v {
                            Some(v) => Ok(Value::Int { value: v, ty }),
                            None => unknown(node, "not modelled"),
                        }
                    }
                    "&" => Ok(Value::Int { value: a & b, ty }),
                    "|" => Ok(Value::Int { value: a | b, ty }),
                    "^" => Ok(Value::Int { value: a ^ b, ty }),
                    "<<" | ">>" => unknown(node, "shifts are not modelled"),
                    _ => unknown(node, format!("`{op}` is not modelled")),
                }
            }
            _ => unknown(node, "mismatched types"),
        }
    }
}

fn render(value: Value) -> String {
    match value {
        Value::Int { value, .. } => value.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
