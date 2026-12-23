//! Predictive debugging: shared values, inputs, results and budgets.
//!
//! When a debug session is paused, a language's prediction provider reads
//! the source of the paused function and the frame's observed primitive
//! locals, and says what the next statements will do: values assigned,
//! which way a condition goes, which branch cannot run, what the function
//! returns or where it fails. It never runs anything: no debugger request,
//! no evaluation, no call, no network. Each language interprets its own
//! syntax (in the language ecosystem crates); this module holds only what they share.
//!
//! A prediction is conservative. Where the outcome depends on something
//! not modelled (a call, a loop, a field, an unknown type or build
//! setting), it stops with [`PredictEnd::Unknown`] and the reason, rather
//! than guessing.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::provider::CancelToken;

/// Width and signedness of an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntType {
    /// A fixed-width machine integer (Rust `i32`, C# `long`).
    Fixed { signed: bool, bits: u8 },
    /// Python `int`: arbitrary precision, bounded here by
    /// [`PredictLimits::max_int_bits`].
    Unbounded,
    /// A literal whose type the compiler infers from context (Rust `5`);
    /// its value is known, its width is not.
    Literal,
    /// A JavaScript `number` holding an integer that a double represents
    /// exactly: magnitude at most 2^53. Anything outside is not held.
    Number,
}

impl IntType {
    pub const fn fixed(signed: bool, bits: u8) -> Self {
        IntType::Fixed { signed, bits }
    }

    /// The range of a fixed type (`None` for others or 128-bit unsigned,
    /// whose top half is outside what the analysis holds).
    pub fn range(self) -> Option<(i128, i128)> {
        match self {
            IntType::Fixed { signed: true, bits } if (1..=128).contains(&bits) => {
                let max = if bits == 128 {
                    i128::MAX
                } else {
                    (1i128 << (bits - 1)) - 1
                };
                Some((-max - 1, max))
            }
            IntType::Fixed {
                signed: false,
                bits,
            } if (1..=127).contains(&bits) => Some((0, (1i128 << bits) - 1)),
            IntType::Fixed {
                signed: false,
                bits: 128,
            } => Some((0, i128::MAX)),
            IntType::Number => Some((-(1i128 << 53), 1i128 << 53)),
            _ => None,
        }
    }

    /// Wrap `value` into this fixed type (two's complement).
    pub fn wrap(self, value: i128) -> Option<i128> {
        let IntType::Fixed { signed, bits } = self else {
            return None;
        };
        if bits >= 128 {
            return None;
        }
        let modulus = 1i128 << bits;
        let mut v = value.rem_euclid(modulus);
        if signed && v >= modulus / 2 {
            v -= modulus;
        }
        Some(v)
    }
}

/// A primitive value the analysis can hold exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Value {
    Int {
        value: i128,
        ty: IntType,
    },
    Bool(bool),
    /// Python `None`, C# `null`. Rust has none (`Option::None` is an enum
    /// value and is not modelled).
    Null,
}

/// A local the debugger reported for the paused frame, after the
/// language's provider validated its type and text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub name: String,
    pub value: Value,
    /// Where it was observed (`Locals.result`).
    pub origin: String,
}

/// A local the debugger reported but the analysis cannot use, with why
/// (for example `str is not analysed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpaqueLocal {
    pub name: String,
    pub why: String,
}

/// Facts about how the program was built that change semantics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct BuildFacts {
    /// Rust `overflow-checks`; C# `CheckForOverflowUnderflow`. `None` when
    /// not known, which makes overflow outside an explicit context unknown.
    pub overflow_checks: Option<bool>,
}

/// Finite bounds of one prediction. Every one is enforced; hitting one
/// ends the prediction with [`PredictEnd::Limit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PredictLimits {
    /// Larger sources are not parsed.
    pub max_source_bytes: usize,
    /// Syntax nodes visited.
    pub max_nodes: usize,
    /// Expression and block nesting.
    pub max_depth: usize,
    /// Conditions decided.
    pub max_branches: usize,
    /// Statements followed.
    pub max_statements: usize,
    /// Magnitude of an arbitrary-precision integer, in bits.
    pub max_int_bits: u32,
    /// Annotations in a result.
    pub max_items: usize,
    /// Characters of one rendered value.
    pub max_value_chars: usize,
    /// Wall-clock time for one prediction.
    pub time: Duration,
}

impl Default for PredictLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 1024 * 1024,
            max_nodes: 20_000,
            max_depth: 48,
            max_branches: 32,
            max_statements: 64,
            max_int_bits: 120,
            max_items: 64,
            max_value_chars: 48,
            time: Duration::from_millis(250),
        }
    }
}

/// Everything a prediction may look at. Built by the host from one
/// stop; the provider never asks the debugger for more.
#[derive(Debug, Clone)]
pub struct PredictInput {
    /// Debug session id.
    pub session: u64,
    /// Suspend generation: changes on every resume and stop.
    pub suspend: u64,
    pub thread: Option<i64>,
    pub frame: i64,
    /// The editor document showing the file, if open, and its revision.
    pub document: Option<u64>,
    pub revision: u64,
    pub path: PathBuf,
    /// The file's text, checked by the host against what was running.
    pub source: Arc<str>,
    /// The paused line (1-based).
    pub line: u32,
    pub locals: Vec<Local>,
    pub opaque: Vec<OpaqueLocal>,
    pub build: BuildFacts,
    pub limits: PredictLimits,
}

/// One annotation on the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictItem {
    /// 1-based line where the annotated code starts.
    pub line: u32,
    /// Byte range in the source.
    pub range: Range<usize>,
    pub kind: PredictKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PredictKind {
    /// `name` will hold `value` after this statement.
    Assigned { name: String, value: String },
    /// This condition will be true or false.
    Condition(bool),
    /// This branch will not run (lines `line..=last_line`).
    Unreachable { last_line: u32 },
    /// The function will return this value here.
    Returns(Option<String>),
    /// This will fail (panic, exception) with this message.
    Failure(String),
    /// The prediction stops here, for this reason.
    Unknown(String),
}

/// How the prediction ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PredictEnd {
    /// The function returns (with a value, or none).
    Returns { line: u32, value: Option<String> },
    /// A statement will fail.
    Fails { line: u32, message: String },
    /// The outcome of the statement at `line` is not known.
    Unknown { line: u32, reason: String },
    /// The analysed code ends without leaving the function (for example
    /// the end of a script).
    EndOfCode { line: u32 },
    /// A bound was reached.
    Limit(String),
}

/// What a provider predicts for one stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictResult {
    pub items: Vec<PredictItem>,
    /// Lines of the statements that will run, in order, starting with the
    /// paused one.
    pub path: Vec<u32>,
    pub end: PredictEnd,
    /// Observed facts the prediction used.
    pub evidence: Vec<String>,
    /// What it took for granted.
    pub assumptions: Vec<String>,
    /// Some annotations were dropped at [`PredictLimits::max_items`].
    pub truncated: bool,
}

impl PredictResult {
    /// The statement after the paused one, if the prediction reaches it.
    pub fn next_line(&self) -> Option<u32> {
        self.path.get(1).copied()
    }

    /// A result that predicts nothing.
    pub fn unknown(line: u32, reason: impl Into<String>) -> Self {
        Self {
            items: Vec::new(),
            path: Vec::new(),
            end: PredictEnd::Unknown {
                line,
                reason: reason.into(),
            },
            evidence: Vec::new(),
            assumptions: Vec::new(),
            truncated: false,
        }
    }
}

/// Why an interpreter stopped early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    Cancelled,
    Limit(String),
}

/// Bounds and cancellation for one prediction. Interpreters call
/// [`Budget::node`] for every syntax node they look at.
#[derive(Debug)]
pub struct Budget<'a> {
    limits: PredictLimits,
    cancel: &'a CancelToken,
    deadline: Instant,
    nodes: usize,
    branches: usize,
    statements: usize,
}

impl<'a> Budget<'a> {
    pub fn new(limits: PredictLimits, cancel: &'a CancelToken) -> Self {
        Self {
            limits,
            cancel,
            deadline: Instant::now() + limits.time,
            nodes: 0,
            branches: 0,
            statements: 0,
        }
    }

    pub fn limits(&self) -> &PredictLimits {
        &self.limits
    }

    /// Count one node at nesting `depth`.
    pub fn node(&mut self, depth: usize) -> Result<(), Halt> {
        self.nodes += 1;
        if self.cancel.is_cancelled() {
            return Err(Halt::Cancelled);
        }
        if self.nodes > self.limits.max_nodes {
            return Err(Halt::Limit("too much code to analyse".into()));
        }
        if depth > self.limits.max_depth {
            return Err(Halt::Limit("the code is nested too deeply".into()));
        }
        if self.nodes.is_multiple_of(64) && Instant::now() >= self.deadline {
            return Err(Halt::Limit("the analysis took too long".into()));
        }
        Ok(())
    }

    pub fn branch(&mut self) -> Result<(), Halt> {
        self.branches += 1;
        if self.branches > self.limits.max_branches {
            return Err(Halt::Limit("too many conditions".into()));
        }
        Ok(())
    }

    pub fn statement(&mut self) -> Result<(), Halt> {
        self.statements += 1;
        if self.cancel.is_cancelled() {
            return Err(Halt::Cancelled);
        }
        if self.statements > self.limits.max_statements {
            return Err(Halt::Limit("too many statements".into()));
        }
        Ok(())
    }

    /// Whether an arbitrary-precision integer is within bounds.
    pub fn int_fits(&self, value: i128) -> bool {
        let bits = 128 - value.unsigned_abs().leading_zeros();
        bits <= self.limits.max_int_bits
    }
}

/// Collects annotations within the result limits.
#[derive(Debug)]
pub struct Recorder {
    items: Vec<PredictItem>,
    path: Vec<u32>,
    evidence: Vec<String>,
    assumptions: Vec<String>,
    truncated: bool,
    max_items: usize,
    max_value_chars: usize,
}

impl Recorder {
    pub fn new(limits: &PredictLimits) -> Self {
        Self {
            items: Vec::new(),
            path: Vec::new(),
            evidence: Vec::new(),
            assumptions: Vec::new(),
            truncated: false,
            max_items: limits.max_items,
            max_value_chars: limits.max_value_chars,
        }
    }

    /// A statement will run.
    pub fn step(&mut self, line: u32) {
        if self.path.len() < self.max_items {
            self.path.push(line);
        } else {
            self.truncated = true;
        }
    }

    pub fn item(&mut self, line: u32, range: Range<usize>, kind: PredictKind) {
        if self.items.len() < self.max_items {
            self.items.push(PredictItem { line, range, kind });
        } else {
            self.truncated = true;
        }
    }

    /// Shorten a rendered value to the configured length.
    pub fn clip(&self, text: String) -> String {
        if text.chars().count() <= self.max_value_chars {
            return text;
        }
        let mut out: String = text
            .chars()
            .take(self.max_value_chars.saturating_sub(1))
            .collect();
        out.push('…');
        out
    }

    pub fn evidence(&mut self, text: String) {
        if !self.evidence.contains(&text) && self.evidence.len() < self.max_items {
            self.evidence.push(text);
        }
    }

    pub fn assume(&mut self, text: &str) {
        if !self.assumptions.iter().any(|a| a == text) {
            self.assumptions.push(text.to_owned());
        }
    }

    pub fn finish(self, end: PredictEnd) -> PredictResult {
        PredictResult {
            items: self.items,
            path: self.path,
            end,
            evidence: self.evidence,
            assumptions: self.assumptions,
            truncated: self.truncated,
        }
    }
}

/// Parse a decimal integer (optional leading `-`) exactly; anything else,
/// including spaces, `+` and leading zeros, is refused.
pub fn parse_decimal(text: &str) -> Option<i128> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || text == "-0"
    {
        return None;
    }
    text.parse().ok()
}

/// What a statically reported hazard would do if the code ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HazardKind {
    /// A value that may be null or `None` is dereferenced, called or
    /// indexed.
    Null,
    /// The analyser reports that the code can throw or fail.
    Exception,
    /// A resource is not released, or is used in an invalid state.
    Lifecycle,
}

impl HazardKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Null => "possible null dereference",
            Self::Exception => "possible exception",
            Self::Lifecycle => "resource lifecycle",
        }
    }
}

/// Diagnostics from this language's compilers and analysers that
/// prediction reads as hazards (contract 3.28, P4-027). A diagnostic
/// matches when its source is one of `sources` (compared without case;
/// empty: any source) and its code is one of `codes` (exact) or starts
/// with one of `code_prefixes`. Prediction only reads diagnostics the
/// language's tools already published: nothing is run for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PredictionHazard {
    pub kind: HazardKind,
    pub sources: &'static [&'static str],
    pub codes: &'static [&'static str],
    pub code_prefixes: &'static [&'static str],
}

impl PredictionHazard {
    /// Whether a diagnostic with this source and code is this hazard.
    pub fn matches(&self, source: Option<&str>, code: Option<&str>) -> bool {
        let source_ok = self.sources.is_empty()
            || source.is_some_and(|s| self.sources.iter().any(|x| x.eq_ignore_ascii_case(s)));
        let Some(code) = code else {
            return false;
        };
        source_ok
            && (self.codes.contains(&code)
                || self.code_prefixes.iter().any(|p| code.starts_with(p)))
    }
}

/// The hazard kind of a diagnostic, from the first matching entry.
pub fn hazard_of(
    hazards: &[PredictionHazard],
    source: Option<&str>,
    code: Option<&str>,
) -> Option<HazardKind> {
    hazards
        .iter()
        .find(|h| h.matches(source, code))
        .map(|h| h.kind)
}

/// The evidence line for an observed local the prediction used:
/// `name = value (observed, origin)`. Hosts read it back with
/// [`parse_observed`] to explain which inputs were observed.
pub fn observed_evidence(name: &str, value: &str, origin: &str) -> String {
    format!("{name} = {value} (observed, {origin})")
}

/// Name, value and origin of an evidence line made by
/// [`observed_evidence`].
pub fn parse_observed(text: &str) -> Option<(&str, &str, &str)> {
    let body = text.strip_suffix(')')?;
    let (head, origin) = body.rsplit_once(" (observed, ")?;
    let (name, value) = head.split_once(" = ")?;
    Some((name, value, origin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_wrapping() {
        assert_eq!(IntType::fixed(true, 8).range(), Some((-128, 127)));
        assert_eq!(IntType::fixed(false, 8).range(), Some((0, 255)));
        assert_eq!(
            IntType::fixed(true, 128).range(),
            Some((i128::MIN, i128::MAX))
        );
        assert_eq!(IntType::Unbounded.range(), None);
        assert_eq!(IntType::fixed(true, 8).wrap(128), Some(-128));
        assert_eq!(IntType::fixed(false, 8).wrap(-1), Some(255));
        assert_eq!(
            IntType::fixed(true, 32).wrap(1 << 31),
            Some(i32::MIN.into())
        );
        assert_eq!(IntType::fixed(true, 128).wrap(5), None);
    }

    #[test]
    fn decimals_are_exact() {
        assert_eq!(parse_decimal("-7"), Some(-7));
        assert_eq!(parse_decimal("0"), Some(0));
        for bad in [
            "", "-", "+1", " 1", "1 ", "07", "-0", "1.0", "'\\x05'", "0x10",
        ] {
            assert_eq!(parse_decimal(bad), None, "{bad}");
        }
    }

    #[test]
    fn budget_counts_and_cancels() {
        let cancel = CancelToken::new();
        let limits = PredictLimits {
            max_nodes: 3,
            max_depth: 2,
            max_int_bits: 8,
            ..PredictLimits::default()
        };
        let mut budget = Budget::new(limits, &cancel);
        assert!(budget.node(3).is_err());
        assert!(budget.node(0).is_ok());
        assert!(budget.node(0).is_ok());
        assert!(matches!(budget.node(0), Err(Halt::Limit(_))));
        let mut budget = Budget::new(PredictLimits::default(), &cancel);
        cancel.cancel();
        assert_eq!(budget.node(0), Err(Halt::Cancelled));
        let small = Budget::new(limits, &cancel);
        assert!(small.int_fits(255) && small.int_fits(-255));
        assert!(!small.int_fits(256));
    }
}

/// Builds inputs for interpreter tests (feature `testing`, for the tests of
/// the ecosystem crates).
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;

    pub fn input(source: &str, line: u32, locals: &[(&str, Value)]) -> PredictInput {
        PredictInput {
            session: 1,
            suspend: 1,
            thread: Some(1),
            frame: 1,
            document: None,
            revision: 0,
            path: PathBuf::from("test"),
            source: Arc::from(source),
            line,
            locals: locals
                .iter()
                .map(|(name, value)| Local {
                    name: (*name).to_owned(),
                    value: *value,
                    origin: format!("Locals.{name}"),
                })
                .collect(),
            opaque: Vec::new(),
            build: BuildFacts::default(),
            limits: PredictLimits::default(),
        }
    }

    pub fn assigned(result: &PredictResult) -> Vec<(String, String)> {
        result
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                PredictKind::Assigned { name, value } => Some((name.clone(), value.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn conditions(result: &PredictResult) -> Vec<(u32, bool)> {
        result
            .items
            .iter()
            .filter_map(|i| match i.kind {
                PredictKind::Condition(b) => Some((i.line, b)),
                _ => None,
            })
            .collect()
    }

    pub fn unreachable(result: &PredictResult) -> Vec<(u32, u32)> {
        result
            .items
            .iter()
            .filter_map(|i| match i.kind {
                PredictKind::Unreachable { last_line } => Some((i.line, last_line)),
                _ => None,
            })
            .collect()
    }

    pub fn int(value: i128, ty: IntType) -> Value {
        Value::Int { value, ty }
    }

    #[test]
    fn hazards_match_source_and_code_and_observed_evidence_round_trips() {
        const H: &[PredictionHazard] = &[PredictionHazard {
            kind: HazardKind::Null,
            sources: &["Pyright"],
            codes: &["reportOptionalMemberAccess"],
            code_prefixes: &["CS86"],
        }];
        assert_eq!(
            hazard_of(H, Some("pyright"), Some("reportOptionalMemberAccess")),
            Some(HazardKind::Null)
        );
        assert_eq!(
            hazard_of(H, Some("Ruff"), Some("reportOptionalMemberAccess")),
            None
        );
        assert_eq!(hazard_of(H, Some("Pyright"), None), None);
        assert_eq!(
            hazard_of(H, Some("Pyright"), Some("CS8602")),
            Some(HazardKind::Null)
        );
        assert_eq!(
            hazard_of(H, None, Some("CS8602")),
            None,
            "a source is required"
        );
        let line = observed_evidence("user", "None", "Locals.user");
        assert_eq!(parse_observed(&line), Some(("user", "None", "Locals.user")));
        assert_eq!(parse_observed("the source matches what was running"), None);
    }
}

#[cfg(feature = "tree-sitter")]
pub use crate::predict_syntax::{last_line_of, line_of, node_at_line, operator, parse};
