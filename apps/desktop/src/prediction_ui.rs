//! How a debugger prediction is shown: short notes at the end of lines
//! (each starting with "predicted" or "prediction stops", so the meaning
//! never rests on colour), struck-through unreachable lines, a gutter
//! marker on the next statement, and a summary in the Debug panel with
//! the evidence and assumptions.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
use ide_core::prediction::PredictionView;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteKind {
    Value,
    Failure,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNote {
    pub text: String,
    pub kind: NoteKind,
}

/// Notes by 1-based line.
pub fn notes(result: &PredictResult) -> BTreeMap<u32, Vec<LineNote>> {
    let mut out: BTreeMap<u32, Vec<LineNote>> = BTreeMap::new();
    for item in &result.items {
        let (text, kind) = match &item.kind {
            PredictKind::Assigned { name, value } => {
                (format!("predicted: {name} = {value}"), NoteKind::Value)
            }
            PredictKind::Condition(b) => (format!("predicted: condition {b}"), NoteKind::Value),
            PredictKind::Returns(Some(value)) => {
                (format!("predicted return: {value}"), NoteKind::Value)
            }
            PredictKind::Returns(None) => ("predicted return".into(), NoteKind::Value),
            PredictKind::Failure(message) => {
                (format!("predicted failure: {message}"), NoteKind::Failure)
            }
            PredictKind::Unknown(reason) => {
                (format!("prediction stops: {reason}"), NoteKind::Unknown)
            }
            PredictKind::Unreachable { .. } => continue,
        };
        out.entry(item.line)
            .or_default()
            .push(LineNote { text, kind });
    }
    out
}

/// Lines that will not run (1-based, inclusive).
pub fn unreachable(result: &PredictResult) -> Vec<RangeInclusive<u32>> {
    result
        .items
        .iter()
        .filter_map(|i| match i.kind {
            PredictKind::Unreachable { last_line } => Some(i.line..=last_line),
            _ => None,
        })
        .collect()
}

/// Evidence and assumptions, for a tooltip.
pub fn explanation(result: &PredictResult) -> String {
    let mut text = String::from("Predicted from the source and observed values; nothing was run.");
    if !result.evidence.is_empty() {
        text.push_str("\nEvidence:");
        for e in &result.evidence {
            text.push_str(&format!("\n• {e}"));
        }
    }
    if !result.assumptions.is_empty() {
        text.push_str("\nAssumptions:");
        for a in &result.assumptions {
            text.push_str(&format!("\n• {a}"));
        }
    }
    if result.truncated {
        text.push_str("\nSome annotations were left out (limit reached).");
    }
    text
}

/// One line for the Debug panel.
pub fn status(view: &PredictionView) -> Option<String> {
    Some(match view {
        PredictionView::Hidden => return None,
        PredictionView::Off => "Prediction is off.".into(),
        PredictionView::Waiting => "Predicting…".into(),
        PredictionView::Unavailable(why) => format!("No prediction: {why}"),
        PredictionView::Ready { result, .. } => {
            let next = result
                .next_line()
                .map(|l| format!("next line {l}; "))
                .unwrap_or_default();
            let end = match &result.end {
                PredictEnd::Returns {
                    line,
                    value: Some(v),
                } => {
                    format!("predicted return {v} at line {line}")
                }
                PredictEnd::Returns { line, value: None } => {
                    format!("predicted return at line {line}")
                }
                PredictEnd::Fails { line, message } => {
                    format!("predicted failure at line {line}: {message}")
                }
                PredictEnd::Unknown { line, reason } => {
                    format!("prediction stops at line {line}: {reason}")
                }
                PredictEnd::EndOfCode { line } => format!("runs to the end (line {line})"),
                PredictEnd::Limit(why) => format!("prediction stopped: {why}"),
            };
            format!("Prediction: {next}{end}.")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::languages::predict::PredictItem;

    #[test]
    fn notes_say_predicted_and_never_observed() {
        let result = PredictResult {
            items: vec![
                PredictItem {
                    line: 2,
                    range: 0..1,
                    kind: PredictKind::Assigned {
                        name: "y".into(),
                        value: "20".into(),
                    },
                },
                PredictItem {
                    line: 3,
                    range: 0..1,
                    kind: PredictKind::Condition(false),
                },
                PredictItem {
                    line: 4,
                    range: 0..1,
                    kind: PredictKind::Unreachable { last_line: 5 },
                },
                PredictItem {
                    line: 6,
                    range: 0..1,
                    kind: PredictKind::Returns(Some("4".into())),
                },
                PredictItem {
                    line: 7,
                    range: 0..1,
                    kind: PredictKind::Failure("boom".into()),
                },
            ],
            path: vec![2, 3, 6],
            end: PredictEnd::Fails {
                line: 7,
                message: "boom".into(),
            },
            evidence: vec!["line = 2 (observed, Locals.line)".into()],
            assumptions: vec!["something".into()],
            truncated: false,
        };
        let notes = notes(&result);
        assert_eq!(notes[&2][0].text, "predicted: y = 20");
        assert_eq!(notes[&3][0].text, "predicted: condition false");
        assert_eq!(notes[&6][0].text, "predicted return: 4");
        assert_eq!(notes[&7][0].kind, NoteKind::Failure);
        assert!(
            notes
                .values()
                .flatten()
                .all(|n| n.text.starts_with("predicted"))
        );
        assert_eq!(unreachable(&result), [4..=5]);
        let text = explanation(&result);
        assert!(text.contains("observed, Locals.line") && text.contains("something"));
        let status = status(&PredictionView::Ready {
            path: "x".into(),
            result: std::sync::Arc::new(result),
        })
        .unwrap();
        assert_eq!(
            status,
            "Prediction: next line 3; predicted failure at line 7: boom."
        );
    }
}
