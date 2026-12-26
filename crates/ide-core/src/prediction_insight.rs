//! What a prediction rests on (P4-027): for each annotation, the inputs
//! it used and how each is known; the variables' predicted state for the
//! rest of the function; the hazards the language's own analysers
//! reported on the predicted path; and where a breakpoint would show what
//! prediction could not.
//!
//! Everything here is derived from one finished prediction, its input
//! and diagnostics the language's tools already published. Nothing runs
//! and the debugger is not asked anything. Bounded by the prediction's
//! own limits and the constants below.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use ide_languages::predict::{
    HazardKind, PredictEnd, PredictInput, PredictKind, PredictResult, Value, parse_observed,
};
use ide_languages::provider::ProviderId;

/// Inputs listed for one annotation.
pub const MAX_INPUTS: usize = 8;
/// Variables listed in the state summary.
pub const MAX_STATE: usize = 16;
/// Hazards kept for one prediction.
pub const MAX_HAZARDS: usize = 16;
/// Candidate diagnostics taken from one file.
pub const MAX_CANDIDATES: usize = 64;

/// A prediction for an agent session's stop.
#[derive(Debug, Clone)]
pub(crate) enum AgentPrediction {
    /// Being computed (or waiting for the frame's locals): ask again.
    Pending,
    Ready(PredictionFor),
    Unavailable(String),
}

/// A finished prediction and what it was computed from.
#[derive(Debug, Clone)]
pub(crate) struct PredictionFor {
    pub(crate) stop: u64,
    pub(crate) frame: i64,
    pub(crate) path: PathBuf,
    pub(crate) line: u32,
    pub(crate) revision: u64,
    pub(crate) provider: ProviderId,
    pub(crate) result: Arc<PredictResult>,
    pub(crate) insight: Arc<PredictionInsight>,
}

/// How an input of a prediction is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputClass {
    /// The debugger showed this value at the stop.
    Observed,
    /// Written in the source (a literal), or reported by the language's
    /// compiler or analyser.
    Static,
    /// Taken from an earlier prediction, or not known at all: right only
    /// if everything before it was predicted right.
    Speculative,
}

impl InputClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::Static => "static",
            Self::Speculative => "speculative",
        }
    }
}

/// One input of an annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFact {
    pub name: String,
    /// Its value, when known.
    pub value: Option<String>,
    pub class: InputClass,
    /// Where it comes from, as words.
    pub source: String,
}

impl InputFact {
    /// `line = 2 (observed in Locals.line)`, `10 (static: written in the
    /// source)`.
    pub fn text(&self) -> String {
        let source = match self.class {
            InputClass::Observed => self.source.clone(),
            class => format!("{}: {}", class.label(), self.source),
        };
        match &self.value {
            Some(v) => format!("{} = {v} ({source})", self.name),
            None => format!("{} ({source})", self.name),
        }
    }
}

/// Why one annotation says what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemExplanation {
    pub line: u32,
    pub inputs: Vec<InputFact>,
    /// Inputs beyond [`MAX_INPUTS`] were left out.
    pub more: bool,
}

/// A diagnostic of the file that may be a hazard: taken on the owner
/// thread, matched against the predicted path on the worker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HazardCandidate {
    /// 1-based line.
    pub line: u32,
    /// 0-based line and UTF-16 columns of the diagnostic's start and end.
    pub start: (u32, u32),
    pub end: (u32, u32),
    pub kind: HazardKind,
    /// `source/code`.
    pub rule: String,
    pub message: String,
}

/// A hazard on the predicted path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticHazard {
    pub line: u32,
    pub kind: HazardKind,
    pub rule: String,
    pub message: String,
    /// A value the stop observed or prediction derived that makes the
    /// hazard real here (for example the dereferenced name is `None`).
    pub because: Option<InputFact>,
}

/// Where a breakpoint would show what prediction could not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedBreakpoint {
    pub path: PathBuf,
    pub line: u32,
    pub reason: String,
}

/// Everything derived from one prediction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PredictionInsight {
    pub explanations: Vec<ItemExplanation>,
    /// Each variable's last predicted value, in the order first assigned.
    pub state: Vec<(String, String)>,
    pub state_more: bool,
    pub hazards: Vec<StaticHazard>,
    pub suggestion: Option<SuggestedBreakpoint>,
}

/// Derive the insight of `result`, predicted from `input` (whose source
/// is the checked text), with `candidates` from the file's diagnostics.
pub fn derive(
    input: &PredictInput,
    result: &PredictResult,
    candidates: &[HazardCandidate],
) -> PredictionInsight {
    let source = &*input.source;
    // Observed locals the provider said it used.
    let observed: HashMap<&str, (&str, &str)> = result
        .evidence
        .iter()
        .filter_map(|e| parse_observed(e))
        .map(|(name, value, origin)| (name, (value, origin)))
        .collect();
    // Locals observed as null, used or not: a hazard can rest on a value
    // the interpreter never reached (it stopped at a call before it).
    let nulls: HashMap<&str, &str> = input
        .locals
        .iter()
        .filter(|l| l.value == Value::Null)
        .map(|l| (l.name.as_str(), l.origin.as_str()))
        .collect();
    let opaque: HashMap<&str, &str> = input
        .opaque
        .iter()
        .map(|o| (o.name.as_str(), o.why.as_str()))
        .collect();
    let mut insight = PredictionInsight::default();
    // Names assigned so far: name -> (line, value).
    let mut assigned: HashMap<String, (u32, String)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in &result.items {
        let text = source.get(item.range.clone()).unwrap_or("");
        let target = match &item.kind {
            PredictKind::Assigned { name, .. } => Some(name.as_str()),
            _ => None,
        };
        let classify = |name: &str| -> Option<InputFact> {
            if let Some((line, value)) = assigned.get(name) {
                return Some(InputFact {
                    name: name.to_owned(),
                    class: InputClass::Speculative,
                    value: Some(value.clone()),
                    source: format!("predicted at line {line}"),
                });
            }
            if let Some((value, origin)) = observed.get(name) {
                return Some(InputFact {
                    name: name.to_owned(),
                    class: InputClass::Observed,
                    value: Some((*value).to_owned()),
                    source: format!("observed in {origin}"),
                });
            }
            opaque.get(name).map(|why| InputFact {
                name: name.to_owned(),
                class: InputClass::Speculative,
                value: None,
                source: format!("not known, {why}"),
            })
        };
        if !matches!(
            item.kind,
            PredictKind::Unreachable { .. } | PredictKind::Unknown(_)
        ) {
            let mut inputs = Vec::new();
            let mut more = false;
            let mut seen: Vec<&str> = Vec::new();
            for token in tokens(text) {
                let fact = match token {
                    Token::Name(name) => {
                        // The assignment's own target is its output.
                        if Some(name) == target && seen.is_empty() && inputs.is_empty() {
                            seen.push(name);
                            continue;
                        }
                        classify(name)
                    }
                    Token::Number(n) => Some(InputFact {
                        name: n.to_owned(),
                        class: InputClass::Static,
                        value: None,
                        source: "written in the source".into(),
                    }),
                };
                let Some(fact) = fact else { continue };
                if seen.contains(&fact.name.as_str()) {
                    continue;
                }
                if inputs.len() == MAX_INPUTS {
                    more = true;
                    break;
                }
                seen.push(match token {
                    Token::Name(n) | Token::Number(n) => n,
                });
                inputs.push(fact);
            }
            insight.explanations.push(ItemExplanation {
                line: item.line,
                inputs,
                more,
            });
        }
        if let PredictKind::Assigned { name, value } = &item.kind {
            if !assigned.contains_key(name) {
                order.push(name.clone());
            }
            assigned.insert(name.clone(), (item.line, value.clone()));
        }
    }
    for name in order {
        if insight.state.len() == MAX_STATE {
            insight.state_more = true;
            break;
        }
        let value = assigned[&name].1.clone();
        insight.state.push((name, value));
    }
    // Hazards on the lines that will run (and the failing line).
    let mut lines: Vec<u32> = result.path.clone();
    if let PredictEnd::Fails { line, .. } | PredictEnd::Unknown { line, .. } = &result.end {
        lines.push(*line);
    }
    let source_lines: Vec<&str> = source.split('\n').collect();
    for c in candidates {
        if insight.hazards.len() == MAX_HAZARDS {
            break;
        }
        if !lines.contains(&c.line) {
            continue;
        }
        let because = (c.kind == HazardKind::Null)
            .then(|| null_in(&source_lines, c, &assigned, &observed, &nulls))
            .flatten();
        insight.hazards.push(StaticHazard {
            line: c.line,
            kind: c.kind,
            rule: c.rule.clone(),
            message: c.message.clone(),
            because,
        });
    }
    if let PredictEnd::Unknown { line, reason } = &result.end
        && *line != input.line
    {
        insight.suggestion = Some(SuggestedBreakpoint {
            path: input.path.clone(),
            line: *line,
            reason: reason.clone(),
        });
    }
    insight
}

/// A null value the hazard's code uses: a name inside the diagnostic's
/// range (TypeScript and C# mark the value), else the receiver just
/// before it (Pyright marks the member: `user.upper` marks `upper`).
fn null_in(
    lines: &[&str],
    c: &HazardCandidate,
    assigned: &HashMap<String, (u32, String)>,
    observed: &HashMap<&str, (&str, &str)>,
    nulls: &HashMap<&str, &str>,
) -> Option<InputFact> {
    let names = |text: &str| -> Vec<String> {
        tokens(text)
            .filter_map(|t| match t {
                Token::Name(n) => Some(n.to_owned()),
                Token::Number(_) => None,
            })
            .collect()
    };
    let inside = span(lines, c.start, c.end)?;
    if let Some(fact) = names(inside)
        .iter()
        .find_map(|n| null_value(n, assigned, observed, nulls))
    {
        return Some(fact);
    }
    let before = span(lines, (c.start.0, 0), c.start)?;
    let receiver = before.trim_end().strip_suffix('.')?.trim_end();
    let start = receiver
        .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .map_or(0, |i| i + 1);
    null_value(&receiver[start..], assigned, observed, nulls)
}

/// The null value `name` holds here, if prediction knows one.
fn null_value(
    name: &str,
    assigned: &HashMap<String, (u32, String)>,
    observed: &HashMap<&str, (&str, &str)>,
    nulls: &HashMap<&str, &str>,
) -> Option<InputFact> {
    let null = |v: &str| matches!(v, "None" | "null" | "nullptr" | "undefined");
    if let Some((line, value)) = assigned.get(name) {
        return null(value).then(|| InputFact {
            name: name.to_owned(),
            class: InputClass::Speculative,
            value: Some(value.clone()),
            source: format!("predicted at line {line}"),
        });
    }
    let Some((value, origin)) = observed.get(name) else {
        return nulls.get(name).map(|origin| InputFact {
            name: name.to_owned(),
            value: None,
            class: InputClass::Observed,
            source: format!("observed as null in {origin}"),
        });
    };
    null(value).then(|| InputFact {
        name: name.to_owned(),
        class: InputClass::Observed,
        value: Some((*value).to_owned()),
        source: format!("observed in {origin}"),
    })
}

/// The source between two 0-based (line, UTF-16 column) positions.
fn span<'a>(lines: &[&'a str], start: (u32, u32), end: (u32, u32)) -> Option<&'a str> {
    if start.0 != end.0 {
        return lines.get(start.0 as usize).copied();
    }
    let line = lines.get(start.0 as usize)?;
    let byte = |col: u32| {
        let mut units = 0u32;
        for (i, ch) in line.char_indices() {
            if units >= col {
                return i;
            }
            units += ch.len_utf16() as u32;
        }
        line.len()
    };
    line.get(byte(start.1)..byte(end.1).max(byte(start.1)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Number(&'a str),
}

/// Names and numbers of a piece of code, skipping member names (after
/// `.`), string contents and comments as far as a token scan can tell.
fn tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    let bytes = text.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' || b == b'\'' {
                // Skip a string literal.
                i += 1;
                while i < bytes.len() && bytes[i] != b {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            if b == b'#' || (b == b'/' && bytes.get(i + 1) == Some(&b'/')) {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let member = text[..start].trim_end().ends_with('.')
                    && !text[..start].trim_end().ends_with("..");
                if member {
                    continue;
                }
                return Some(Token::Name(&text[start..i]));
            }
            if b.is_ascii_digit() {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                return Some(Token::Number(&text[start..i]));
            }
            i += 1;
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_languages::predict::{
        BuildFacts, IntType, Local, OpaqueLocal, PredictItem, PredictLimits,
    };
    use std::sync::Arc;

    fn input(source: &str, line: u32) -> PredictInput {
        PredictInput {
            session: 1,
            suspend: 1,
            thread: None,
            frame: 1,
            document: None,
            revision: 0,
            path: PathBuf::from("/w/a.py"),
            source: Arc::from(source),
            line,
            locals: vec![Local {
                name: "n".into(),
                value: Value::Int {
                    value: 2,
                    ty: IntType::Unbounded,
                },
                origin: "Locals.n".into(),
            }],
            opaque: vec![OpaqueLocal {
                name: "s".into(),
                why: "str is not analysed".into(),
            }],
            build: BuildFacts::default(),
            limits: PredictLimits::default(),
        }
    }

    fn item(source: &str, line: u32, text: &str, kind: PredictKind) -> PredictItem {
        let start = source.find(text).unwrap();
        PredictItem {
            line,
            range: start..start + text.len(),
            kind,
        }
    }

    #[test]
    fn inputs_are_classed_observed_static_or_speculative() {
        let src = "def f(n, s):\n    m = n + 1\n    k = m * 3 + len(s)\n    return k\n";
        let result = PredictResult {
            items: vec![
                item(
                    src,
                    2,
                    "m = n + 1",
                    PredictKind::Assigned {
                        name: "m".into(),
                        value: "3".into(),
                    },
                ),
                item(
                    src,
                    3,
                    "k = m * 3 + len(s)",
                    PredictKind::Unknown("calls".into()),
                ),
            ],
            path: vec![2, 3],
            end: PredictEnd::Unknown {
                line: 3,
                reason: "calls are not followed".into(),
            },
            evidence: vec![
                "the source matches what was running".into(),
                "n = 2 (observed, Locals.n)".into(),
            ],
            assumptions: vec![],
            truncated: false,
        };
        let insight = derive(&input(src, 2), &result, &[]);
        let first = &insight.explanations[0];
        assert_eq!(first.line, 2);
        let classes: Vec<_> = first
            .inputs
            .iter()
            .map(|i| (i.name.as_str(), i.class))
            .collect();
        assert_eq!(
            classes,
            [("n", InputClass::Observed), ("1", InputClass::Static)]
        );
        assert_eq!(first.inputs[0].text(), "n = 2 (observed in Locals.n)");
        assert_eq!(first.inputs[1].text(), "1 (static: written in the source)");
        // An Unknown item is not explained; the end is suggested instead.
        assert_eq!(insight.explanations.len(), 1);
        assert_eq!(insight.state, [("m".to_string(), "3".to_string())]);
        let s = insight.suggestion.expect("suggested");
        assert_eq!((s.line, s.reason.as_str()), (3, "calls are not followed"));
    }

    #[test]
    fn a_predicted_value_is_speculative_and_no_breakpoint_is_suggested_at_the_stop() {
        let src = "a = n\nb = a + n\n";
        let result = PredictResult {
            items: vec![
                item(
                    src,
                    1,
                    "a = n",
                    PredictKind::Assigned {
                        name: "a".into(),
                        value: "2".into(),
                    },
                ),
                item(
                    src,
                    2,
                    "b = a + n",
                    PredictKind::Assigned {
                        name: "b".into(),
                        value: "4".into(),
                    },
                ),
            ],
            path: vec![1, 2],
            end: PredictEnd::Unknown {
                line: 1,
                reason: "x".into(),
            },
            evidence: vec!["n = 2 (observed, Locals.n)".into()],
            assumptions: vec![],
            truncated: false,
        };
        let insight = derive(&input(src, 1), &result, &[]);
        let second = &insight.explanations[1];
        assert_eq!(second.inputs[0].name, "a");
        assert_eq!(second.inputs[0].class, InputClass::Speculative);
        assert_eq!(
            second.inputs[0].text(),
            "a = 2 (speculative: predicted at line 1)"
        );
        assert_eq!(second.inputs[1].class, InputClass::Observed);
        assert!(insight.suggestion.is_none(), "already stopped there");
    }

    #[test]
    fn a_static_null_hazard_on_the_path_names_the_observed_none() {
        let src = "def f(user):\n    return user.name\n";
        let result = PredictResult {
            items: vec![],
            path: vec![2],
            end: PredictEnd::Unknown {
                line: 2,
                reason: "attributes are not followed".into(),
            },
            evidence: vec!["user = None (observed, Locals.user)".into()],
            assumptions: vec![],
            truncated: false,
        };
        let candidates = [
            HazardCandidate {
                line: 2,
                start: (1, 11),
                end: (1, 20),
                kind: HazardKind::Null,
                rule: "Pyright/reportOptionalMemberAccess".into(),
                message: "\"name\" is not a known attribute of \"None\"".into(),
            },
            HazardCandidate {
                line: 9,
                start: (8, 0),
                end: (8, 1),
                kind: HazardKind::Null,
                rule: "Pyright/reportOptionalMemberAccess".into(),
                message: "off the path".into(),
            },
        ];
        let insight = derive(&input(src, 2), &result, &candidates);
        assert_eq!(insight.hazards.len(), 1, "only hazards on the path");
        let because = insight.hazards[0].because.as_ref().expect("observed None");
        assert_eq!(because.name, "user");
        assert_eq!(because.class, InputClass::Observed);
        // Pyright marks only the member: the receiver before it is used.
        let member = HazardCandidate {
            start: (1, 16),
            end: (1, 20),
            ..candidates[0].clone()
        };
        let insight = derive(&input(src, 2), &result, &[member]);
        let because = insight.hazards[0].because.as_ref().expect("receiver");
        assert_eq!(because.text(), "user = None (observed in Locals.user)");
        // A null local the interpreter never reached still counts.
        let mut unused = input(src, 2);
        unused.locals.push(Local {
            name: "user".into(),
            value: Value::Null,
            origin: "Locals.user".into(),
        });
        let quiet = PredictResult {
            evidence: vec![],
            ..result.clone()
        };
        let insight = derive(&unused, &quiet, &candidates);
        let because = insight.hazards[0].because.as_ref().expect("local");
        assert_eq!(because.text(), "user (observed as null in Locals.user)");
    }

    #[test]
    fn member_names_strings_and_comments_are_not_inputs() {
        let found: Vec<_> = tokens("x.y + \"z\" + w # v").collect();
        assert_eq!(found, [Token::Name("x"), Token::Name("w")]);
    }
}
