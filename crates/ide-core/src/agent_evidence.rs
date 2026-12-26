//! Evidence, prediction comparison and diagnosis for agent sessions
//! (ADR 0077, agentic operation spec 6.6 and 6.8; AG-009).
//!
//! Part of the agent session subsystem. Every completed read of an agent's
//! debug session is an **observed** record (subsystem, resource, stop
//! generation, time, a hash of what was returned: never the value).
//! Sorite's deterministic prediction for an agent's stop is a
//! **predicted** record, computed off the owner thread
//! ([`Ide::agent_prediction`]). The core compares a prediction with a
//! later stop's locals itself; the model receives the comparison. What the
//! model concludes is a **hypothesis**: a diagnosis is a list of claims,
//! each citing evidence ids, and the core says, each time it is read,
//! which claims are supported (citations are resolved again, so a resume
//! makes a stop's observations stale). A proposal from an agent session
//! carries its diagnosis for the person's review; the agent cannot apply
//! it.
//!
//! Bounds: 256 records per session (the oldest dropped, counted; a claim
//! citing a dropped record is unsupported), 8 predictions kept for
//! comparison, 8 diagnoses, 16 claims of 16 citations, 1,024 characters
//! per claim.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use ide_contracts::CallContext;
use ide_contracts::wire::{
    AgentSessionId, Citation, Comparison, ContractError, EvidenceId, EvidenceKind, EvidenceRecord,
    Hypothesis, MAX_CITATIONS, MAX_CLAIMS, MAX_EVIDENCE_TEXT, Observed, OperationClass, Predicted,
    Support,
};
use ide_languages::predict::{PredictEnd, PredictKind, Value as PredictValue};
use serde::Serialize;
use serde_json::{Value, json};

use crate::Ide;
use crate::access::{AccessClass, Request};
use crate::agent_observe::{Observation, Relation};
use crate::debug_requests::DebugTarget;
use crate::prediction_insight::{AgentPrediction, PredictionFor};
use ide_debug::SessionState;

/// Records kept per agent session.
pub const MAX_EVIDENCE: usize = 256;
/// Predictions kept for comparison per agent session.
pub const MAX_PREDICTIONS: usize = 8;
/// Diagnoses kept per agent session.
pub const MAX_DIAGNOSES: usize = 8;

#[derive(Debug, Clone)]
struct Entry {
    record: EvidenceRecord,
    /// For a debugger observation: the debug session and stop it holds
    /// at.
    at: Option<(u64, u64)>,
}

/// One agent session's evidence.
#[derive(Debug, Clone, Default)]
pub(crate) struct EvidenceState {
    records: VecDeque<Entry>,
    next: u64,
    dropped: u64,
    predictions: VecDeque<(EvidenceId, u64, PredictionFor)>,
    diagnoses: VecDeque<StoredDiagnosis>,
    next_diagnosis: u64,
}

#[derive(Debug, Clone)]
struct StoredDiagnosis {
    id: u64,
    claims: Vec<EvidenceId>,
    proposal: Option<u64>,
}

impl EvidenceState {
    fn push(&mut self, kind: EvidenceKind, at: Option<(u64, u64)>) -> EvidenceId {
        self.next += 1;
        let id = EvidenceId(self.next);
        if self.records.len() >= MAX_EVIDENCE {
            self.records.pop_front();
            self.dropped += 1;
        }
        self.records.push_back(Entry {
            record: EvidenceRecord { id, kind },
            at,
        });
        id
    }

    fn get(&self, id: EvidenceId) -> Option<&Entry> {
        self.records.iter().find(|e| e.record.id == id)
    }
}

/// One claim of a diagnosis as the core resolves it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimReport {
    /// The hypothesis record the claim is.
    pub hypothesis: EvidenceId,
    pub claim: String,
    pub citations: Vec<Citation>,
    #[serde(flatten)]
    pub support: Support,
}

/// A diagnosis: the agent's claims, each with its support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosisReport {
    pub id: u64,
    pub claims: Vec<ClaimReport>,
    /// The proposal that carries it, once proposed.
    pub proposal: Option<u64>,
}

/// One claim as the agent states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimRequest {
    pub claim: String,
    pub cites: Vec<EvidenceId>,
}

fn hash_value(value: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.to_string().hash(&mut h);
    h.finish()
}

fn refused(reason: impl Into<String>) -> ContractError {
    ContractError::Denied {
        reason: reason.into(),
        needs: None,
    }
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_EVIDENCE_TEXT).collect()
}

/// A value as the comparison writes it: integers in decimal, `true`,
/// `false`, `null`.
fn canonical(value: &PredictValue) -> String {
    match value {
        PredictValue::Int { value, .. } => value.to_string(),
        PredictValue::Bool(b) => b.to_string(),
        PredictValue::Null => "null".into(),
    }
}

/// A predicted value in the same form (`True`, `None`, `nil` and the
/// like normalised; integer suffixes dropped).
fn canonical_text(text: &str) -> String {
    let t = text.trim();
    match t.to_ascii_lowercase().as_str() {
        "true" => return "true".into(),
        "false" => return "false".into(),
        "none" | "null" | "nil" | "nullptr" => return "null".into(),
        _ => {}
    }
    // An integer with a type suffix (`42u8`, `7_i64`, `5L`, `3ull`).
    const SUFFIXES: &[&str] = &[
        "", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "l", "u", "ul", "ll", "ull", "n",
    ];
    let split = t
        .char_indices()
        .skip(1)
        .find(|(_, c)| c.is_ascii_alphabetic() || *c == '_')
        .map_or(t.len(), |(i, _)| i);
    let (digits, suffix) = t.split_at(split);
    let suffix = suffix.trim_start_matches('_').to_ascii_lowercase();
    match digits.parse::<i128>() {
        Ok(n) if SUFFIXES.contains(&suffix.as_str()) => n.to_string(),
        _ => t.to_owned(),
    }
}

impl Ide {
    fn with_evidence<R>(
        &mut self,
        session: AgentSessionId,
        f: impl FnOnce(&mut EvidenceState) -> R,
    ) -> Option<R> {
        self.with_agent_sessions(|a, _| a.observe_state_mut(session).map(|o| f(&mut o.evidence)))
            .flatten()
    }

    fn evidence_of(&self, session: AgentSessionId) -> Option<&EvidenceState> {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .map(|o| &o.evidence)
    }

    fn since_start(&self, session: AgentSessionId) -> u64 {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.started_of(session))
            .map_or(0, |t| {
                u64::try_from(Instant::now().duration_since(t).as_millis()).unwrap_or(u64::MAX)
            })
    }

    /// Record a completed read of debug session `debug` at stop `stop` as
    /// observed evidence.
    pub(crate) fn record_debugger_observation(
        &mut self,
        session: AgentSessionId,
        debug: u64,
        stop: u64,
        what: &str,
        value: &Value,
    ) -> Option<EvidenceId> {
        let kind = EvidenceKind::Observed(Observed {
            subsystem: "debugger".into(),
            resource: format!("debug session {debug}"),
            generation: stop,
            at_ms: self.since_start(session),
            value_hash: hash_value(value),
            summary: clip(what),
        });
        self.with_evidence(session, |e| e.push(kind, Some((debug, stop))))
    }

    /// Record a finished agent test run's results as observed evidence
    /// (subsystem `tests`, AG-013). A finished run's results do not move,
    /// so the record stays current.
    pub(crate) fn record_test_observation(
        &mut self,
        session: AgentSessionId,
        run: u64,
        summary: &str,
        value: &Value,
    ) -> Option<EvidenceId> {
        self.record_observation(
            session,
            "tests",
            &format!("test run {run}"),
            run,
            summary,
            value,
        )
    }

    /// Record a finished result of `subsystem` (`profiler`, `artifacts`,
    /// AG-014) that does not move once finished: the record stays current.
    pub(crate) fn record_observation(
        &mut self,
        session: AgentSessionId,
        subsystem: &str,
        resource: &str,
        generation: u64,
        summary: &str,
        value: &Value,
    ) -> Option<EvidenceId> {
        let kind = EvidenceKind::Observed(Observed {
            subsystem: subsystem.into(),
            resource: resource.into(),
            generation,
            at_ms: self.since_start(session),
            value_hash: hash_value(value),
            summary: clip(summary),
        });
        self.with_evidence(session, |e| e.push(kind, None))
    }

    /// The proposals session `session`'s diagnoses went into, with the
    /// diagnosis each carries.
    pub(crate) fn agent_proposals(&self, session: AgentSessionId) -> Vec<(u64, u64)> {
        self.evidence_of(session).map_or_else(Vec::new, |e| {
            e.diagnoses
                .iter()
                .filter_map(|d| d.proposal.map(|p| (d.id, p)))
                .collect()
        })
    }

    /// Session `session`'s evidence, oldest first, and how many records
    /// were dropped at the bound.
    pub fn agent_evidence(&self, session: AgentSessionId) -> (Vec<EvidenceRecord>, u64) {
        self.evidence_of(session).map_or((Vec::new(), 0), |e| {
            (
                e.records.iter().map(|r| r.record.clone()).collect(),
                e.dropped,
            )
        })
    }

    /// How record `id` stands now.
    fn citation(&self, session: AgentSessionId, id: EvidenceId) -> Citation {
        let Some(entry) = self.evidence_of(session).and_then(|e| e.get(id)) else {
            return Citation::Unknown { id };
        };
        match &entry.record.kind {
            EvidenceKind::Predicted(_) => Citation::Predicted { id },
            EvidenceKind::Hypothesis(_) => Citation::Hypothesis { id },
            EvidenceKind::Observed(_) => match entry.at {
                Some((debug, stop)) => {
                    let current = self.debug_session_by_id(debug).is_some_and(|s| {
                        *s.state() == SessionState::Stopped && s.suspend_generation() == stop
                    });
                    if current {
                        Citation::Current { id }
                    } else {
                        Citation::Stale { id }
                    }
                }
                None => Citation::Current { id },
            },
        }
    }

    // ---- prediction (spec 6.6) ------------------------------------------

    /// The access check for a prediction operation on the agent's own
    /// debug session.
    fn prediction_access(
        &mut self,
        cx: &CallContext,
        debug: u64,
        operation: &str,
    ) -> Result<AgentSessionId, ContractError> {
        let session = cx
            .agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))?;
        if self.agent_debug_access(
            cx,
            session,
            debug,
            OperationClass::PredictionCompare,
            operation,
        )? != Relation::Own
        {
            return Err(refused(
                "predictions are compared only in the agent's own session",
            ));
        }
        // Prediction lists the frame's locals: the adapter must be verified
        // for that.
        let policy = self.session_policy(debug)?;
        for request in ["scopes", "variables"] {
            if !policy.requests.contains(&request) {
                return Err(refused(format!(
                    "`{request}` is not verified for `{}`; refused",
                    policy.adapter_id
                )));
            }
        }
        Ok(session)
    }

    /// The locals scope of debug session `debug`'s selected frame, loaded
    /// (asking for it in the agent's session when not). `Ok(None)`: being
    /// fetched.
    fn agent_locals_loaded(&mut self, debug: u64, stop: u64) -> Result<Option<i64>, ContractError> {
        let s = self
            .debug_session_by_id(debug)
            .ok_or_else(|| refused("no such debug session"))?;
        if s.selected_frame().is_none() || s.scopes_loading() {
            return Ok(None);
        }
        let Some(scope) = s
            .scopes()
            .iter()
            .filter(|sc| !sc.registers)
            .find(|sc| sc.name.eq_ignore_ascii_case("locals"))
            .or_else(|| s.scopes().iter().find(|sc| !sc.registers && !sc.expensive))
            .map(|sc| sc.reference)
        else {
            return Ok(None);
        };
        match s.children(scope) {
            Some(ide_debug::Children::Loaded { .. }) => Ok(Some(scope)),
            Some(ide_debug::Children::Loading) => Ok(None),
            Some(ide_debug::Children::Failed(why)) => Err(refused(format!("locals: {why}"))),
            None => {
                let at = DebugTarget::session(debug).at_stop(stop);
                self.debug_expand_at(at, scope)
                    .map_err(|e| refused(e.to_string()))?;
                Ok(None)
            }
        }
    }

    fn current_stop(&self, debug: u64, stop: u64) -> Result<(), ContractError> {
        let s = self
            .debug_session_by_id(debug)
            .ok_or_else(|| refused("no such debug session"))?;
        if *s.state() != SessionState::Stopped {
            return Err(refused("the debug session is not paused"));
        }
        let current = s.suspend_generation();
        if current != stop {
            return Err(refused(format!(
                "stale stop {stop}: the program is now at stop {current}"
            )));
        }
        Ok(())
    }

    /// `prediction.compare`, part one: Sorite's prediction for the
    /// selected frame at stop `stop` of the agent's debug session, as a
    /// predicted record. `complete: false`: ask again.
    pub fn agent_predict(
        &mut self,
        cx: &CallContext,
        debug: u64,
        stop: u64,
    ) -> Result<Observation, ContractError> {
        let session = self.prediction_access(cx, debug, "prediction.predict")?;
        self.current_stop(debug, stop)?;
        let pending = Observation {
            complete: false,
            value: json!({ "ask_again": true }),
            truncated: false,
            bytes: 0,
        };
        if self.agent_locals_loaded(debug, stop)?.is_none() {
            return Ok(pending);
        }
        let found = match self.agent_prediction(debug) {
            AgentPrediction::Pending => return Ok(pending),
            AgentPrediction::Unavailable(why) => {
                let value = json!({ "unavailable": clip(&why) });
                return self.agent_fit(
                    session,
                    Observation {
                        complete: true,
                        value,
                        truncated: false,
                        bytes: 0,
                    },
                );
            }
            AgentPrediction::Ready(found) => found,
        };
        if found.stop != stop {
            return Ok(pending);
        }
        let result = &found.result;
        let items: Vec<Value> = result
            .items
            .iter()
            .map(|i| {
                let what = match &i.kind {
                    PredictKind::Assigned { name, value } => {
                        json!({ "assigned": { "name": clip(name), "value": clip(value) } })
                    }
                    PredictKind::Condition(b) => json!({ "condition": b }),
                    PredictKind::Unreachable { last_line } => {
                        json!({ "unreachable_to": last_line })
                    }
                    PredictKind::Returns(v) => json!({ "returns": v.as_deref().map(clip) }),
                    PredictKind::Failure(m) => json!({ "fails": clip(m) }),
                    PredictKind::Unknown(why) => json!({ "unknown": clip(why) }),
                };
                json!({ "line": i.line, "predicts": what })
            })
            .collect();
        let end = match &result.end {
            PredictEnd::Returns { line, value } => {
                json!({ "returns": { "line": line, "value": value.as_deref().map(clip) } })
            }
            PredictEnd::Fails { line, message } => {
                json!({ "fails": { "line": line, "message": clip(message) } })
            }
            PredictEnd::Unknown { line, reason } => {
                json!({ "unknown": { "line": line, "reason": clip(reason) } })
            }
            PredictEnd::EndOfCode { line } => json!({ "end_of_code": line }),
            PredictEnd::Limit(why) => json!({ "limit": clip(why) }),
        };
        let unknown = match &result.end {
            PredictEnd::Unknown { reason, .. } => Some(clip(reason)),
            PredictEnd::Limit(why) => Some(clip(why)),
            _ => None,
        };
        let mut value = json!({
            "stop": stop,
            "frame": found.frame,
            "line": found.line,
            "path": found.path,
            "lines": result.path,
            "items": items,
            "end": end,
            "assumptions": result.assumptions.iter().map(|a| clip(a)).collect::<Vec<_>>(),
            "truncated": result.truncated,
        });
        // What it rests on (P4-027): inputs by class, analyser hazards and
        // a breakpoint suggestion. A suggestion is only offered: an agent
        // may set it only as its own unconditional breakpoint.
        let insight = &found.insight;
        value["inputs"] = json!(
            insight
                .explanations
                .iter()
                .map(|x| json!({
                    "line": x.line,
                    "inputs": x.inputs.iter().map(|i| json!({
                        "name": clip(&i.name),
                        "class": i.class.label(),
                        "value": i.value.as_deref().map(clip),
                    "source": clip(&i.source),
                    })).collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>()
        );
        value["hazards"] = json!(
            insight
                .hazards
                .iter()
                .map(|h| json!({
                    "line": h.line,
                    "kind": h.kind.label(),
                    "rule": clip(&h.rule),
                    "message": clip(&h.message),
                    "because": h.because.as_ref().map(|b| json!({
                        "name": clip(&b.name),
                        "class": b.class.label(),
                        "value": b.value.as_deref().map(clip),
                    "source": clip(&b.source),
                    })),
                }))
                .collect::<Vec<_>>()
        );
        if let Some(s) = &insight.suggestion {
            value["suggested_breakpoint"] = json!({
                "path": s.path,
                "line": s.line,
                "reason": clip(&s.reason),
                "agent_may_set": "only as its own unconditional breakpoint",
            });
        }
        // One record per stop and frame: asking again returns the same.
        let known = self.evidence_of(session).and_then(|e| {
            e.predictions
                .iter()
                .find(|(_, d, p)| *d == debug && p.stop == stop && p.frame == found.frame)
                .map(|(id, _, _)| *id)
        });
        let id = match known {
            Some(id) => id,
            None => {
                let kind = EvidenceKind::Predicted(Predicted {
                    method: "prediction".into(),
                    provider: found.provider.to_string(),
                    revision: found.revision,
                    resource: format!("debug session {debug}"),
                    generation: stop,
                    unknown,
                    value_hash: hash_value(&value),
                });
                self.with_evidence(session, |e| {
                    let id = e.push(kind, None);
                    if e.predictions.len() >= MAX_PREDICTIONS {
                        e.predictions.pop_front();
                    }
                    e.predictions.push_back((id, debug, found.clone()));
                    id
                })
                .ok_or_else(|| refused("the agent session ended"))?
            }
        };
        value["evidence"] = json!(id.0);
        self.agent_fit(
            session,
            Observation {
                complete: true,
                value,
                truncated: result.truncated,
                bytes: 0,
            },
        )
    }

    /// `prediction.compare`, part two: compare prediction `predicted` with
    /// the locals at the agent's current stop `stop` of the same debug
    /// session. The core decides each variable: `agrees`, `differs`,
    /// `predictedUnknown` (the prediction did not decide it for the code
    /// that ran), `notObserved`. The result is an observed record.
    pub fn agent_compare(
        &mut self,
        cx: &CallContext,
        debug: u64,
        predicted: EvidenceId,
        stop: u64,
    ) -> Result<Observation, ContractError> {
        let session = self.prediction_access(cx, debug, "prediction.compare")?;
        self.current_stop(debug, stop)?;
        let Some(found) = self.evidence_of(session).and_then(|e| {
            e.predictions
                .iter()
                .find(|(id, d, _)| *id == predicted && *d == debug)
                .map(|(_, _, p)| p.clone())
        }) else {
            return Err(refused(format!(
                "no prediction {} for debug session {debug}",
                predicted.0
            )));
        };
        if found.stop > stop {
            return Err(refused("a prediction is compared with a later stop"));
        }
        let Some(scope) = self.agent_locals_loaded(debug, stop)? else {
            return Ok(Observation {
                complete: false,
                value: json!({ "ask_again": true }),
                truncated: false,
                bytes: 0,
            });
        };
        let comparisons = self.compare_with_locals(debug, &found, stop, scope);
        let mut value = json!({
            "predicted": predicted.0,
            "stop": stop,
            "variables": comparisons,
        });
        let id = self
            .record_debugger_observation(session, debug, stop, "prediction.compare", &value)
            .ok_or_else(|| refused("the agent session ended"))?;
        value["evidence"] = json!(id.0);
        self.agent_fit(
            session,
            Observation {
                complete: true,
                value,
                truncated: false,
                bytes: 0,
            },
        )
    }

    fn compare_with_locals(
        &self,
        debug: u64,
        found: &PredictionFor,
        stop: u64,
        scope: i64,
    ) -> Vec<Comparison> {
        let result = &found.result;
        let Some(s) = self.debug_session_by_id(debug) else {
            return Vec::new();
        };
        let frame = s
            .selected_frame()
            .and_then(|id| s.frames().iter().find(|f| f.id == id));
        let here = frame.map(|f| (f.path.clone(), f.line));
        // The statements that ran between the two stops: the predicted
        // path up to the line now paused at, in the same file.
        let ran: Option<&[u32]> = match &here {
            Some((Some(path), line)) if *path == found.path => {
                if stop == found.stop {
                    Some(&result.path[..0])
                } else {
                    result
                        .path
                        .iter()
                        .skip(1)
                        .position(|l| l == line)
                        .map(|k| &result.path[..=k])
                }
            }
            _ => None,
        };
        // name -> (predicted value, or why undecided), in order.
        let mut predicted: Vec<(String, Result<String, String>)> = Vec::new();
        let mut set = |name: &str, v: Result<String, String>| match predicted
            .iter_mut()
            .find(|(n, _)| n == name)
        {
            Some(slot) => slot.1 = v,
            None => predicted.push((name.to_owned(), v)),
        };
        match ran {
            Some([]) => {
                for item in &result.items {
                    if let PredictKind::Assigned { name, .. } = &item.kind {
                        set(name, Err("nothing has run since the prediction".into()));
                    }
                }
            }
            None => {
                for item in &result.items {
                    if let PredictKind::Assigned { name, .. } = &item.kind {
                        set(
                            name,
                            Err("the program did not follow the predicted path to this stop".into()),
                        );
                    }
                }
            }
            Some(lines) => {
                let mut undecided: Option<String> = None;
                for (k, line) in lines.iter().enumerate() {
                    let repeated = lines[..k].contains(line);
                    for item in result.items.iter().filter(|i| i.line == *line) {
                        match &item.kind {
                            PredictKind::Unknown(why) => {
                                undecided.get_or_insert_with(|| format!("line {line}: {why}"));
                            }
                            PredictKind::Assigned { name, value } => {
                                let v = if let Some(why) = &undecided {
                                    Err(format!("the prediction stopped deciding at {why}"))
                                } else if repeated {
                                    Err(format!("line {line} ran more than once"))
                                } else {
                                    Ok(value.clone())
                                };
                                set(name, v);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        let adapter = self
            .debug_adapter_of(debug)
            .map(|(id, _)| id)
            .unwrap_or_default();
        let provider = self.providers().get(&found.provider).cloned();
        let locals = match s.children(scope) {
            Some(ide_debug::Children::Loaded { items, .. }) => items.as_slice(),
            _ => &[],
        };
        predicted
            .into_iter()
            .map(|(name, v)| {
                let name = clip(&name);
                let predicted = match v {
                    Ok(p) => p,
                    Err(reason) => return Comparison::PredictedUnknown { name, reason },
                };
                let Some(local) = locals.iter().find(|l| l.name == name) else {
                    return Comparison::NotObserved {
                        name,
                        predicted: clip(&predicted),
                        reason: "not a local at this stop".into(),
                    };
                };
                if local.lazy {
                    return Comparison::NotObserved {
                        name,
                        predicted: clip(&predicted),
                        reason: "reading it needs code to run".into(),
                    };
                }
                let observed = provider.as_ref().map(|p| {
                    p.prediction_value(&adapter, local.type_name.as_deref(), &local.value)
                });
                match observed {
                    Some(Ok(value)) => {
                        let observed = canonical(&value);
                        if observed == canonical_text(&predicted) {
                            Comparison::Agrees {
                                name,
                                value: clip(&observed),
                            }
                        } else {
                            Comparison::Differs {
                                name,
                                predicted: clip(&predicted),
                                observed: clip(&observed),
                            }
                        }
                    }
                    Some(Err(why)) => Comparison::NotObserved {
                        name,
                        predicted: clip(&predicted),
                        reason: clip(&why),
                    },
                    None => Comparison::NotObserved {
                        name,
                        predicted: clip(&predicted),
                        reason: "the prediction provider is gone".into(),
                    },
                }
            })
            .collect()
    }

    // ---- diagnosis (spec 6.8) -------------------------------------------

    /// Record the agent's diagnosis: each claim becomes a hypothesis
    /// record citing evidence ids; the report says, now, which claims are
    /// supported.
    pub fn agent_diagnose(
        &mut self,
        cx: &CallContext,
        claims: Vec<ClaimRequest>,
    ) -> Result<DiagnosisReport, ContractError> {
        let binding = cx
            .agent_session()
            .ok_or_else(|| refused("this is made only in an agent session"))?;
        let session = binding.session;
        if claims.is_empty() {
            return Err(ContractError::invalid("diagnosis", "it has no claims"));
        }
        if claims.len() > MAX_CLAIMS {
            return Err(ContractError::limit("claims in one diagnosis"));
        }
        for c in &claims {
            if c.claim.trim().is_empty() || c.claim.chars().count() > MAX_EVIDENCE_TEXT {
                return Err(ContractError::invalid(
                    "diagnosis",
                    "each claim is 1 to 1,024 characters",
                ));
            }
            if c.cites.len() > MAX_CITATIONS {
                return Err(ContractError::limit("citations in one claim"));
            }
        }
        self.agent_call(cx, Request::new(AccessClass::Proposal), "diagnosis")?;
        let run = match cx.origin() {
            ide_contracts::Caller::Agent { run, .. } => *run,
            _ => 0,
        };
        let turn = self
            .agent_session(session)
            .map_or(0, |v| u64::from(v.counters.operations));
        let id = self
            .with_evidence(session, |e| {
                let mut ids = Vec::new();
                for c in &claims {
                    let mut cites = c.cites.clone();
                    cites.dedup();
                    ids.push(e.push(
                        EvidenceKind::Hypothesis(Hypothesis {
                            run,
                            turn,
                            claim: c.claim.clone(),
                            cites,
                        }),
                        None,
                    ));
                }
                e.next_diagnosis += 1;
                if e.diagnoses.len() >= MAX_DIAGNOSES {
                    e.diagnoses.pop_front();
                }
                e.diagnoses.push_back(StoredDiagnosis {
                    id: e.next_diagnosis,
                    claims: ids,
                    proposal: None,
                });
                e.next_diagnosis
            })
            .ok_or_else(|| refused("the agent session ended"))?;
        self.mark(crate::invalidations::Invalidation::AgentSessions);
        self.agent_diagnosis(session, id)
            .ok_or_else(|| refused("the diagnosis was dropped"))
    }

    /// Diagnosis `id` of agent session `session`, its citations resolved
    /// now (a resume since makes a stop's observations stale).
    pub fn agent_diagnosis(&self, session: AgentSessionId, id: u64) -> Option<DiagnosisReport> {
        let e = self.evidence_of(session)?;
        let stored = e.diagnoses.iter().find(|d| d.id == id)?;
        let claims = stored
            .claims
            .iter()
            .map(|h| {
                let (claim, cites) = match e.get(*h).map(|x| &x.record.kind) {
                    Some(EvidenceKind::Hypothesis(hy)) => (hy.claim.clone(), hy.cites.clone()),
                    _ => (String::new(), Vec::new()),
                };
                let citations: Vec<Citation> =
                    cites.iter().map(|c| self.citation(session, *c)).collect();
                let support = if claim.is_empty() {
                    Support::Unsupported {
                        reason: "the claim was dropped at the evidence bound".into(),
                    }
                } else {
                    Support::of(&citations)
                };
                ClaimReport {
                    hypothesis: *h,
                    claim,
                    citations,
                    support,
                }
            })
            .collect();
        Some(DiagnosisReport {
            id,
            claims,
            proposal: stored.proposal,
        })
    }

    /// Diagnosis `diagnosis` as the lines a proposal's evidence carries:
    /// each claim labelled a hypothesis, with its support now.
    pub(crate) fn diagnosis_evidence(
        &self,
        session: AgentSessionId,
        diagnosis: u64,
    ) -> Option<Vec<String>> {
        let report = self.agent_diagnosis(session, diagnosis)?;
        Some(
            report
                .claims
                .iter()
                .map(|c| {
                    let support = match &c.support {
                        Support::Supported => "supported by current observations".to_owned(),
                        Support::PredictionOnly => "supported by a prediction only".to_owned(),
                        Support::Unsupported { reason } => format!("unsupported: {reason}"),
                    };
                    format!("Agent hypothesis ({support}): {}", c.claim)
                })
                .collect(),
        )
    }

    /// Hand in a proposed fix with diagnosis `diagnosis` attached, for the
    /// person's review: each claim goes into the proposal's evidence as a
    /// hypothesis with its support, never as fact. The agent cannot apply
    /// it.
    pub fn agent_propose(
        &mut self,
        cx: &CallContext,
        mut proposal: ide_contracts::wire::Proposal,
        diagnosis: u64,
        now: Instant,
    ) -> Result<crate::proposals::ProposalId, ContractError> {
        let session = cx
            .agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))?;
        let mut evidence = self
            .diagnosis_evidence(session, diagnosis)
            .ok_or_else(|| refused(format!("no diagnosis {diagnosis}")))?;
        evidence.append(&mut proposal.evidence);
        proposal.evidence = evidence;
        let id = self
            .submit_proposal(cx, &proposal, now)
            .map_err(|r| r.error)?;
        self.with_evidence(session, |e| {
            if let Some(d) = e.diagnoses.iter_mut().find(|d| d.id == diagnosis) {
                d.proposal = Some(id.0);
            }
        });
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicted_text_is_normalised_like_observed_values() {
        assert_eq!(canonical_text(" 42 "), "42");
        assert_eq!(canonical_text("42u8"), "42");
        assert_eq!(canonical_text("-7i64"), "-7");
        assert_eq!(canonical_text("True"), "true");
        assert_eq!(canonical_text("None"), "null");
        assert_eq!(canonical_text("\"x\""), "\"x\"");
        assert_eq!(canonical_text("0x10"), "0x10");
        assert_eq!(canonical_text("12abc"), "12abc");
        assert_eq!(
            canonical(&PredictValue::Int {
                value: -7,
                ty: ide_languages::predict::IntType::fixed(true, 64)
            }),
            "-7"
        );
    }
}
