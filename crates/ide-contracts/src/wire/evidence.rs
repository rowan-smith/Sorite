//! Evidence records (ADR 0077, agentic operation spec 6.8): what a run
//! observed, what Sorite predicted, and what a model supposes, as typed
//! records rather than prose.
//!
//! Shared vocabulary: agent sessions record them (AG-009); predictive
//! debugging extensions (P4-027) and AI workflows (P4-034) read and write
//! the same kinds rather than defining their own. A record never changes
//! kind: a hypothesis stays a hypothesis whatever it agrees with.

use serde::{Deserialize, Serialize};

/// An evidence record's id, unique within one agent session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EvidenceId(pub u64);

/// Longest summary or claim text kept in a record, in characters.
pub const MAX_EVIDENCE_TEXT: usize = 1024;
/// Most evidence ids one hypothesis cites.
pub const MAX_CITATIONS: usize = 16;
/// Most claims in one diagnosis.
pub const MAX_CLAIMS: usize = 16;

/// Something a subsystem saw happen: a debugger stop and its values, a
/// test result, a profiler sample, a diagnostic, an exit code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    /// `debugger`, `tests`, `profiler`, `diagnostics`, `process`.
    pub subsystem: String,
    /// The resource, as the subsystem names it (`debug session 3`).
    pub resource: String,
    /// The stop or run generation it was seen at; the record is stale
    /// once the resource moved past it.
    pub generation: u64,
    /// Milliseconds since the agent session began.
    pub at_ms: u64,
    /// Hash of the value as it was returned (not the value: records keep
    /// no program data).
    pub value_hash: u64,
    /// What was read (`variables 100`), bounded.
    pub summary: String,
}

/// What Sorite's deterministic analysis says will happen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Predicted {
    /// `prediction` (Phase 3 020, ADR 0023) or a static analysis.
    pub method: String,
    /// The language provider that computed it.
    pub provider: String,
    /// The file's revision the prediction read (0 for a file not open).
    pub revision: u64,
    /// The stop it was computed at, and the resource.
    pub resource: String,
    pub generation: u64,
    /// Why it could not decide, where it could not.
    pub unknown: Option<String>,
    pub value_hash: u64,
}

/// What a model supposes. Never evidence by itself: it cites evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hypothesis {
    /// The agent run and its turn (the session's operation count when it
    /// was recorded).
    pub run: u64,
    pub turn: u64,
    pub claim: String,
    pub cites: Vec<EvidenceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EvidenceKind {
    Observed(Observed),
    Predicted(Predicted),
    Hypothesis(Hypothesis),
}

impl EvidenceKind {
    /// `observed`, `predicted`, `hypothesis`: the role the interface
    /// renders (never by colour alone).
    pub fn role(&self) -> &'static str {
        match self {
            EvidenceKind::Observed(_) => "observed",
            EvidenceKind::Predicted(_) => "predicted",
            EvidenceKind::Hypothesis(_) => "hypothesis",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRecord {
    pub id: EvidenceId,
    #[serde(flatten)]
    pub kind: EvidenceKind,
}

/// How one cited record stands now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Citation {
    /// Observed and still current.
    Current { id: EvidenceId },
    /// A prediction (current or not): it supports nothing by itself.
    Predicted { id: EvidenceId },
    /// Observed at a generation the resource has moved past.
    Stale { id: EvidenceId },
    /// Another hypothesis: support is not transitive.
    Hypothesis { id: EvidenceId },
    /// No such record (never made, or dropped at the bound).
    Unknown { id: EvidenceId },
}

/// One claim of a diagnosis and its support, resolved by the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "support", rename_all = "camelCase")]
pub enum Support {
    /// Cites at least one current observation, and nothing stale or
    /// unknown.
    Supported,
    /// Cites only predictions (and current observations of nothing).
    PredictionOnly,
    /// Cites nothing, or something stale, unknown or another hypothesis;
    /// the reason says which.
    Unsupported { reason: String },
}

impl Support {
    /// Decide a claim's support from its resolved citations.
    pub fn of(citations: &[Citation]) -> Support {
        if citations.is_empty() {
            return Support::Unsupported {
                reason: "it cites no evidence".into(),
            };
        }
        let mut observed = false;
        for c in citations {
            match c {
                Citation::Current { .. } => observed = true,
                Citation::Predicted { .. } => {}
                Citation::Stale { id } => {
                    return Support::Unsupported {
                        reason: format!("evidence {} is stale", id.0),
                    };
                }
                Citation::Hypothesis { id } => {
                    return Support::Unsupported {
                        reason: format!("{} is a hypothesis, not evidence", id.0),
                    };
                }
                Citation::Unknown { id } => {
                    return Support::Unsupported {
                        reason: format!("there is no evidence {}", id.0),
                    };
                }
            }
        }
        if observed {
            Support::Supported
        } else {
            Support::PredictionOnly
        }
    }
}

/// The comparison of one variable between a prediction and an
/// observation, computed by the core (the model receives it, never
/// computes it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Comparison {
    Agrees {
        name: String,
        value: String,
    },
    Differs {
        name: String,
        predicted: String,
        observed: String,
    },
    /// The prediction did not decide this variable for the code that ran.
    PredictedUnknown {
        name: String,
        reason: String,
    },
    /// Predicted, but the stop does not show it (not a local there, not
    /// loaded, or its value needs code to run).
    NotObserved {
        name: String,
        predicted: String,
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_needs_a_current_observation_and_nothing_doubtful() {
        let id = EvidenceId;
        assert!(matches!(Support::of(&[]), Support::Unsupported { .. }));
        assert_eq!(
            Support::of(&[Citation::Current { id: id(1) }]),
            Support::Supported
        );
        assert_eq!(
            Support::of(&[Citation::Predicted { id: id(1) }]),
            Support::PredictionOnly
        );
        for doubtful in [
            Citation::Stale { id: id(2) },
            Citation::Hypothesis { id: id(2) },
            Citation::Unknown { id: id(2) },
        ] {
            assert!(matches!(
                Support::of(&[Citation::Current { id: id(1) }, doubtful]),
                Support::Unsupported { .. }
            ));
        }
    }

    #[test]
    fn records_keep_their_kind_on_the_wire() {
        let record = EvidenceRecord {
            id: EvidenceId(3),
            kind: EvidenceKind::Hypothesis(Hypothesis {
                run: 1,
                turn: 2,
                claim: "x".into(),
                cites: vec![EvidenceId(1)],
            }),
        };
        let json = serde_json::to_value(&record).unwrap();
        assert_eq!(json["kind"], "hypothesis");
        assert_eq!(json["id"], 3);
        let back: EvidenceRecord = serde_json::from_value(json).unwrap();
        assert_eq!(back, record);
    }
}
