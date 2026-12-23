//! Java prediction: a conservative interpreter over the Tree-sitter syntax
//! of the paused method or constructor.
//!
//! Modelled types: `byte`, `short`, `int`, `long`, `boolean` and `null`.
//! Supported: local declarations (`var` or a primitive type, including
//! declarations without a value), assignment, compound assignment and
//! `++`/`--` statements on locals, integer literals (decimal, hex, octal,
//! binary, `L` suffix), integer casts, binary numeric promotion, `+ - * /
//! %`, `& | ^`, shifts, comparisons, `&&`/`||`, `!`, unary `-`/`+`/`~`,
//! `if`/`else`, `return`.
//!
//! Java integer arithmetic is fully defined (JLS 15.17, 15.18, 15.19):
//! overflow always wraps, `MIN / -1` is `MIN`, shift distances are masked
//! (`& 31` for `int`, `& 63` for `long`), and a compound assignment or cast
//! narrows by discarding high bits. Integer `/` and `%` by zero throw
//! `ArithmeticException`. A `null` local proves a `NullPointerException`
//! for a few instance methods called with no arguments.
//!
//! Everything else stops: calls, loops, fields, arrays, `char`, floating
//! point, strings, boxed types, `switch`, `try`.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use ide_language_api::predict::{
    Budget, Halt, IntType, PredictEnd, PredictInput, PredictKind, PredictResult, Recorder, Value,
    last_line_of, line_of, node_at_line, operator, parse, parse_decimal,
};
use ide_language_api::prelude::{
    CancelToken, LanguageProvider, ProviderError, ProviderId, ProviderRole,
};

#[derive(Debug)]
pub(crate) struct JavaPrediction {
    id: ProviderId,
}

impl JavaPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.java/predict"),
        }
    }
}

const BYTE: IntType = IntType::fixed(true, 8);
const SHORT: IntType = IntType::fixed(true, 16);
const INT: IntType = IntType::fixed(true, 32);
const LONG: IntType = IntType::fixed(true, 64);

fn int_type(name: &str) -> Option<IntType> {
    Some(match name {
        "byte" => BYTE,
        "short" => SHORT,
        "int" => INT,
        "long" => LONG,
        _ => return None,
    })
}

/// Reference types whose `null` the analysis may hold.
const REFERENCE_TYPES: &[&str] = &["String", "java.lang.String", "Object", "java.lang.Object"];

/// Instance methods of `String` (and `Object`) that take no arguments:
/// invoked on `null` they throw before anything runs. Only instance
/// methods: a static method called through a `null` reference does not
/// throw.
const INSTANCE_METHODS: &[&str] = &[
    "length",
    "isEmpty",
    "isBlank",
    "trim",
    "strip",
    "toUpperCase",
    "toLowerCase",
    "hashCode",
    "toString",
    "getClass",
    "intern",
    "chars",
];

const NULL_POINTER: &str = "java.lang.NullPointerException";
const DIVIDE_BY_ZERO: &str = "java.lang.ArithmeticException: / by zero";

impl LanguageProvider for JavaPrediction {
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
        if adapter_id != "java" {
            return Err(format!("values from {adapter_id} are not read"));
        }
        let type_name = type_name.ok_or("the debugger gave no type")?;
        if type_name == "boolean" {
            return match value {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(format!("`{value}` is not a boolean")),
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

/// What a variable's declared type is, when the analysis knows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Declared {
    Int(IntType),
    Boolean,
    Reference,
}

#[derive(Clone)]
enum Binding {
    Known {
        value: Value,
        origin: Option<String>,
    },
    /// Declared here without a value: only a plain assignment may follow.
    Unassigned(Declared),
    Opaque(String),
    Ambiguous,
}

struct Interp<'s, 'c> {
    src: &'s str,
    budget: Budget<'c>,
    rec: Recorder,
    names: HashMap<String, Binding>,
}

const CONTAINERS: &[&str] = &["block", "constructor_body"];
const FUNCTIONS: &[&str] = &["method_declaration", "constructor_declaration"];

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let language: tree_sitter::Language = tree_sitter_java::LANGUAGE.into();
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
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        names,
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

/// The block belongs to a method or constructor body, not to a lambda or
/// an initializer.
fn plain_code(container: Node<'_>) -> bool {
    let mut node = Some(container);
    while let Some(n) = node {
        if FUNCTIONS.contains(&n.kind()) {
            return true;
        }
        if matches!(
            n.kind(),
            "lambda_expression" | "class_body" | "static_initializer"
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
        .filter(|c| !matches!(c.kind(), "line_comment" | "block_comment"))
        .collect()
}

fn render(value: Value) -> String {
    match value {
        Value::Int { value, .. } => value.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
    }
}

/// The type an operand has in arithmetic: an `int` constant is an `int`.
fn resolved(ty: IntType) -> IntType {
    if ty == IntType::Literal { INT } else { ty }
}

/// Unary numeric promotion (JLS 5.6): `byte` and `short` become `int`.
fn unary_promoted(ty: IntType) -> IntType {
    if resolved(ty) == LONG { LONG } else { INT }
}

/// Binary numeric promotion (JLS 5.6): `long` if either is, else `int`.
fn promote(a: IntType, b: IntType) -> IntType {
    if resolved(a) == LONG || resolved(b) == LONG {
        LONG
    } else {
        INT
    }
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
            // Climb to the statement that holds this block.
            let mut outer = container;
            loop {
                let up = outer.parent().expect("a block has a parent");
                match up.kind() {
                    k if FUNCTIONS.contains(&k) => {
                        return Ok(self.returned(last_line_of(container), None));
                    }
                    "if_statement" => outer = up,
                    "block" => break,
                    "for_statement"
                    | "enhanced_for_statement"
                    | "while_statement"
                    | "do_statement" => {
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
            if matches!(
                child.kind(),
                "class_declaration" | "record_declaration" | "enum_declaration"
            ) {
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
        self.budget.node(1)?;
        match node.kind() {
            "local_variable_declaration" => {
                self.declaration(node)?;
                Ok(Flow::Normal)
            }
            "expression_statement" => {
                let expr = node.named_child(0).expect("grammar");
                match expr.kind() {
                    "assignment_expression" => self.assignment(expr)?,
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
            "block" => self.run_block(node),
            "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement" => {
                unknown(node, "loops are not followed")
            }
            "explicit_constructor_invocation" => unknown(node, "calls are not followed"),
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
            return unknown(condition, "the condition is not a boolean");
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

    /// The declared type named by a type node (`None` for `var`).
    fn declared(&self, ty: Node<'_>) -> Result<Option<Declared>, Stop> {
        let text = self.text(ty);
        match ty.kind() {
            "integral_type" => match int_type(text) {
                Some(t) => Ok(Some(Declared::Int(t))),
                None => unknown(ty, format!("`{text}` is not modelled")),
            },
            "boolean_type" => Ok(Some(Declared::Boolean)),
            "type_identifier" if text == "var" => Ok(None),
            "type_identifier" | "scoped_type_identifier" if REFERENCE_TYPES.contains(&text) => {
                Ok(Some(Declared::Reference))
            }
            _ => unknown(ty, format!("`{text}` is not modelled")),
        }
    }

    fn declaration(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let ty = node.child_by_field_name("type").expect("grammar");
        let declared = self.declared(ty)?;
        let mut cursor = node.walk();
        let declarators: Vec<_> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        for declarator in declarators {
            if declarator.child_by_field_name("dimensions").is_some() {
                return unknown(declarator, "arrays are not modelled");
            }
            let name_node = declarator.child_by_field_name("name").expect("grammar");
            let name = self.text(name_node).to_owned();
            let Some(init) = declarator.child_by_field_name("value") else {
                let binding = match declared {
                    Some(d) => Binding::Unassigned(d),
                    None => Binding::Opaque("not assigned yet".into()),
                };
                self.names.insert(name, binding);
                continue;
            };
            let value = self.eval(init, 1)?;
            let value = match declared {
                None => match value {
                    Value::Int {
                        value: v,
                        ty: IntType::Literal,
                    } => Value::Int { value: v, ty: INT },
                    Value::Null => return unknown(init, "`var` cannot be null"),
                    v => v,
                },
                Some(d) => self.convert(init, d, value)?,
            };
            self.set(declarator, &name, value);
        }
        Ok(())
    }

    /// Assignment conversion (JLS 5.2) of `value` to `to`: widening, or
    /// narrowing of an `int` constant that fits.
    fn convert(&self, at: Node<'_>, to: Declared, value: Value) -> Result<Value, Stop> {
        match (to, value) {
            (Declared::Boolean, Value::Bool(_)) | (Declared::Reference, Value::Null) => Ok(value),
            (Declared::Int(target), Value::Int { value: v, ty: from }) => {
                let (min, max) = target.range().expect("fixed");
                let ok = match from {
                    IntType::Literal => target == LONG || (min..=max).contains(&v),
                    IntType::Fixed {
                        bits: from_bits, ..
                    } => {
                        matches!(target, IntType::Fixed { bits, .. } if from_bits <= bits)
                    }
                    IntType::Unbounded | IntType::Number => false,
                };
                if ok {
                    Ok(Value::Int {
                        value: v,
                        ty: target,
                    })
                } else {
                    unknown(at, "this conversion needs a cast")
                }
            }
            _ => unknown(at, "this conversion is not modelled"),
        }
    }

    fn assignment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to locals are modelled");
        }
        let op = operator(node, self.src).unwrap_or("=");
        let name = self.text(left).to_owned();
        if op == "=" {
            let declared = match self.names.get(&name).cloned() {
                Some(Binding::Unassigned(d)) => d,
                _ => match self.lookup(left)? {
                    Value::Int { ty, .. } => Declared::Int(ty),
                    Value::Bool(_) => Declared::Boolean,
                    Value::Null => Declared::Reference,
                },
            };
            let value = self.eval(right, 1)?;
            let value = self.convert(right, declared, value)?;
            self.set(node, &name, value);
            return Ok(());
        }
        let current = self.lookup(left)?;
        let value = self.eval(right, 1)?;
        let Some(op) = op.strip_suffix('=') else {
            return unknown(node, "unknown assignment");
        };
        let mut result = self.binary(node, op, current, value)?;
        // `E1 op= E2` is `E1 = (T) ((E1) op (E2))` (JLS 15.26.2).
        match (current, result) {
            (Value::Int { ty, .. }, Value::Int { value: v, .. }) => {
                result = Value::Int {
                    value: ty.wrap(v).expect("fixed"),
                    ty,
                };
            }
            (Value::Bool(_), Value::Bool(_)) => {}
            _ => return unknown(node, "this compound assignment is not modelled"),
        }
        self.set(node, &name, result);
        Ok(())
    }

    fn increment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let operand = node.named_child(0).expect("grammar");
        if operand.kind() != "identifier" {
            return unknown(operand, "only locals are modelled");
        }
        let Value::Int { value, ty } = self.lookup(operand)? else {
            return unknown(node, "not an integer");
        };
        let delta = if self.text(node).contains("++") {
            1
        } else {
            -1
        };
        let next = Value::Int {
            value: ty.wrap(value + delta).expect("fixed"),
            ty,
        };
        let name = self.text(operand).to_owned();
        self.set(node, &name, next);
        Ok(())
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
            Some(Binding::Unassigned(_)) => unknown(node, format!("`{name}` is not assigned yet")),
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
            "decimal_integer_literal"
            | "hex_integer_literal"
            | "octal_integer_literal"
            | "binary_integer_literal" => self.integer(node, false),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null_literal" => Ok(Value::Null),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                self.eval(inner, depth + 1)
            }
            "unary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let operand = node.child_by_field_name("operand").expect("grammar");
                // `-2147483648` and `-9223372036854775808L` are only valid
                // as the operand of unary minus (JLS 3.10.1).
                if op == "-" && operand.kind() == "decimal_integer_literal" {
                    return match self.integer(operand, true)? {
                        Value::Int { value, ty } => Ok(Value::Int {
                            value: resolved(ty).wrap(-value).expect("fixed"),
                            ty,
                        }),
                        v => Ok(v),
                    };
                }
                let value = self.eval(operand, depth + 1)?;
                self.unary(node, op, value)
            }
            "binary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                if op == "&&" || op == "||" {
                    let Value::Bool(l) = self.eval(left, depth + 1)? else {
                        return unknown(left, "not a boolean");
                    };
                    if (op == "&&" && !l) || (op == "||" && l) {
                        return Ok(Value::Bool(l));
                    }
                    let Value::Bool(r) = self.eval(right, depth + 1)? else {
                        return unknown(right, "not a boolean");
                    };
                    return Ok(Value::Bool(r));
                }
                let l = self.eval(left, depth + 1)?;
                let r = self.eval(right, depth + 1)?;
                self.binary(node, op, l, r)
            }
            "cast_expression" => {
                let ty = node.child_by_field_name("type").expect("grammar");
                let inner = node.child_by_field_name("value").expect("grammar");
                let value = self.eval(inner, depth + 1)?;
                match (self.declared(ty)?, value) {
                    (Some(Declared::Int(to)), Value::Int { value: v, .. }) => Ok(Value::Int {
                        value: to.wrap(v).expect("fixed"),
                        ty: to,
                    }),
                    (Some(Declared::Boolean), Value::Bool(_)) => Ok(value),
                    _ => unknown(node, "this cast is not modelled"),
                }
            }
            "method_invocation" => {
                // `s.length()` on a null reference throws once the
                // (absent) arguments are evaluated (JLS 15.12.4.4).
                if let Some(object) = node.child_by_field_name("object")
                    && object.kind() == "identifier"
                    && node
                        .child_by_field_name("arguments")
                        .is_some_and(|a| a.named_child_count() == 0)
                {
                    let name = node
                        .child_by_field_name("name")
                        .map(|n| self.text(n))
                        .unwrap_or("");
                    if INSTANCE_METHODS.contains(&name) && self.null_local(object) {
                        return fail(node, NULL_POINTER);
                    }
                }
                unknown(node, "calls are not followed")
            }
            "field_access" => unknown(node, "fields are not modelled"),
            "character_literal" => unknown(node, "char values are not modelled"),
            "decimal_floating_point_literal" | "hex_floating_point_literal" => {
                unknown(node, "floating-point values are not modelled")
            }
            "string_literal" => unknown(node, "strings are not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// The identifier is a local observed as `null`.
    fn null_local(&mut self, node: Node<'_>) -> bool {
        matches!(
            self.names.get(self.text(node)),
            Some(Binding::Known {
                value: Value::Null,
                ..
            })
        ) && self.lookup(node).is_ok()
    }

    /// An integer literal (JLS 3.10.1). `negated`: the literal is the
    /// operand of unary minus, which admits `2147483648` and
    /// `9223372036854775808L`.
    fn integer(&self, node: Node<'_>, negated: bool) -> Result<Value, Stop> {
        let text: String = self
            .text(node)
            .chars()
            .filter(|c| *c != '_')
            .collect::<String>()
            .to_ascii_lowercase();
        let (body, long) = match text.strip_suffix('l') {
            Some(body) => (body, true),
            None => (text.as_str(), false),
        };
        let (radix, digits) = match node.kind() {
            "hex_integer_literal" => (16, body.get(2..).unwrap_or("")),
            "binary_integer_literal" => (2, body.get(2..).unwrap_or("")),
            "octal_integer_literal" => (8, body.trim_start_matches('0')),
            _ => (10, body),
        };
        let value = if digits.is_empty() {
            0
        } else {
            match i128::from_str_radix(digits, radix) {
                Ok(v) => v,
                Err(_) => return unknown(node, "the literal is too large"),
            }
        };
        let ty = if long { LONG } else { INT };
        let bits: u32 = if long { 64 } else { 32 };
        if radix == 10 {
            // Decimal: up to MAX, or MAX + 1 under unary minus.
            let limit = (1i128 << (bits - 1)) - 1 + i128::from(negated);
            if value > limit {
                return unknown(node, "the literal is too large");
            }
            let ty = if long { LONG } else { IntType::Literal };
            // Under minus the caller negates; keep the magnitude here.
            return Ok(Value::Int { value, ty });
        }
        // Hex, octal and binary literals fill the type's bits (two's
        // complement): `0xFFFFFFFF` is -1.
        if value >= 1i128 << bits {
            return unknown(node, "the literal is too large");
        }
        let value = ty.wrap(value).expect("fixed");
        Ok(Value::Int {
            value,
            ty: if long { LONG } else { IntType::Literal },
        })
    }

    fn unary(&self, node: Node<'_>, op: &str, value: Value) -> Result<Value, Stop> {
        match (op, value) {
            ("!", Value::Bool(b)) => Ok(Value::Bool(!b)),
            ("+" | "-" | "~", Value::Int { value: v, ty }) => {
                let promoted = unary_promoted(ty);
                let r = match op {
                    "+" => v,
                    "-" => -v,
                    _ => !v,
                };
                let value = promoted.wrap(r).expect("fixed");
                // An `int` constant stays a constant.
                let ty = if ty == IntType::Literal {
                    IntType::Literal
                } else {
                    promoted
                };
                Ok(Value::Int { value, ty })
            }
            _ => unknown(node, format!("`{op}` on this value is not modelled")),
        }
    }

    fn binary(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        match (l, r) {
            (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(match op {
                "==" => a == b,
                "!=" => a != b,
                "&" => a & b,
                "|" => a | b,
                "^" => a ^ b,
                _ => return unknown(node, format!("`{op}` on boolean is not valid")),
            })),
            (Value::Null, Value::Null) if op == "==" || op == "!=" => Ok(Value::Bool(op == "==")),
            (Value::Int { value: a, ty: ta }, Value::Int { value: b, ty: tb }) => {
                let constant = ta == IntType::Literal && tb == IntType::Literal;
                if matches!(op, "<<" | ">>" | ">>>") {
                    // Shifts promote each operand alone; the distance is
                    // masked by the left type's width (JLS 15.19).
                    let ty = unary_promoted(ta);
                    let (mask, bits) = if ty == LONG { (63, 64) } else { (31, 32) };
                    let distance = u32::try_from(b & mask).expect("masked");
                    let result = match op {
                        "<<" => a << distance,
                        ">>" => a >> distance,
                        _ => {
                            let unsigned = a.rem_euclid(1i128 << bits);
                            unsigned >> distance
                        }
                    };
                    let value = ty.wrap(result).expect("fixed");
                    let ty = if ta == IntType::Literal {
                        IntType::Literal
                    } else {
                        ty
                    };
                    return Ok(Value::Int { value, ty });
                }
                if matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=") {
                    return Ok(Value::Bool(match op {
                        "==" => a == b,
                        "!=" => a != b,
                        "<" => a < b,
                        ">" => a > b,
                        "<=" => a <= b,
                        _ => a >= b,
                    }));
                }
                let ty = promote(ta, tb);
                let result = match op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" | "%" => {
                        if b == 0 {
                            return fail(node, DIVIDE_BY_ZERO);
                        }
                        // Truncating, as Java; MIN / -1 wraps back to MIN.
                        if op == "/" { a / b } else { a % b }
                    }
                    "&" => a & b,
                    "|" => a | b,
                    "^" => a ^ b,
                    _ => return unknown(node, format!("`{op}` is not modelled")),
                };
                let value = ty.wrap(result).expect("fixed");
                let ty = if constant { IntType::Literal } else { ty };
                Ok(Value::Int { value, ty })
            }
            _ => unknown(node, "these operand types are not modelled"),
        }
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
