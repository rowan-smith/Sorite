//! C and C++ prediction: a conservative interpreter over the Tree-sitter
//! syntax of the paused function.
//!
//! Values: the standard integer types (`short`, `int`, `long`,
//! `long long`, unsigned forms, the `<stdint.h>` exact-width types,
//! `size_t`, `ptrdiff_t`) and `bool`. Supported: local declarations
//! (a modelled type or C++ `auto`), assignment, compound assignment and
//! `++`/`--` statements on locals, integer literals with their suffixes,
//! the integer promotions and usual arithmetic conversions, `+ - * / %`,
//! `& | ^`, shifts, comparisons, `&&`/`||`, `!`, unary `-`/`+`/`~`,
//! C-style casts between modelled types, `if`/`else`, `return` with
//! conversion to the declared return type.
//!
//! What C and C++ leave undefined or implementation-defined stops the
//! prediction instead of guessing: signed overflow, division by zero,
//! `MIN / -1`, shifts by a negative or too large count, shifting a negative
//! value, reading an uninitialised local, converting an out-of-range value
//! to a signed type, falling off the end of a non-void function. Unsigned
//! arithmetic wraps, as both languages define. Nothing here proves a crash,
//! so a C or C++ prediction never ends in a failure.
//!
//! Everything else stops: calls, loops, pointers, references, arrays,
//! fields, `char`, floating point, `static` locals, `volatile`, macros,
//! `switch`, `goto`, lambdas.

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
pub(crate) struct CppPrediction {
    id: ProviderId,
}

impl CppPrediction {
    pub(crate) fn new() -> Self {
        Self {
            id: ide_language_api::support::builtin_id("sorite.cpp/predict"),
        }
    }
}

const INT: IntType = IntType::fixed(true, 32);
const UINT: IntType = IntType::fixed(false, 32);
const LL: IntType = IntType::fixed(true, 64);
const ULL: IntType = IntType::fixed(false, 64);
/// `long` is 32 bits on Windows (LLP64) and 64 bits elsewhere (LP64).
const LONG_BITS: u8 = if cfg!(windows) { 32 } else { 64 };
const LONG: IntType = IntType::fixed(true, LONG_BITS);
const ULONG: IntType = IntType::fixed(false, LONG_BITS);
/// `size_t` and pointer-sized types: this computer's pointer width.
const PTR_BITS: u8 = if cfg!(target_pointer_width = "32") {
    32
} else {
    64
};

/// The integer type a C or C++ type name denotes, or `None` when it is not
/// modelled (plain `char`, which may be signed or not, pointers, typedefs
/// other than the standard ones).
fn int_type(name: &str) -> Option<IntType> {
    let name = name.strip_prefix("std::").unwrap_or(name);
    let fixed = |signed, bits| Some(IntType::fixed(signed, bits));
    match name {
        "int8_t" => return fixed(true, 8),
        "int16_t" => return fixed(true, 16),
        "int32_t" => return fixed(true, 32),
        "int64_t" => return fixed(true, 64),
        "uint8_t" => return fixed(false, 8),
        "uint16_t" => return fixed(false, 16),
        "uint32_t" => return fixed(false, 32),
        "uint64_t" => return fixed(false, 64),
        "signed char" => return fixed(true, 8),
        "unsigned char" => return fixed(false, 8),
        "size_t" | "uintptr_t" => return fixed(false, PTR_BITS),
        "ssize_t" | "ptrdiff_t" | "intptr_t" => return fixed(true, PTR_BITS),
        _ => {}
    }
    let mut signed = None;
    let (mut longs, mut short, mut int) = (0, false, false);
    for word in name.split_whitespace() {
        match word {
            "signed" if signed.is_none() => signed = Some(true),
            "unsigned" if signed.is_none() => signed = Some(false),
            "long" if longs < 2 => longs += 1,
            "short" if !short => short = true,
            "int" if !int => int = true,
            _ => return None,
        }
    }
    let signed = signed.unwrap_or(true);
    let bits = match (short, longs) {
        (true, 0) => 16,
        (false, 0) => 32,
        (false, 1) => LONG_BITS,
        (false, 2) => 64,
        _ => return None,
    };
    if !short && longs == 0 && !int && name.split_whitespace().count() != 1 {
        return None;
    }
    fixed(signed, bits)
}

/// A type the analysis can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declared {
    Int(IntType),
    Bool,
    Void,
}

fn declared_type(name: &str) -> Option<Declared> {
    match name {
        "bool" | "_Bool" => Some(Declared::Bool),
        "void" => Some(Declared::Void),
        _ => int_type(name).map(Declared::Int),
    }
}

/// Normalise a type's text: single spaces, without `const`.
fn type_text(text: &str) -> String {
    text.split_whitespace()
        .filter(|w| *w != "const")
        .collect::<Vec<_>>()
        .join(" ")
}

/// clang's warnings for a null dereference or a division by zero, and
/// clang-tidy's use-after-move check. clangd turns the static analyser's
/// checks off, so leaks and most null paths are not reported.
const HAZARDS: &[PredictionHazard] = &[
    PredictionHazard {
        kind: HazardKind::Null,
        sources: &["clang", "clangd"],
        codes: &["-Wnull-dereference"],
        code_prefixes: &[],
    },
    PredictionHazard {
        kind: HazardKind::Exception,
        sources: &["clang", "clangd"],
        codes: &["-Wdivision-by-zero"],
        code_prefixes: &[],
    },
    PredictionHazard {
        kind: HazardKind::Lifecycle,
        sources: &["clang-tidy"],
        codes: &["bugprone-use-after-move"],
        code_prefixes: &[],
    },
];

impl LanguageProvider for CppPrediction {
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
        if !matches!(adapter_id, "lldb-dap" | "gdb") {
            return Err(format!("values from {adapter_id} are not read"));
        }
        let type_name = type_text(type_name.ok_or("the debugger gave no type")?);
        match declared_type(&type_name) {
            Some(Declared::Bool) => match value {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                _ => Err(format!("`{value}` is not a bool")),
            },
            Some(Declared::Int(ty)) => {
                let number =
                    parse_decimal(value).ok_or_else(|| format!("`{value}` is not a number"))?;
                let (min, max) = ty.range().ok_or("out of range")?;
                if number < min || number > max {
                    return Err(format!("`{value}` does not fit {type_name}"));
                }
                Ok(Value::Int { value: number, ty })
            }
            _ => Err(format!("{type_name} is not analysed")),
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

fn undefined<T>(node: Node<'_>, what: &str) -> Result<T, Stop> {
    unknown(node, format!("{what} is undefined behaviour"))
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
    /// Declared without a value: reading it is undefined, assigning is not.
    Unassigned(Declared),
    Opaque(String),
    Ambiguous,
}

struct Interp<'s, 'c> {
    src: &'s str,
    budget: Budget<'c>,
    rec: Recorder,
    names: HashMap<String, Binding>,
    /// Names the file defines as macros.
    macros: HashSet<String>,
    /// Bindings that declarations in a block being run replaced: restored
    /// when the block ends.
    scopes: Vec<Vec<(String, Option<Binding>)>>,
    /// The function's return type, when modelled.
    ret: Option<Declared>,
    is_main: bool,
    cpp: bool,
}

fn language_for(path: &std::path::Path) -> (tree_sitter::Language, bool) {
    match path.extension().and_then(|e| e.to_str()) {
        Some("c") => (tree_sitter_c::LANGUAGE.into(), false),
        _ => (tree_sitter_cpp::LANGUAGE.into(), true),
    }
}

pub(crate) fn predict(input: &PredictInput, cancel: &CancelToken) -> PredictResult {
    let (language, cpp) = language_for(&input.path);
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
        .is_some_and(|p| p.kind() != "compound_statement")
    {
        stmt = stmt.parent().expect("checked");
    }
    let Some(container) = stmt.parent() else {
        return PredictResult::unknown(input.line, "no statement starts on the paused line");
    };
    let Some(function) = enclosing_function(container) else {
        return PredictResult::unknown(
            input.line,
            "the paused line is not a statement of a function",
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
    let mut macros = HashSet::new();
    collect_macros(tree.root_node(), src, &mut macros);
    let (ret, is_main) = return_type(function, src);
    let mut interp = Interp {
        src,
        budget: Budget::new(input.limits, cancel),
        rec: Recorder::new(&input.limits),
        names,
        macros,
        scopes: Vec::new(),
        ret,
        is_main,
        cpp,
    };
    interp.rec.assume(&format!(
        "the program is taken to be built for this computer: `long` is {LONG_BITS} bits, `size_t` {PTR_BITS} bits, integers two's complement"
    ));
    let end = match interp.run(container, stmt) {
        Ok(end) => end,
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

/// The function whose body holds the block, unless a lambda comes first.
fn enclosing_function(container: Node<'_>) -> Option<Node<'_>> {
    let mut node = Some(container);
    while let Some(n) = node {
        match n.kind() {
            "function_definition" => return Some(n),
            "lambda_expression" => return None,
            _ => {}
        }
        node = n.parent();
    }
    None
}

/// The declared return type (when modelled and not a pointer), and
/// whether the function is `main`.
fn return_type(function: Node<'_>, src: &str) -> (Option<Declared>, bool) {
    let mut declarator = function.child_by_field_name("declarator");
    let mut plain = true;
    while let Some(d) = declarator {
        if d.kind() == "function_declarator" {
            break;
        }
        plain = false;
        declarator = d.child_by_field_name("declarator");
    }
    let is_main = declarator
        .and_then(|d| d.child_by_field_name("declarator"))
        .and_then(|n| src.get(n.byte_range()))
        == Some("main");
    let ty = function
        .child_by_field_name("type")
        .and_then(|t| src.get(t.byte_range()))
        .map(type_text);
    let qualifiers_ok = {
        let mut cursor = function.walk();
        function
            .children(&mut cursor)
            .all(|c| c.kind() != "type_qualifier" || src.get(c.byte_range()) == Some("const"))
    };
    let ret = if plain && qualifiers_ok {
        ty.and_then(|t| declared_type(&t))
    } else {
        None
    };
    (ret, is_main)
}

fn collect_macros(node: Node<'_>, src: &str, out: &mut HashSet<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if matches!(child.kind(), "preproc_def" | "preproc_function_def") {
            if let Some(name) = child
                .child_by_field_name("name")
                .and_then(|n| src.get(n.byte_range()))
            {
                out.insert(name.to_owned());
            }
        } else if child.child_count() > 0 {
            collect_macros(child, src, out);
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

fn signed(ty: IntType) -> bool {
    matches!(ty, IntType::Fixed { signed: true, .. })
}

fn bits(ty: IntType) -> u8 {
    match ty {
        IntType::Fixed { bits, .. } => bits,
        _ => 0,
    }
}

/// The integer promotions: anything narrower than `int` becomes `int`.
fn promote(ty: IntType) -> IntType {
    if bits(ty) < 32 { INT } else { ty }
}

/// The usual arithmetic conversions of two promoted types. Types of the
/// same width and sign hold the same values, so rank ties do not matter.
fn common(a: IntType, b: IntType) -> IntType {
    if a == b {
        return a;
    }
    if signed(a) == signed(b) {
        return if bits(a) >= bits(b) { a } else { b };
    }
    let (s, u) = if signed(a) { (a, b) } else { (b, a) };
    if bits(u) >= bits(s) {
        IntType::fixed(false, bits(u))
    } else {
        s
    }
}

/// The names a declaration in `block` introduces directly.
fn declared_names<'s>(block: Node<'_>, src: &'s str) -> Vec<&'s str> {
    let mut out = Vec::new();
    for child in named_children(block) {
        if child.kind() != "declaration" {
            continue;
        }
        let mut cursor = child.walk();
        for d in child.children_by_field_name("declarator", &mut cursor) {
            let mut d = d;
            while let Some(inner) = d.child_by_field_name("declarator") {
                d = inner;
            }
            if d.kind() == "identifier"
                && let Some(text) = src.get(d.byte_range())
            {
                out.push(text);
            }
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
            let up = container.parent().expect("a block has a parent");
            if up.kind() == "function_definition" {
                return self.falls_off(container);
            }
            // Leaving the block: its locals end, and outer ones of the
            // same name were never observed.
            for name in declared_names(container, self.src) {
                self.names.insert(
                    name.to_owned(),
                    Binding::Opaque("the outer variable of this name was not observed".into()),
                );
            }
            // Climb to the statement that holds this block.
            let mut outer = container;
            loop {
                let up = outer.parent().expect("a block has a parent");
                match up.kind() {
                    "if_statement" | "else_clause" => outer = up,
                    "compound_statement" => break,
                    "for_statement" | "for_range_loop" | "while_statement" | "do_statement" => {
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

    /// The end of the function body was reached without `return`.
    fn falls_off(&mut self, body: Node<'_>) -> Result<PredictEnd, Stop> {
        let line = last_line_of(body);
        if self.is_main {
            // `main` returns 0 when it reaches its end (C99, C++).
            return Ok(PredictEnd::Returns {
                line,
                value: Some("0".into()),
            });
        }
        match self.ret {
            Some(Declared::Void) => Ok(PredictEnd::Returns { line, value: None }),
            _ => Err(Stop::Unknown(
                body.byte_range(),
                line,
                "the function ends without returning a value".into(),
            )),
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
            "declaration" => {
                self.declaration(node)?;
                Ok(Flow::Normal)
            }
            "expression_statement" => {
                let Some(expr) = node.named_child(0) else {
                    return Ok(Flow::Normal);
                };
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
                    Some(v) => {
                        let value = self.eval(v, 1)?;
                        match self.ret {
                            Some(Declared::Void) | None => {
                                return unknown(v, "the return type is not modelled");
                            }
                            Some(to) => Some(self.convert(v, value, to)?),
                        }
                    }
                    None => None,
                };
                let text = value.map(|v| self.rec.clip(render(v)));
                self.rec
                    .item(line_of(node), node.byte_range(), PredictKind::Returns(text));
                Ok(Flow::Return(value, line_of(node)))
            }
            "if_statement" => self.if_statement(node),
            "compound_statement" => self.run_block(node),
            "for_statement" | "for_range_loop" | "while_statement" | "do_statement" => {
                unknown(node, "loops are not followed")
            }
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    fn run_block(&mut self, block: Node<'_>) -> Result<Flow, Stop> {
        self.scopes.push(Vec::new());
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
        let mut cursor = node.walk();
        if node.children(&mut cursor).any(|c| c.kind() == "constexpr") {
            return unknown(node, "`if constexpr` is not modelled");
        }
        let clause = node.child_by_field_name("condition").expect("grammar");
        let condition = if clause.kind() == "condition_clause" {
            if clause.child_by_field_name("initializer").is_some() {
                return unknown(clause, "an initialiser in `if` is not modelled");
            }
            clause.child_by_field_name("value").expect("grammar")
        } else {
            clause
        };
        let value = self.eval(condition, 1)?;
        let taken = self.truthy(value);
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
            Some(n) if n.kind() == "compound_statement" => self.run_block(n),
            Some(n) => {
                self.budget.statement()?;
                self.rec.step(line_of(n));
                self.statement(n)
            }
        }
    }

    fn truthy(&self, value: Value) -> bool {
        match value {
            Value::Int { value, .. } => value != 0,
            Value::Bool(b) => b,
            Value::Null => false,
        }
    }

    fn declaration(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "storage_class_specifier" if self.text(child) != "register" => {
                    return unknown(
                        child,
                        format!("`{}` locals are not modelled", self.text(child)),
                    );
                }
                "type_qualifier" if self.text(child) != "const" => {
                    return unknown(child, format!("`{}` is not modelled", self.text(child)));
                }
                _ => {}
            }
        }
        let ty = node.child_by_field_name("type").expect("grammar");
        let declared = if ty.kind() == "placeholder_type_specifier" && self.text(ty) == "auto" {
            None
        } else {
            match declared_type(&type_text(self.text(ty))) {
                Some(Declared::Void) | None => {
                    return unknown(ty, format!("`{}` is not modelled", self.text(ty)));
                }
                Some(d) => Some(d),
            }
        };
        let mut cursor = node.walk();
        let declarators: Vec<_> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        for declarator in declarators {
            let (name_node, init) = match declarator.kind() {
                "identifier" => (declarator, None),
                "init_declarator" => (
                    declarator
                        .child_by_field_name("declarator")
                        .expect("grammar"),
                    declarator.child_by_field_name("value"),
                ),
                _ => return unknown(declarator, "this declarator is not modelled"),
            };
            if name_node.kind() != "identifier" {
                return unknown(
                    name_node,
                    "pointers, references and arrays are not modelled",
                );
            }
            let name = self.text(name_node).to_owned();
            let value = match init {
                None => None,
                Some(init) if matches!(init.kind(), "initializer_list" | "argument_list") => {
                    return unknown(init, "this initialisation is not modelled");
                }
                Some(init) => {
                    let value = self.eval(init, 1)?;
                    Some(match declared {
                        Some(to) => self.convert(init, value, to)?,
                        None => value,
                    })
                }
            };
            if let Some(scope) = self.scopes.last_mut()
                && !scope.iter().any(|(n, _)| *n == name)
            {
                scope.push((name.clone(), self.names.get(&name).cloned()));
            }
            match (value, declared) {
                (Some(value), _) => self.set(declarator, &name, value),
                (None, Some(d)) => {
                    self.names.insert(name, Binding::Unassigned(d));
                }
                (None, None) => return unknown(declarator, "`auto` needs a value"),
            }
        }
        Ok(())
    }

    /// Implicit or explicit conversion of `value` to `to`.
    fn convert(&self, at: Node<'_>, value: Value, to: Declared) -> Result<Value, Stop> {
        let (v, _) = match value {
            Value::Bool(b) => (i128::from(b), INT),
            Value::Int { value, ty } => (value, ty),
            Value::Null => return unknown(at, "this conversion is not modelled"),
        };
        match to {
            Declared::Bool => Ok(Value::Bool(v != 0)),
            Declared::Int(ty) => {
                let (min, max) = ty.range().expect("fixed");
                if (min..=max).contains(&v) {
                    Ok(Value::Int { value: v, ty })
                } else if !signed(ty) {
                    Ok(Value::Int {
                        value: ty.wrap(v).expect("fixed"),
                        ty,
                    })
                } else {
                    unknown(
                        at,
                        "converting an out-of-range value to a signed type is implementation-defined",
                    )
                }
            }
            Declared::Void => unknown(at, "this conversion is not modelled"),
        }
    }

    fn type_of(value: Value) -> Declared {
        match value {
            Value::Bool(_) => Declared::Bool,
            Value::Int { ty, .. } => Declared::Int(ty),
            Value::Null => Declared::Void,
        }
    }

    /// The local an assignment writes and its type.
    fn target(&mut self, left: Node<'_>) -> Result<(String, Declared), Stop> {
        if left.kind() != "identifier" {
            return unknown(left, "only assignments to locals are modelled");
        }
        let name = self.text(left).to_owned();
        if self.macros.contains(&name) {
            return unknown(left, format!("`{name}` is a macro"));
        }
        match self.names.get(&name).cloned() {
            Some(Binding::Unassigned(d)) => Ok((name, d)),
            _ => {
                let value = self.lookup(left)?;
                Ok((name, Self::type_of(value)))
            }
        }
    }

    fn assignment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let left = node.child_by_field_name("left").expect("grammar");
        let right = node.child_by_field_name("right").expect("grammar");
        let op = operator(node, self.src).unwrap_or("=");
        let (name, ty) = self.target(left)?;
        let value = self.eval(right, 1)?;
        let value = if op == "=" {
            value
        } else {
            let Some(op) = op.strip_suffix('=') else {
                return unknown(node, "unknown assignment");
            };
            let current = self.lookup(left)?;
            self.binary(node, op, current, value)?
        };
        let value = self.convert(node, value, ty)?;
        self.set(node, &name, value);
        Ok(())
    }

    fn increment(&mut self, node: Node<'_>) -> Result<(), Stop> {
        let operand = node.child_by_field_name("argument").expect("grammar");
        let (name, ty) = self.target(operand)?;
        let current = self.lookup(operand)?;
        if !matches!(ty, Declared::Int(_)) {
            return unknown(node, "only integers are incremented");
        }
        let op = if operator(node, self.src) == Some("++") {
            "+"
        } else {
            "-"
        };
        let one = Value::Int { value: 1, ty: INT };
        let value = self.binary(node, op, current, one)?;
        let value = self.convert(node, value, ty)?;
        self.set(node, &name, value);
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
        if self.macros.contains(name) {
            return unknown(node, format!("`{name}` is a macro"));
        }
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
            Some(Binding::Unassigned(_)) => {
                undefined(node, &format!("reading `{name}` before it is assigned"))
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
            "number_literal" => {
                // The grammar may fold a sign into the literal: the
                // literal is typed by its magnitude, then negated.
                let text = self.text(node);
                match text.strip_prefix('-') {
                    Some(rest) => {
                        let value = self.integer(node, rest.trim_start())?;
                        self.unary(node, "-", value)
                    }
                    None => self.integer(node, text),
                }
            }
            "true" => Ok(self.boolean(true)),
            "false" => Ok(self.boolean(false)),
            "identifier" => self.lookup(node),
            "parenthesized_expression" => {
                let inner = node.named_child(0).expect("grammar");
                if inner.kind() == "comma_expression" {
                    return unknown(inner, "comma expressions are not modelled");
                }
                self.eval(inner, depth + 1)
            }
            "unary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let operand = node.child_by_field_name("argument").expect("grammar");
                let value = self.eval(operand, depth + 1)?;
                self.unary(node, op, value)
            }
            "binary_expression" => {
                let op = operator(node, self.src).unwrap_or("");
                let left = node.child_by_field_name("left").expect("grammar");
                let right = node.child_by_field_name("right").expect("grammar");
                if matches!(op, "&&" | "||" | "and" | "or") {
                    let and = matches!(op, "&&" | "and");
                    let l = self.eval(left, depth + 1)?;
                    let l = self.truthy(l);
                    if l != and {
                        return Ok(self.boolean(l));
                    }
                    let r = self.eval(right, depth + 1)?;
                    let r = self.truthy(r);
                    return Ok(self.boolean(r));
                }
                let l = self.eval(left, depth + 1)?;
                let r = self.eval(right, depth + 1)?;
                self.binary(node, op, l, r)
            }
            "cast_expression" => {
                let descriptor = node.child_by_field_name("type").expect("grammar");
                if descriptor.child_by_field_name("declarator").is_some() {
                    return unknown(node, "pointer casts are not modelled");
                }
                let ty = descriptor.child_by_field_name("type").expect("grammar");
                let to = match declared_type(&type_text(self.text(ty))) {
                    Some(Declared::Void) | None => {
                        return unknown(node, "this cast is not modelled");
                    }
                    Some(d) => d,
                };
                let inner = node.child_by_field_name("value").expect("grammar");
                let value = self.eval(inner, depth + 1)?;
                self.convert(node, value, to)
            }
            "call_expression" => unknown(node, "calls are not followed"),
            "field_expression" => unknown(node, "fields are not modelled"),
            "pointer_expression" | "subscript_expression" => {
                unknown(node, "pointers and arrays are not modelled")
            }
            "char_literal" => unknown(node, "characters are not modelled"),
            "string_literal" | "concatenated_string" | "raw_string_literal" => {
                unknown(node, "strings are not modelled")
            }
            "null" | "nullptr" => unknown(node, "pointers are not modelled"),
            other => unknown(node, format!("`{other}` is not modelled")),
        }
    }

    /// A comparison or logical result: `bool` in C++, `int` in C.
    fn boolean(&self, b: bool) -> Value {
        if self.cpp {
            Value::Bool(b)
        } else {
            Value::Int {
                value: i128::from(b),
                ty: INT,
            }
        }
    }

    /// An integer literal: the first type of its suffix's list that holds
    /// the value (C 6.4.4.1, C++ [lex.icon]).
    fn integer(&self, node: Node<'_>, text: &str) -> Result<Value, Stop> {
        let text: String = text
            .chars()
            .filter(|c| *c != '\'')
            .collect::<String>()
            .to_ascii_lowercase();
        let (radix, body) = if let Some(rest) = text.strip_prefix("0x") {
            (16, rest)
        } else if let Some(rest) = text.strip_prefix("0b") {
            (2, rest)
        } else if text.len() > 1 && text.starts_with('0') {
            (8, &text[1..])
        } else {
            (10, text.as_str())
        };
        let end = body
            .find(|c: char| !c.is_digit(radix))
            .unwrap_or(body.len());
        let (digits, suffix) = body.split_at(end);
        if digits.is_empty() && radix != 8 {
            return unknown(node, "only integer literals are modelled");
        }
        let value = if digits.is_empty() {
            0
        } else {
            match i128::from_str_radix(digits, radix) {
                Ok(v) => v,
                Err(_) => return unknown(node, "the literal is too large"),
            }
        };
        let decimal = radix == 10;
        let candidates: &[IntType] = match (suffix, decimal) {
            ("", true) => &[INT, LONG, LL],
            ("", false) => &[INT, UINT, LONG, ULONG, LL, ULL],
            ("u", _) => &[UINT, ULONG, ULL],
            ("l", true) => &[LONG, LL],
            ("l", false) => &[LONG, ULONG, LL, ULL],
            ("ul" | "lu", _) => &[ULONG, ULL],
            ("ll", true) => &[LL],
            ("ll", false) => &[LL, ULL],
            ("ull" | "llu", _) => &[ULL],
            _ => return unknown(node, "only integer literals are modelled"),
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
        let (v, ty) = match value {
            Value::Bool(b) => (i128::from(b), INT),
            Value::Int { value, ty } => (value, promote(ty)),
            Value::Null => return unknown(node, "not modelled"),
        };
        match op {
            "!" | "not" => Ok(self.boolean(v == 0)),
            "+" => Ok(Value::Int { value: v, ty }),
            "-" => {
                if signed(ty) {
                    if Some(v) == ty.range().map(|r| r.0) {
                        return undefined(node, "signed overflow");
                    }
                    Ok(Value::Int { value: -v, ty })
                } else {
                    Ok(Value::Int {
                        value: ty.wrap(-v).expect("fixed"),
                        ty,
                    })
                }
            }
            "~" | "compl" => Ok(Value::Int {
                value: ty.wrap(!v).expect("fixed"),
                ty,
            }),
            _ => unknown(node, format!("`{op}` is not modelled")),
        }
    }

    fn binary(&self, node: Node<'_>, op: &str, l: Value, r: Value) -> Result<Value, Stop> {
        let operand = |v: Value| match v {
            Value::Bool(b) => Some((i128::from(b), INT)),
            Value::Int { value, ty } => Some((value, promote(ty))),
            Value::Null => None,
        };
        let (Some((a, ta)), Some((b, tb))) = (operand(l), operand(r)) else {
            return unknown(node, "these operands are not modelled");
        };
        if matches!(op, "<<" | ">>") {
            // Each operand is promoted alone; the left one gives the type.
            if b < 0 || b >= i128::from(bits(ta)) {
                return undefined(node, "shifting by a negative or too large count");
            }
            let count = u32::try_from(b).expect("checked");
            if signed(ta) && a < 0 {
                return unknown(
                    node,
                    "shifting a negative value is undefined or implementation-defined",
                );
            }
            let value = if op == "<<" {
                let shifted = a << count;
                if signed(ta) {
                    if shifted > ta.range().expect("fixed").1 {
                        return undefined(node, "signed overflow in a shift");
                    }
                    shifted
                } else {
                    ta.wrap(shifted).expect("fixed")
                }
            } else {
                a >> count
            };
            return Ok(Value::Int { value, ty: ta });
        }
        let ty = common(ta, tb);
        // Converting to the common type: an unsigned one wraps; a signed
        // one is wide enough for both operands.
        let (a, b) = if signed(ty) {
            (a, b)
        } else {
            (ty.wrap(a).expect("fixed"), ty.wrap(b).expect("fixed"))
        };
        let compare = |result: bool| Ok(self.boolean(result));
        let result = match op {
            "==" => return compare(a == b),
            "!=" | "not_eq" => return compare(a != b),
            "<" => return compare(a < b),
            ">" => return compare(a > b),
            "<=" => return compare(a <= b),
            ">=" => return compare(a >= b),
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "/" | "%" => {
                if b == 0 {
                    return undefined(node, "division by zero");
                }
                if signed(ty) && b == -1 && Some(a) == ty.range().map(|r| r.0) {
                    return undefined(node, "signed overflow (MIN / -1)");
                }
                if op == "/" { a / b } else { a % b }
            }
            "&" | "bitand" => a & b,
            "|" | "bitor" => a | b,
            "^" | "xor" => a ^ b,
            _ => return unknown(node, format!("`{op}` is not modelled")),
        };
        let (min, max) = ty.range().expect("fixed");
        if signed(ty) {
            if !(min..=max).contains(&result) {
                return undefined(node, "signed overflow");
            }
            Ok(Value::Int { value: result, ty })
        } else {
            Ok(Value::Int {
                value: ty.wrap(result).expect("fixed"),
                ty,
            })
        }
    }
}

#[cfg(test)]
#[path = "predict_tests.rs"]
mod tests;
